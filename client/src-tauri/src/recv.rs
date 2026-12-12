//! 收下来的文件往哪儿写（见 `client/src/lib/files.ts` 的 `downloadToFolder`）。
//!
//! 桌面版不用浏览器的文件选择框：对方的文件直接写进本机的"下载"文件夹（`下载\Airhand\`），
//! 界面那边一块一块地送过来，能暂停、能取消（取消时把写了一半的文件删掉）。
//! 这里只管文件：路径的拼接、重名、建目录都在这里做，界面不碰文件系统。

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 收下来的东西放在"下载"文件夹的这个子目录里
const FOLDER: &str = "Airhand";

struct Sink {
    out: BufWriter<File>,
    path: PathBuf,
}

static SINKS: Mutex<Option<HashMap<u32, Sink>>> = Mutex::new(None);
static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// 本机的"下载"文件夹（找不到就用家目录），不存在就建好
pub fn dir() -> std::io::Result<PathBuf> {
    let (base, from) = dirs_download().unwrap_or_else(|| (home(), "家目录"));
    let dir = base.join(FOLDER);
    fs::create_dir_all(&dir)?;
    // 收到哪儿了只记一次（每次收文件都记会把日志刷满）
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let now = dir.display().to_string();
    let changed = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_deref() == Some(now.as_str()) {
            false
        } else {
            *last = Some(now.clone());
            true
        }
    };
    if changed {
        crate::autorecv::log(&format!("收文件的目录：{now}（{from}）"));
    }
    Ok(dir)
}

fn home() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    }
}

fn dirs_download() -> Option<(PathBuf, &'static str)> {
    #[cfg(windows)]
    {
        // 1. 本进程自己的家目录。界面进程（以及被控端里以用户身份跑的那个进程）走到这里一定是当前登录用户，
        //    最准也最不容易被"查不到会话用户名"坑到 —— 以前先后退到公共用户，就是因为少了这一步
        if let Some(p) = own_download() {
            return Some((p, "当前用户的家目录"));
        }
        // 2. 注册表里记着的"下载"（用户挪到 D 盘、OneDrive 也能找到）
        if let Some(p) = shell_download() {
            return Some((p, "注册表里的下载目录"));
        }
        // 3. 服务里的被控端是 SYSTEM：它自己的 HKCU 里没有"下载"，要落到**当前登录用户**的下载文件夹
        if let Some(p) = active_user_download() {
            return Some((p, "当前登录桌面的用户"));
        }
        // 4. 这个进程所在的会话里登录的用户
        if let Some(p) = session_user_download() {
            return Some((p, "本会话登录的用户"));
        }
        // 5. 这台机器只有一个真实用户（查不到会话用户名时的兜底）：用他的下载，而不是公共下载
        if let Some(p) = single_profile_download() {
            return Some((p, "这台机器唯一的用户"));
        }
        // 6. 都找不到（没有用户登录、多用户分不清）：放公共的"下载"，至少大家都能看到
        let public = PathBuf::from(r"C:\Users\Public\Downloads");
        public.is_dir().then(|| (public, "公共下载（没找到具体用户）"))
    }
    #[cfg(not(windows))]
    {
        let p = home().join("Downloads");
        p.is_dir().then_some((p, "家目录"))
    }
}

/// 本进程自己的用户目录下的"下载"：以登录用户跑的进程一定对；SYSTEM / 服务账户返回 None
#[cfg(windows)]
fn own_download() -> Option<PathBuf> {
    let home = home();
    let h = home.display().to_string().to_ascii_lowercase();
    if h.is_empty()
        || h == "."
        || h.contains("systemprofile")
        || h.contains("localservice")
        || h.contains("networkservice")
    {
        return None;
    }
    // 只认已经存在的：用户把"下载"挪到 OneDrive / 别的盘时，这里不该再建一个空目录出来
    let p = home.join("Downloads");
    p.is_dir().then_some(p)
}

/// 这台机器只有一个真实用户目录时用它的"下载"（有了 NTUSER.DAT 才算真实用户；多个就不猜）
#[cfg(windows)]
fn single_profile_download() -> Option<PathBuf> {
    let mut found: Option<PathBuf> = None;
    for e in fs::read_dir(r"C:\Users").ok()? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "public" | "default" | "default user" | "all users" | "defaultuser0"
        ) {
            continue;
        }
        let p = e.path();
        if !p.is_dir() || !p.join("NTUSER.DAT").exists() {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(p);
    }
    let p = found?.join("Downloads");
    let _ = fs::create_dir_all(&p);
    p.is_dir().then_some(p)
}

/// 注册表里记着的"下载"（用户把它挪过也能找到）
#[cfg(windows)]
fn shell_download() -> Option<PathBuf> {
    use winreg::RegKey;
    let key = RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .ok()?;
    let v: String = key.get_value("{374DE290-123F-4565-9164-39C4925E467B}").ok()?;
    let expanded = if let Some(rest) = v.strip_prefix("%USERPROFILE%") {
        format!("{}{rest}", home().display())
    } else {
        v
    };
    let p = PathBuf::from(expanded);
    p.is_dir().then_some(p)
}

/// 当前登录桌面（控制台会话）的用户的"下载"：服务以 SYSTEM 跑时，文件要落到用户自己的下载文件夹
#[cfg(windows)]
fn active_user_download() -> Option<PathBuf> {
    let session = unsafe { windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId() };
    if session == u32::MAX {
        return None;
    }
    let name = session_user_name(session)?;
    download_of_user(&name)
}

