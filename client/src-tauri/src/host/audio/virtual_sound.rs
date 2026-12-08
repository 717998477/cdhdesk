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

/// 设置里允许使用虚拟声卡（启动时按 config.toml，设置里切换时马上改）。关着时采集端不会自动装
static ALLOWED: std::sync::LazyLock<std::sync::atomic::AtomicBool> = std::sync::LazyLock::new(|| {
    std::sync::atomic::AtomicBool::new(crate::config::settings().virtual_sound)
});

/// 设置里允许使用虚拟声卡
pub fn allowed() -> bool {
    ALLOWED.load(std::sync::atomic::Ordering::Relaxed)
}

fn set_allowed(on: bool) {
    ALLOWED.store(on, std::sync::atomic::Ordering::Relaxed);
}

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

/// 设置里打开了"使用虚拟声卡"：装（或者本来就有）。没有管理员权限（仅为当前用户安装）时弹 UAC 让用户确认，
/// 由提升权限的 `airhand.exe --install-audio` 去装——Windows 可能顺便弹出"要安装这个设备的软件吗"
pub fn switch_on() -> Result<()> {
    set_allowed(true);
    if has_output() {
        // 已经有输出设备（真声卡，或者装过虚拟声卡）：不用再做
        return Ok(());
    }
    if elevated() {
        return ensure();
    }
    request("--install-audio")
}

/// 设置里关掉了"使用虚拟声卡"：把装过的虚拟声卡删掉（要管理员权限，没有的话弹 UAC，由 `--uninstall-audio` 去做）
pub fn switch_off() -> Result<()> {
    set_allowed(false);
    if elevated() {
        return remove();
    }
    request("--uninstall-audio")
}

/// 删掉虚拟声卡设备（驱动留着，再打开时不用重新装）
pub fn remove() -> Result<()> {
    let Some(dir) = bundled() else {
        info!("the virtual audio driver isn't bundled, nothing to remove");
        return Ok(());
    };
    let devcon = dir.join("devcon-x64.exe");
    ensure!(devcon.is_file(), "{} is missing", devcon.display());
    let out = Command::new(&devcon)
        .current_dir(&dir)
        .args(["remove", "*Scream"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .with_context(|| format!("running {}", devcon.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    // 没装过时 devcon 也返回 0：输出里说没有匹配的设备
    if !out.status.success() {
        warn!(code = out.status.code(), %text, %err, "devcon remove failed");
    }
    info!(%text, "the virtual audio device is removed");
    Ok(())
}

/// 本进程有管理员权限（服务里是 SYSTEM）
fn elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut core::ffi::c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// 没有管理员权限：用 `runas` 重新运行自己（弹 UAC），在提升后的进程里做（`--install-audio` / `--uninstall-audio`）
fn request(arg: &str) -> Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let exe = std::env::current_exe().context("finding airhand.exe")?;
    info!(?exe, arg, "asking for administrator rights to set up the virtual audio device");
    let r = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(exe.as_os_str()),
            &HSTRING::from(arg),
            None,
            SW_SHOWNORMAL,
        )
    };
    // 返回值大于 32 表示成功（UAC 被拒绝时是 ERROR_CANCELLED 之类的小值），不算错误：只是没做
    if r.0 as usize <= 32 {
        bail!("asking for administrator rights failed ({:?})", r);
    }
    Ok(())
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
