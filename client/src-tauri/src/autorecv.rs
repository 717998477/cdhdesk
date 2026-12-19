//! 对方（控制端）发来的文件，被控端这边直接收下来。
//!
//! 被控端没有"对方的文件"那条提示（界面只属于控制端），所以文件一律在这里落盘：取下来写进
//! [`crate::recv::dir`] 那个"下载\Airhand"里。以前看到本机有界面进程就"交给界面收"，
//! 可界面那边根本收不到事件，文件永远落不了盘（recv.log 里全是"有界面在跑，交给界面收"）。
//!
//! recv.log（`%ProgramData%\Airhand\recv.log`）从头到尾记每一步：收到几项、存在哪个目录、
//! 每个文件开始/结束、失败的原因。发文件出问题先看它。

use std::time::Duration;

use airhand_link::files::RemoteOffer;
use airhand_proto::files::FileEntry;
use airhand_proto::files::{FileError, FileKind};
use tracing::{info, warn};

/// 一次读多少（和界面的块一样大，见 `airhand_proto::files::CHUNK`）
const CHUNK: usize = airhand_proto::files::CHUNK as usize;

/// 自动接收的限速：平均每秒最多拉这么多（不是每块都睡，按累计字节算，别在每块上加延迟）。
/// 以前是每 256KiB 睡 8ms，算下来只有 20 多 MB/s（176Mbps），而"复制文件粘贴到对方"走的是同一条
/// 文件通道、没有这个睡眠，能跑到 900Mbps——两边差了五六倍就是这么来的
const RATE: u64 = 120 * 1024 * 1024;

/// 收文件：本机没有界面进程时（无头虚拟机、只跑服务的机器）自己把文件取下来存进"下载\Airhand"
/// 界面开着就交给界面（它有进度、能暂停、能取消）
pub fn attach(offer: &RemoteOffer) {
    // 收文件一律走这里：界面上没有"对方的文件"那条提示的地方（被控端这一侧）也只能靠它，
    // 以前看到有界面就交出去，结果界面那边根本没收到事件，文件永远落不了盘
    let items = offer.items();
    let names: Vec<String> = items.iter().map(|i| i.path.join("/")).collect();
    log(&format!(
        "attach: {} 项 {names:?}（同会话 airhand.exe {} 个）",
        items.len(),
        ui_processes()
    ));
    let offer = offer.clone();
    tauri::async_runtime::spawn(async move {
        match save(&offer).await {
            Ok(paths) => {
                match crate::recv::dir() {
                    Ok(d) => log(&format!("收完了：{paths} 个，放在 {}", d.display())),
                    Err(e) => log(&format!("收完了：{paths} 个，但找不到下载文件夹：{e}")),
                }
                info!(count = paths, "saved the files the other side sent")
            }
            Err(e) => {
                log(&format!("收文件失败：{e:#}"));
                warn!("can't save the files the other side sent: {e:#}")
            }
        }
    });
}

/// 双栏互传：对方主动发的，**存到它指定的目录**（`dest` 是它那边写的本机路径段：`["C:", "Users", "x"]`），
/// 不进剪贴板、也不进"下载\Airhand"。走的是和复制粘贴完全一样的那条路（文件通道上的额度流），
/// 所以能跑满网卡；这边只管把取到的块写进文件。
pub fn attach_into(offer: RemoteOffer, dest: Vec<String>) {
    let Some(base) = root_of(&dest) else {
        log(&format!("双栏：路径不对劲 {dest:?}，不存"));
        offer.ready();
        return;
    };
    log(&format!("双栏：存到 {}", base.display()));
    // 告诉控制端"收下了"：它那边在等这个公告的 Ready 才不再扣住输入（见 airhand_link Controller::input）。
    // 以前这里没回，控制端一直以为公告还没放好，之后所有输入每 1 秒才放出一批，画面/光标一秒动一下
    offer.ready();
    tauri::async_runtime::spawn(async move {
        match save_to(&offer, &base).await {
            Ok(n) => log(&format!("双栏：存完了 {n} 个，在 {}", base.display())),
            Err(e) => log(&format!("双栏：存失败 {e:#}")),
        }
    });
}

