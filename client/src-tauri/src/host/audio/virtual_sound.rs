//! 虚拟声卡：没有输出设备的机器（虚拟机、无头服务器）上装一块开源的 Scream 虚拟声卡。
//!
//! 被控端采集的是**默认输出设备**的环回（[`super::wasapi::Loopback`]）：这台机器一块声卡都没有时，
//! 环回打不开，控制端就听不到任何声音（连系统提示音都没有）。这里在打不开的时候装一块虚拟声卡，
//! 系统就有了默认输出设备，环回能打开，程序播放的声音也真的进了这块设备。
//!
//! 驱动随安装包带着（`audio\`，见 `windows/audio/README.md`）：Scream（MIT，<https://github.com/duncanthrax/scream>），
//! 用它自己的 INF 和微软的 `devcon` 装（这个设备不在总线上，是 root 枚举的，`pnputil` 装不了）。
//! 驱动不是微软签名的，Windows 可能弹出"要安装这个设备软件吗"：服务（SYSTEM）里装通常不问。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use std::os::windows::process::CommandExt;
use tracing::{info, warn};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// 装好之后等设备出来最多这么久（音频服务枚举它还要一会儿）
const APPEAR_WAIT: Duration = Duration::from_secs(20);

/// 安装目录里的 `audio\`：Scream 的驱动和 devcon
fn bundled() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("audio");
    dir.join("Scream.inf").is_file().then_some(dir)
}

/// 这台机器有默认的输出设备（有真声卡、已经装过虚拟声卡）
pub fn has_output() -> bool {
    super::wasapi::has_output()
}

/// 没有输出设备时装一块虚拟声卡（已经有了、安装包里没带驱动时什么也不做）。要管理员权限：服务里是 SYSTEM，
/// 仅为当前用户安装时是登录的用户（装驱动要 UAC，装不上就只记一条日志）
pub fn ensure() -> Result<()> {
    if has_output() {
        return Ok(());
    }
    let Some(dir) = bundled() else {
        bail!("no audio output device, and the virtual audio driver isn't bundled");
    };
    install(&dir)?;
    let deadline = Instant::now() + APPEAR_WAIT;
    while Instant::now() < deadline {
        if has_output() {
            info!("the virtual audio device is up");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    bail!("the virtual audio device didn't show up within {}s", APPEAR_WAIT.as_secs())
}

/// 装上（升级）虚拟声卡驱动并启用这个设备。`dir`：安装目录里的 `audio\`
pub fn install(dir: &Path) -> Result<()> {
    let devcon = dir.join("devcon-x64.exe");
    ensure!(devcon.is_file(), "{} is missing", devcon.display());
    ensure!(
        dir.join("Scream.inf").is_file(),
        "{} is missing",
        dir.join("Scream.inf").display()
    );
    info!(dir = %dir.display(), "installing the virtual audio driver");
    // devcon 把结果打在标准输出上：成功了是 "Device node created" / "Drivers installed successfully"
    let out = Command::new(&devcon)
        .current_dir(dir)
        .args(["install", "Scream.inf", "*Scream"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .with_context(|| format!("running {}", devcon.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        warn!(code = out.status.code(), %text, %err, "devcon failed");
        bail!("installing the virtual audio driver failed: {}", err.trim());
    }
    // 已经装过时 devcon 也返回 0，只是输出里说设备已经有了
    info!(%text, "the virtual audio driver is installed");
    Ok(())
}
