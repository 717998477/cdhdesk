//! 没人开界面的时候也要把文件收下来（服务里的被控端、远程电脑上界面没开）。
//!
//! 以前收文件全靠界面（`client/src/lib/files.ts` 的 `downloadToFolder`，能暂停、能取消）；
//! 界面没开着（无头虚拟机、只跑服务的机器）就没人接，发的那边一直"等对方下载"。
//! 这里接住这种情形：本机没有界面进程时，直接把对方发来的文件取下来，写进
//! [`crate::recv::dir`] 那个"下载\Airhand"里。

use std::time::Duration;

use airhand_link::files::RemoteOffer;
use airhand_proto::files::FileEntry;
use airhand_proto::files::{FileError, FileKind};
use tracing::{info, warn};

/// 一次读多少（和界面的块一样大，见 `airhand_proto::files::CHUNK`）
const CHUNK: usize = airhand_proto::files::CHUNK as usize;

/// 收文件：本机没有界面进程时（无头虚拟机、只跑服务的机器）自己把文件取下来存进"下载\Airhand"
/// 界面开着就交给界面（它有进度、能暂停、能取消）
pub fn attach(offer: &RemoteOffer) {
    log(&format!("attach: {} 项", offer.items().len()));
    if ui_attached() {
        log("有界面在跑，交给界面收");
        return;
    }
    let offer = offer.clone();
    tauri::async_runtime::spawn(async move {
        match save(&offer).await {
            Ok(paths) => {
                log(&format!("收完了：{paths} 个"));
                info!(count = paths, "received files without a UI (saved to Downloads)")
            }
            Err(e) => {
                log(&format!("收文件失败：{e:#}"));
                warn!("can't save the files the other side sent: {e:#}")
            }
        }
    });
}

/// 本机还有别的 Airhand 界面进程吗（有的话界面自己收文件）
fn ui_attached() -> bool {
    #[cfg(windows)]
    {
        // 服务里的被控端（--agent）在用户的会话里跑：同会话里还有一个 airhand.exe 就是界面
        let me = std::process::id();
        let mut session = u32::MAX;
        let _ = unsafe {
            windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(me, &mut session)
        };
        process_count(session) > 1
    }
    #[cfg(not(windows))]
    {
        // 别的平台被控端就在界面进程里（命令行 agent 不常见）：一律算有界面
        true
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
    let mut file = offer.open(entry.path.clone(), entry.size, entry.mtime);
    let id = crate::recv::begin(rel).map_err(io)?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if let Err(e) = crate::recv::write(id, &buf[..n]) {
                    crate::recv::abort(id);
                    return Err(io(e));
                }
            }
            Err(e) => {
                crate::recv::abort(id);
                return Err(file_error(e));
            }
        }
        // 让对方喘口气：别把一条通道全占了（太快的话画面和大文件抢带宽，会话会掉）
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    crate::recv::end(id).map_err(io)?;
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