/// 这个进程所在的会话里登录的用户的"下载"（以 SYSTEM 跑的被我端用）
#[cfg(windows)]
fn session_user_download() -> Option<PathBuf> {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;

    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.ok()?;
    let name = session_user_name(session)?;
    download_of_user(&name)
}

/// 会话里的登录用户名（没登录、登录界面是空的）
#[cfg(windows)]
fn session_user_name(session: u32) -> Option<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTSQuerySessionInformationW, WTSUserName,
    };

    let mut buf = windows::core::PWSTR::null();
    let mut len = 0u32;
    unsafe {
        WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), session, WTSUserName, &mut buf, &mut len)
    }
    .ok()?;
    let name = if buf.is_null() || len == 0 {
        String::new()
    } else {
        unsafe { buf.to_string() }.unwrap_or_default()
    };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(buf.as_ptr().cast())));
    }
    (!name.trim().is_empty()).then_some(name)
}

/// 某个用户的"下载"：先看注册表里他改过没有（挪到别的盘、OneDrive），没有就用
/// `<用户目录>\Downloads`（不存在就建出来）
#[cfg(windows)]
fn download_of_user(name: &str) -> Option<PathBuf> {
    let profile = PathBuf::from(format!(r"C:\Users\{name}"));
    if !profile.is_dir() {
        return None;
    }
    if let Some(p) = shell_folder_of_user(&profile) {
        return Some(p);
    }
    let p = profile.join("Downloads");
    let _ = fs::create_dir_all(&p);
    p.is_dir().then_some(p)
}

/// 那个用户的"下载"文件夹注册表值（`HKEY_USERS\<SID>\...\User Shell Folders`）
#[cfg(windows)]
fn shell_folder_of_user(profile: &Path) -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_LOCAL_MACHINE, HKEY_USERS};

    let want = profile.display().to_string();
    let want = want.trim_end_matches('\\').to_lowercase();
    let list = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList")
        .ok()?;
    for sid in list.enum_keys().flatten() {
        let Ok(key) = list.open_subkey(&sid) else {
            continue;
        };
        let Ok(path) = key.get_value::<String, _>("ProfileImagePath") else {
            continue;
        };
        if path.trim_end_matches('\\').to_lowercase() != want {
            continue;
        }
        let folders = RegKey::predef(HKEY_USERS)
            .open_subkey(format!(
                r"{sid}\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders"
            ))
            .ok()?;
        let v: String = folders.get_value("{374DE290-123F-4565-9164-39C4925E467B}").ok()?;
        let expanded = v.replace("%USERPROFILE%", &path);
        let p = PathBuf::from(expanded);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

/// 相对路径拆成一段一段（`/` 或 `\` 都认；空段丢掉）
fn parts(rel: &str) -> Vec<String> {
    rel.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .map(str::to_string)
        .collect()
}

/// 目标文件（重名时在扩展名前加" (n)"）
fn target(root: &Path, rel: &str) -> PathBuf {
    let ps = parts(rel);
    let mut path = root.to_path_buf();
    for p in &ps[..ps.len().saturating_sub(1)] {
        path.push(p);
    }
    let name = ps.last().cloned().unwrap_or_else(|| "file".into());
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    let mut candidate = path.join(&name);
    let mut n = 1;
    while candidate.exists() && n < 1000 {
        candidate = path.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    candidate
}

/// 开始写一个文件：建好上级目录，返回句柄号
pub fn begin(rel: &str) -> std::io::Result<u32> {
    let root = dir()?;
    let path = target(&root, rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(&path).inspect_err(|e| {
        crate::autorecv::log(&format!("建文件失败 {}：{e}", path.display()));
    })?;
    crate::autorecv::log(&format!("开始写 {}（界面收的）", path.display()));
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut guard = SINKS.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(HashMap::new)
        .insert(id, Sink { out: BufWriter::new(file), path });
    Ok(id)
}

/// 只有目录（空的文件夹）：建出来
pub fn mkdir(rel: &str) -> std::io::Result<()> {
    let root = dir()?;
    let mut path = root;
    for p in parts(rel) {
        path.push(p);
    }
    let r = fs::create_dir_all(&path);
    match &r {
        Ok(()) => crate::autorecv::log(&format!("建目录 {}（界面收的）", path.display())),
        Err(e) => crate::autorecv::log(&format!("建目录失败 {}：{e}", path.display())),
    }
    r
}

pub fn write(id: u32, data: &[u8]) -> std::io::Result<()> {
    let mut guard = SINKS.lock().unwrap_or_else(|e| e.into_inner());
    let sink = guard
        .as_mut()
        .and_then(|m| m.get_mut(&id))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"))?;
    sink.out.write_all(data)
}

/// 写完了：返回落在了哪个文件
pub fn end(id: u32) -> std::io::Result<String> {
    let mut guard = SINKS.lock().unwrap_or_else(|e| e.into_inner());
    let sink = guard
        .as_mut()
        .and_then(|m| m.remove(&id))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"))?;
    let mut sink = sink;
    if let Err(e) = sink.out.flush() {
        crate::autorecv::log(&format!("写盘失败 {}：{e}", sink.path.display()));
        return Err(e);
    }
    crate::autorecv::log(&format!("写好了 {}", sink.path.display()));
    Ok(sink.path.display().to_string())
}

/// 不要了：把写了一半的删掉
pub fn abort(id: u32) {
    let mut guard = SINKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut sink) = guard.as_mut().and_then(|m| m.remove(&id)) {
        let _ = sink.out.flush();
        let path = sink.path.clone();
        drop(sink);
        let _ = fs::remove_file(path);
    }
}