/// 对方写的目录 → 本机路径。第一段是盘符（`C:`）、根（`/`）或者 UNC 的名字；之后的每一段都必须是普通的文件名
pub(crate) fn root_of(dest: &[String]) -> Option<std::path::PathBuf> {
    let (first, rest) = dest.split_first()?;
    let head = first.trim_end_matches(['/', '\\']);
    let ok_root = cfg!(windows)
        && head.len() == 2
        && head.ends_with(':')
        && head.starts_with(|c: char| c.is_ascii_alphabetic());
    let ok_unix = !cfg!(windows) && head.is_empty();
    if !ok_root && !ok_unix {
        return None;
    }
    // 盘符根必须带回分隔符：`Path::new("C:").join("x")` 得到的是 "C:x"——盘符相对路径，
    // 会落到进程当前目录（Explorer 里就表现为"传成功了，可那个文件夹里没有"）。
    let mut p = if cfg!(windows) {
        std::path::PathBuf::from(format!("{head}\\"))
    } else {
        std::path::PathBuf::from(first)
    };
    for seg in rest {
        if !airhand_proto::files::valid_name(seg) {
            return None;
        }
        p.push(seg);
    }
    Some(p)
}

/// 存到 `base` 下面（同名就覆盖，和复制粘贴一样）
async fn save_to(offer: &RemoteOffer, base: &std::path::Path) -> anyhow::Result<usize> {
    tokio::fs::create_dir_all(base).await.map_err(io)?;
    let mut saved = 0;
    for item in offer.items().iter().cloned() {
        saved += match item.kind {
            FileKind::Dir => save_dir_to(offer, &item.path, &base.join(item.name())).await?,
            FileKind::File => save_file_to(offer, &item, &base.join(item.name())).await?,
            // 链接不跟（对面那边也可能指向别处），跳过
            _ => 0,
        };
    }
    Ok(saved)
}

async fn save_dir_to(
    offer: &RemoteOffer,
    path: &[String],
    dir: &std::path::Path,
) -> anyhow::Result<usize> {
    tokio::fs::create_dir_all(dir).await.map_err(io)?;
    let mut saved = 0;
    for e in offer.list(path, true).await.map_err(file_error)? {
        let target = e.path.iter().fold(dir.to_path_buf(), |p, s| p.join(s));
        match e.kind {
            FileKind::Dir => {
                tokio::fs::create_dir_all(&target).await.map_err(io)?;
            }
            FileKind::File => saved += save_file_to(offer, &e, &target).await?,
            _ => {}
        }
    }
    Ok(saved)
}

/// 一个文件：一块一块地取，直接写进目标文件（先写 `.airhand-part`，收完了才改名，取消不会留下半个正经文件）
async fn save_file_to(
    offer: &RemoteOffer,
    entry: &FileEntry,
    target: &std::path::Path,
) -> anyhow::Result<usize> {
    if let Some(dir) = target.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(io)?;
    }
    let part = target.with_file_name(format!(
        "{}.airhand-part",
        target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    let mut file = offer.open(entry.path.clone(), entry.size, entry.mtime);
    airhand_link::trace::line(
        "bulk",
        format!("收文件开始：{}，{} 字节", target.display(), entry.size),
    );
    let mut out = tokio::fs::File::create(&part).await.map_err(io)?;
    // 一次要 1MiB（4 块）：块越大，每条请求的固定开销越不显眼
    let mut buf = vec![0u8; CHUNK * 4];
    loop {
        match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                // 收大块的时候画面排的队、掉的帧是我们自己灌满链路造成的，不是网络变差：
                // 不告诉码率控制，它会把码率按到地板（目标/6），传完还要十几秒才爬回来（见 flow::note_bulk）
                airhand_link::flow::note_bulk();
                use tokio::io::AsyncWriteExt;
                if let Err(e) = out.write_all(&buf[..n]).await {
                    let _ = tokio::fs::remove_file(&part).await;
                    return Err(io(e));
                }
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&part).await;
                return Err(file_error(e));
            }
        }
    }
    use tokio::io::AsyncWriteExt;
    out.flush().await.map_err(io)?;
    drop(out);
    tokio::fs::rename(&part, target).await.map_err(io)?;
    airhand_link::trace::line("bulk", format!("收文件结束：{}", target.display()));
    log(&format!("双栏：存好了 {}", target.display()));
    Ok(1)
}

/// 同一个会话里有几个 airhand.exe（只用来写日志：判断"界面会不会自己收"不可靠）
fn ui_processes() -> u32 {
    #[cfg(windows)]
    {
        let me = std::process::id();
        let mut session = u32::MAX;
        let _ = unsafe {
            windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(me, &mut session)
        };
        process_count(session)
    }
    #[cfg(not(windows))]
    {
        1
    }
}

