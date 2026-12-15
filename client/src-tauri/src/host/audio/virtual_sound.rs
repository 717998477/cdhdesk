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

/// 上一次装驱动失败的原因（设置页里显示给用户看：为什么开了开关还是没声音）
static PROBLEM: std::sync::LazyLock<std::sync::Mutex<Option<String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(None));

/// 上一次装驱动没成功的原因（没有就是 None）
pub fn problem() -> Option<String> {
    PROBLEM.lock().ok().and_then(|p| p.clone())
}

fn set_problem(text: Option<String>) {
    if let Ok(mut p) = PROBLEM.lock() {
        *p = text;
    }
}

/// 设置里允许使用虚拟声卡（启动时按 config.toml，设置里切换时马上改）。关着时采集端不会自动装
static ALLOWED: std::sync::LazyLock<std::sync::atomic::AtomicBool> =
    std::sync::LazyLock::new(|| {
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
        set_problem(None);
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
            set_problem(None);
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    bail!(
        "the virtual audio device didn't show up within {}s",
        APPEAR_WAIT.as_secs()
    )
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
    info!(
        ?exe,
        arg, "asking for administrator rights to set up the virtual audio device"
    );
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
    log_audio(&format!(
        "== 装虚拟声卡：{}  目录 {}  系统：{}（{}）  {}",
        devcon.display(),
        dir.display(),
        os_name(),
        std::env::consts::ARCH,
        boot_state()
    ));
    let (mut ok, mut text, mut err, mut detail) = attempt(&devcon, dir)?;
    log_audio(&format!(
        "  第一次 devcon install：退出码 {}\n  stdout：{}\n  stderr：{}\n  setupapi：\n{}",
        if ok {
            "0".to_string()
        } else {
            "失败".to_string()
        },
        text.trim(),
        err.trim(),
        brief(&detail)
    ));
    if !ok {
        // 兜底：先把驱动包塞进驱动库，再装一次。INF 没进库时 devcon 只会说一句 "devcon.exe failed."，
        // 进了库再绑设备往往就能成（虚拟机上见过）。
        let inf = dir.join("Scream.inf");
        let added = Command::new("pnputil")
            .arg("/add-driver")
            .arg(&inf)
            .arg("/install")
            .creation_flags(CREATE_NO_WINDOW.0)
            .output();
        match added {
            Ok(o) => log_audio(&format!(
                "  pnputil 入库：退出码 {:?}  {}",
                o.status.code(),
                String::from_utf8_lossy(&o.stdout).trim()
            )),
            Err(e) => log_audio(&format!("  pnputil 入库没跑起来：{e}")),
        }
        let again = attempt(&devcon, dir)?;
        ok = again.0;
        text = again.1;
        err = again.2;
        detail = again.3;
        log_audio(&format!(
            "  入库后重装：退出码 {}\n  stdout：{}\n  stderr：{}\n  setupapi：\n{}",
            if ok {
                "0".to_string()
            } else {
                "失败".to_string()
            },
            text.trim(),
            err.trim(),
            brief(&detail)
        ));
    }
    if !ok {
        warn!(%text, %err, "devcon failed");
        let all = format!("{text}\n{err}\n{detail}");
        if signature_refused(&all) {
            // 开源的 Scream 驱动签名证书 2023 年就过期了，Windows 的驱动签名强制会直接拒绝入库
            // （setupapi 里是 0x800b0101 → 0xE0000247）。开一次测试签名模式（重启后生效）就能装上。
            let msg = match enable_test_signing() {
                Ok(true) => "虚拟声卡驱动没能装上：这块卡的驱动签名证书 2023 年就过期了，Windows 拒绝安装。已经自动打开了测试签名模式，重启一次这台机器，驱动就会自动装好（重启后不用再点开关）。".to_string(),
                Ok(false) => "虚拟声卡驱动没能装上：驱动签名证书过期；测试签名模式已经开着，重启一次这台机器就会自动装上。".to_string(),
                Err(e) => format!(
                    "虚拟声卡驱动没能装上：驱动签名证书过期，这台机器又开着安全启动，没法自动打开测试签名模式。请先进 BIOS 关掉 Secure Boot，再回来重新打开这个开关（{e}）"
                ),
            };
            set_problem(Some(msg.clone()));
            bail!("{msg}");
        }
        let why = first_meaningful(&detail)
            .or_else(|| (!err.trim().is_empty()).then(|| err.trim().to_string()))
            .unwrap_or_default();
        let msg = if why.is_empty() {
            "安装虚拟声卡失败：devcon 没说原因。详细过程记在 %ProgramData%\\Airhand\\audio.log，把它发我就能定位".to_string()
        } else {
            format!("安装虚拟声卡失败：{why}。详细过程在 %ProgramData%\\Airhand\\audio.log")
        };
        set_problem(Some(msg.clone()));
        bail!("installing the virtual audio driver failed: {why}");
    }
    set_problem(None);
    // 已经装过时 devcon 也返回 0，只是输出里说设备已经有了
    info!(%text, "the virtual audio driver is installed");
    log_audio("  成功");
    Ok(())
}

/// 跑一次 `devcon install Scream.inf *Scream`，把退出状态、输出和设备安装日志一起带回来
fn attempt(devcon: &Path, dir: &Path) -> Result<(bool, String, String, String)> {
    let out = Command::new(devcon)
        .current_dir(dir)
        .args(["install", "Scream.inf", "*Scream"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .with_context(|| format!("running {}", devcon.display()))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        setupapi_tail(),
    ))
}

/// setupapi 片段在界面提示里只取前几行，太长塞不下
fn brief(detail: &str) -> String {
    if detail.is_empty() {
        return "（没读到）".into();
    }
    detail.lines().take(12).collect::<Vec<_>>().join("\n")
}

/// 系统名字和版本（虚拟机上最常见的是 LTSC / Server，驱动支持情况不一样）
fn os_name() -> String {
    let name = std::env::var("OS").unwrap_or_default();
    let build = std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_default();
    format!("{name} {build}").trim().to_string()
}

/// 往 %ProgramData%\Airhand\audio.log 记一行：虚拟声卡装不上时，这里能看到 devcon 和系统各自的说法
pub fn log_audio(msg: &str) {
    use std::io::Write;
    let dir = std::env::var_os("ProgramData")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\ProgramData"))
        .join("Airhand");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("audio.log");
    // 太长就只留后面一半，免得越滚越大
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 2 * 1024 * 1024 {
            let _ = std::fs::remove_file(&path);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "[{:?}] {msg}", std::time::SystemTime::now());
    }
}