/// 同一个会话里有几个 airhand.exe（包括自己）
#[cfg(windows)]
fn process_count(session: u32) -> u32 {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };

    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return 1;
    };
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut count = 0;
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        let name = String::from_utf16_lossy(&entry.szExeFile[..])
            .trim_end_matches('\0')
            .to_ascii_lowercase();
        if name == "airhand.exe" {
            let mut s = u32::MAX;
            let _ = unsafe {
                windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(
                    entry.th32ProcessID,
                    &mut s,
                )
            };
            if s == session {
                count += 1;
            }
        }
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(snapshot) };
    count.max(1)
}

/// 把公告里的东西全取下来，返回存了几个文件
async fn save(offer: &RemoteOffer) -> anyhow::Result<usize> {
    let mut saved = 0;
    for item in offer.items().iter().cloned() {
        saved += match item.kind {
            FileKind::Dir => save_dir(offer, &item.path, &item.path.join("/")).await?,
            FileKind::File => save_file(offer, &item, &item.path.join("/")).await?,
            // 链接不跟（对方那边也可能指向别处），跳过；不认识的类型也不要
            _ => 0,
        };
    }
    Ok(saved)
}

/// 目录：先建目录，再按相对路径一样一样建
async fn save_dir(offer: &RemoteOffer, path: &[String], rel: &str) -> anyhow::Result<usize> {
    log(&format!("建目录 {rel}"));
    crate::recv::mkdir(rel).map_err(io)?;
    let mut saved = 0;
    for e in offer.list(path, true).await.map_err(file_error)? {
        let child = e.path.join("/");
        let target = format!("{rel}/{child}");
        match e.kind {
            FileKind::Dir => {
                crate::recv::mkdir(&target).map_err(io)?;
            }
            FileKind::File => saved += save_file(offer, &e, &target).await?,
            _ => {}
        }
    }
    Ok(saved)
}

/// 一个文件：一块一块读，写进下载文件夹（重名由 recv 处理）
async fn save_file(offer: &RemoteOffer, entry: &FileEntry, rel: &str) -> anyhow::Result<usize> {
    log(&format!("取文件 {rel}（{} 字节）", entry.size));
    let mut file = offer.open(entry.path.clone(), entry.size, entry.mtime);
    let id = crate::recv::begin(rel).map_err(|e| {
        log(&format!("建不了 {rel}：{e}"));
        io(e)
    })?;
    // 一次要 1MiB（4 块）：块越大，每条请求的固定开销越不显眼
    let mut buf = vec![0u8; CHUNK * 4];
    let started = std::time::Instant::now();
    let mut got: u64 = 0;
    loop {
        match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                // 同上：收文件的这段时间，画面掉帧是这条链路被自己占满的，别让码率控制当网络丢包
                airhand_link::flow::note_bulk();
                if let Err(e) = crate::recv::write(id, &buf[..n]) {
                    crate::recv::abort(id);
                    return Err(io(e));
                }
                got += n as u64;
            }
            Err(e) => {
                crate::recv::abort(id);
                return Err(file_error(e));
            }
        }
        // 让对方喘口气：按累计字节算该等到什么时候，别在每一块上都加固定延迟
        let due = Duration::from_secs_f64(got as f64 / RATE as f64);
        let elapsed = started.elapsed();
        if due > elapsed {
            tokio::time::sleep(due - elapsed).await;
        }
    }
    let path = crate::recv::end(id).map_err(|e| {
        log(&format!("收尾失败 {rel}：{e}"));
        io(e)
    })?;
    log(&format!("存好了 {rel} → {path}"));
    Ok(1)
}

/// 往 %ProgramData%\Airhand\recv.log 记一行（出了问题能看出断在哪一步）
pub fn log(msg: &str) {
    use std::io::Write;
    let dir = std::env::var_os("ProgramData")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\ProgramData"))
        .join("Airhand");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("recv.log"))
    {
        let _ = writeln!(f, "[{}] {msg}", chrono_like());
    }
}

fn chrono_like() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}s", now.as_secs())
}

fn io(e: std::io::Error) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

fn file_error(e: FileError) -> anyhow::Error {
    anyhow::anyhow!("{e:?}")
}