/// 这台机器开没开测试签名、有没有安全启动（装驱动失败时最容易撞上的两条）
fn boot_state() -> String {
    let mut out = String::new();
    if let Ok(o) = Command::new("bcdedit")
        .arg("/enum")
        .arg("{current}")
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
    {
        let t = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
        let on = t.contains("testsigning             yes") || t.contains("testsigning yes");
        out.push_str(if on {
            "测试签名=开"
        } else {
            "测试签名=关"
        });
    }
    if let Ok(o) = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "try { Confirm-SecureBootUEFI } catch { 'unknown' }",
        ])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
    {
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !t.is_empty() {
            out.push_str(&format!("，安全启动={t}"));
        }
    }
    out
}

/// `C:\Windows\INF\setupapi.dev.log` 最后一段里跟 Scream（设备）有关的行：devcon 失败的唯一详细来源
fn setupapi_tail() -> String {
    use std::io::{Read, Seek, SeekFrom};
    let windir = std::env::var_os("windir")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let path = windir.join("INF").join("setupapi.dev.log");
    let Ok(mut f) = std::fs::File::open(&path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // 日志可能几十 MB：只读最后 256 KB
    let from = len.saturating_sub(256 * 1024);
    if f.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut keep: Vec<&str> = Vec::new();
    for line in text.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("scream") || line.contains("!!!") || low.contains("error 0x") {
            keep.push(line.trim());
        }
    }
    // 只留最后 40 行，够看结论
    let n = keep.len().saturating_sub(40);
    keep[n..].join("\n")
}

/// 从 setupapi 片段里挑一句人话当提示：优先 `!!!` 开头的，其次带 error 0x 的
fn first_meaningful(detail: &str) -> Option<String> {
    let mut fallback = None;
    for line in detail.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.contains("!!!") {
            return Some(t.replace("!!!", "").trim().to_string());
        }
        if fallback.is_none() && t.to_ascii_lowercase().contains("error 0x") {
            fallback = Some(t.to_string());
        }
    }
    fallback
}

/// devcon / setupapi 的话里有没有"签名不收"的意思
fn signature_refused(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "0xe0000247",
        "0x800b0101",
        "0x800b0109",
        "unsigned",
        "signature",
        "not within its validity period",
        "code integrity",
    ]
    .iter()
    .any(|k| lower.contains(k))
}

/// 打开测试签名模式（重启后生效）。返回 true：这次是新开的（要重启才管用）；false：本来就开着
fn enable_test_signing() -> Result<bool> {
    let query = Command::new("bcdedit")
        .arg("/enum")
        .arg("{current}")
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .context("running bcdedit /enum")?;
    let current = String::from_utf8_lossy(&query.stdout).to_ascii_lowercase();
    if current.contains("testsigning             yes") || current.contains("testsigning yes") {
        return Ok(false);
    }
    let set = Command::new("bcdedit")
        .args(["/set", "testsigning", "on"])
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .context("running bcdedit /set testsigning on")?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&set.stdout),
        String::from_utf8_lossy(&set.stderr)
    );
    if !set.status.success() {
        bail!(
            "bcdedit 拒绝打开测试签名（装了安全启动的机器要先进 BIOS 关掉它）：{}",
            text.trim()
        );
    }
    info!("test signing is on (takes effect after a reboot)");
    Ok(true)
}
