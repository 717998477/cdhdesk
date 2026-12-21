//! 更新的网络部分（查发布、下载）和各平台怎么装新版本。
//!
//! * **Windows**：以被动模式运行安装包（`/P`：有进度条、不问问题）。为所有用户安装的那一份要管理员权限：
//!   以管理员身份运行（用户账户控制的确认）。安装包先停下这一份 Airhand（旧版本的 `--stop`，托盘也退出），
//!   装完再以登录的用户的身份打开托盘（见 `windows/hooks.nsh`）。所以托盘只管启动安装包，之后被它关掉；
//! * **macOS**：挂载下载的 dmg，把里面的 Airhand.app 复制到现在这个 App 的旁边，两个换一下名字，
//!   退出之后由一个小脚本删掉旧的、打开新的。在普通用户写不了的地方（例如标准账户的"应用程序"文件夹）换不了：
//!   提示用管理员账户更新，或者手动下载。下载的文件没有"隔离"标记（不是浏览器下载的），新的 App 不会被
//!   门禁（Gatekeeper）拦下；不过它是 ad-hoc 签名的，换了版本系统就不认之前给的"屏幕与系统录音""辅助功能"权限了，
//!   要重新允许一次（和手动更新一样）。旧的权限记录在系统设置里还显示为打开、其实不管用，不删掉的话新版本加不进去，
//!   所以退出之后、打开新的之前清除它们（`tccutil reset All <bundle ID>`，和卸载一样），新版本像第一次安装那样请求权限；
//! * **Linux**：`pkexec apt-get install <deb>`（系统弹出输入管理员密码的对话框），装好后由小脚本等本进程退出再打开新的。
//!   只在用 deb 装的（`/usr/bin/airhand`）上这样做。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::{debug, warn};

use super::{
    ASSET_SUFFIX, Asset, Channel, GhRelease, Release, UpdateProblem, manifest, pick, sum_of,
};

/// 下载目录的前缀（见 [`download_root`]）
pub(super) const DIR_PREFIX: &str = "airhand-update-";
/// 安装包不会有这么大：超过了就不是它
pub(super) const MAX_SIZE: u64 = 512 << 20;

/// 这一份 Airhand 怎么装新版本
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// 不能自己装（调试构建、不是用安装包装的……）：打开发布页面，手动下载
    Manual,
    /// Windows 为所有用户安装：以管理员身份运行安装包
    #[cfg(windows)]
    WindowsAllUsers,
    /// Windows 仅为当前用户安装
    #[cfg(windows)]
    WindowsUser,
    /// macOS：换掉这个 App
    #[cfg(target_os = "macos")]
    App(PathBuf),
    /// Linux：用 deb 装的，这是装好的程序（`/usr/bin/airhand`）
    #[cfg(target_os = "linux")]
    Deb(PathBuf),
    /// 测试重试流程，不实际运行安装包
    #[cfg(test)]
    Decline,
}

impl Target {
    /// 看看这一份 Airhand 是怎么装的。`service_mode` / `user_install`：Windows 为所有用户 / 仅为当前用户安装（见 `crate::winsvc`）
    #[cfg_attr(not(windows), allow(unused_variables))]
    pub fn detect(service_mode: bool, user_install: bool) -> Target {
        #[cfg(windows)]
        {
            if cfg!(debug_assertions) {
                Target::Manual
            } else if service_mode {
                Target::WindowsAllUsers
            } else if user_install {
                Target::WindowsUser
            } else {
                Target::Manual
            }
        }
        #[cfg(target_os = "macos")]
        {
            // 从下载目录、磁盘映像里直接打开的 App 被系统挪到临时位置运行（App Translocation），换不了
            match crate::login_item::bundle() {
                Some(app)
                    if app.parent().is_some()
                        && !app.to_string_lossy().contains("/AppTranslocation/") =>
                {
                    Target::App(app)
                }
                _ => Target::Manual,
            }
        }
        #[cfg(target_os = "linux")]
        {
            let exe = std::env::current_exe().and_then(|p| p.canonicalize());
            match exe {
                Ok(exe)
                    if exe == Path::new("/usr/bin/airhand")
                        && Path::new("/usr/bin/dpkg").exists() =>
                {
                    Target::Deb(exe)
                }
                _ => Target::Manual,
            }
        }
    }

    pub fn can_install(&self) -> bool {
        !matches!(self, Target::Manual)
    }
}

// ───────────────────────────── 网络 ─────────────────────────────

/// 连 GitHub 用的 HTTP 客户端。证书按系统的信任列表校验；代理：环境变量（`HTTPS_PROXY` 等），Windows 上还有系统的代理设置
pub(super) fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig};
    ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(format!(
            "Airhand/{} ({})",
            crate::config::VERSION,
            std::env::consts::OS
        ))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // 下载不限总时长（慢的网络上要好几分钟），一分钟收不到数据就算断了
        .timeout_per_read(Some(Duration::from_secs(60)))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent()
}

/// 给日志和界面看的错误（英文）
fn describe(e: ureq::Error) -> String {
    match e {
        // 不登录的 API 每个 IP 每小时 60 次
        ureq::Error::StatusCode(c @ (403 | 429)) => {
            format!("request refused (HTTP {c}, rate limited?), try again later")
        }
        ureq::Error::StatusCode(c) => format!("HTTP {c}"),
        e => e.to_string(),
    }
}

/// 这个通道上的发布：正式版问 GitHub 标成"最新"的那一个（发布流程把每个正式版标成最新），预发布版要最近的 30 个
pub(super) fn releases(
    agent: &ureq::Agent,
    repo: &str,
    channel: Channel,
    proxy: &str,
) -> Result<Vec<GhRelease>, String> {
    let url = match channel {
        Channel::Stable => format!("https://api.github.com/repos/{repo}/releases/latest"),
        Channel::Prerelease => format!("https://api.github.com/repos/{repo}/releases?per_page=30"),
    };
    let resp = agent
        .get(format!("{proxy}{url}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call();
    let mut resp = match resp {
        Ok(r) => r,
        // 还没有正式版
        Err(ureq::Error::StatusCode(404)) if channel == Channel::Stable && proxy.is_empty() => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(describe(e)),
    };
    let text = resp
        .body_mut()
        .with_config()
        .limit(8 << 20)
        .read_to_string()
        .map_err(describe)?;
    let parsed = match channel {
        Channel::Stable => serde_json::from_str::<GhRelease>(&text).map(|r| vec![r]),
        Channel::Prerelease => serde_json::from_str::<Vec<GhRelease>>(&text),
    };
    parsed.map_err(|e| format!("unexpected answer from GitHub: {e}"))
}

/// 只有没编入公钥、且直连时才使用旧的 GitHub 摘要校验。签名清单缺失或不匹配绝不回退。
pub(super) fn check(
    agent: &ureq::Agent,
    repo: &str,
    channel: Channel,
    current: &semver::Version,
    proxy: &str,
    key: Option<&str>,
) -> Result<Option<Release>, UpdateProblem> {
    if !proxy.is_empty()
        && (key.is_none() || super::normalize_proxy(proxy).as_deref() != Some(proxy))
    {
        return Err(UpdateProblem::Manifest);
    }
    let list = releases(agent, repo, channel, proxy)
        .map_err(|detail| UpdateProblem::Network { detail })?;
    let Some(candidate) = pick(list, channel, current, repo, ASSET_SUFFIX) else {
        return Ok(None);
    };
    let Some(key) = key else {
        return Ok(Some(candidate));
    };
    let url = format!(
        "{proxy}https://github.com/{repo}/releases/download/v{}/Airhand-update.json",
        candidate.version
    );
    let net = |e| match e {
        ureq::Error::StatusCode(404) => UpdateProblem::Manifest,
        _ => UpdateProblem::Network {
            detail: describe(e),
        },
    };
    let text = agent
        .get(url)
        .call()
        .map_err(net)?
        .body_mut()
        .with_config()
        .limit(64 << 10)
        .read_to_string()
        .map_err(net)?;
    manifest::verify(&text, key, repo, &candidate, ASSET_SUFFIX, proxy)
        .map(Some)
        .ok_or(UpdateProblem::Manifest)
}

/// 下载目录在哪里：临时目录；Linux 上是只有本用户能进的 `XDG_RUNTIME_DIR`（`/tmp` 里别的用户可能抢先建同名的东西）
pub(super) fn download_root() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return dir;
    }
    std::env::temp_dir()
}

/// 这次下载用的目录（每次一个新的，只有本用户能进，之后启动时删掉，见 [`sweep`]）
fn new_download_dir() -> std::io::Result<PathBuf> {
    let dir = download_root().join(format!("{DIR_PREFIX}{:016x}", rand::random::<u64>()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// 已经校验过的安装包。即使校验值来自 SHA256SUMS.txt，重试时也不用再联网取一次。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Download {
    pub(super) path: PathBuf,
    asset: Asset,
    expected: [u8; 32],
}

impl Download {
    /// 用户上次没有授权：只复用同一个发布文件，而且要重新校验磁盘上的内容。
    pub(super) fn reuse(self, asset: &Asset) -> Option<Self> {
        let dir = self.path.parent()?;
        if !dir.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        if self.asset == *asset && self.verify().unwrap_or(false) {
            debug!("reusing {}", self.path.display());
            return Some(self);
        }
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(dir);
        None
    }

    fn verify(&self) -> std::io::Result<bool> {
        let meta = self.path.symlink_metadata()?;
        if !meta.is_file()
            || meta.len() > MAX_SIZE
            || (self.asset.size != 0 && meta.len() != self.asset.size)
        {
            return Ok(false);
        }
        let file = std::fs::File::open(&self.path)?;
        let mut hasher = Sha256::new();
        let read = std::io::copy(&mut file.take(meta.len() + 1), &mut hasher)?;
        let got: [u8; 32] = hasher.finalize().into();
        Ok(read == meta.len() && got == self.expected)
    }
}

/// 下载 `asset`，边下边算 SHA-256，和发布时记下的对不上就不要。`progress(已收到, 总共)`
pub(super) fn download(
    agent: &ureq::Agent,
    asset: &Asset,
    mut progress: impl FnMut(u64, u64),
) -> Result<Download, UpdateProblem> {
    let net = |e: ureq::Error| UpdateProblem::Network {
        detail: describe(e),
    };
    let io = |e: std::io::Error| UpdateProblem::Install {
        detail: format!("can't save the download: {e}"),
    };
    let expected = match (asset.sha256, &asset.sums) {
        (Some(h), _) => h,
        (None, Some(url)) => {
            let mut r = agent.get(url).call().map_err(net)?;
            let text = r
                .body_mut()
                .with_config()
                .limit(1 << 20)
                .read_to_string()
                .map_err(net)?;
            sum_of(&text, &asset.name).ok_or(UpdateProblem::Corrupted)?
        }
        // 没法校验：不装
        (None, None) => return Err(UpdateProblem::Corrupted),
    };
    let dir = new_download_dir().map_err(io)?;
    let path = dir.join(&asset.name);
    let resp = agent.get(&asset.url).call().map_err(net)?;
    let total = resp
        .body()
        .content_length()
        .filter(|&n| n > 0)
        .unwrap_or(asset.size);
    if total > MAX_SIZE {
        return Err(UpdateProblem::Corrupted);
    }
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(&path).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut received = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(UpdateProblem::Network {
                    detail: format!("download interrupted: {e}"),
                });
            }
        };
        received += n as u64;
        if received > MAX_SIZE {
            return Err(UpdateProblem::Corrupted);
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io)?;
        progress(received, total.max(received));
    }
    file.sync_all().map_err(io)?;
    drop(file);
    let got: [u8; 32] = hasher.finalize().into();
    if got != expected || (asset.size != 0 && received != asset.size) {
        warn!(
            received,
            size = asset.size,
            "the download doesn't match the published checksum"
        );
        let _ = std::fs::remove_dir_all(&dir);
        return Err(UpdateProblem::Corrupted);
    }
    debug!("downloaded {}", path.display());
    Ok(Download {
        path,
        asset: asset.clone(),
        expected,
    })
}

/// 删掉之前下载的文件（装完了就没用了），macOS 上还有换 App 时没删掉的旧 App
pub(super) fn sweep(target: &Target) {
    let remove = |dir: &Path, prefixes: &[&str]| {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if prefixes.iter().any(|p| name.starts_with(p)) {
                let path = entry.path();
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => debug!("removed {}", path.display()),
                    Err(e) => debug!("can't remove {}: {e}", path.display()),
                }
            }
        }
    };
    remove(&download_root(), &[DIR_PREFIX]);
    #[cfg(target_os = "macos")]
    if let Target::App(app) = target
        && let Some(parent) = app.parent()
    {
        remove(parent, &[macos::STAGED, macos::OLD]);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = target;
}

// ───────────────────────────── 安装 ─────────────────────────────

/// 装完之后
pub(super) enum Done {
    /// 新版本已经就位：退出，重新打开已经安排好了
    #[cfg_attr(windows, allow(dead_code))]
    Restart,
    /// 安装包运行完了，本进程还在（Windows）
    #[cfg_attr(not(windows), allow(dead_code))]
    InstallerExited,
}

pub(super) fn install(target: &Target, file: &Path) -> Result<Done, UpdateProblem> {
    match target {
        Target::Manual => Err(UpdateProblem::Install {
            detail: "this copy of Airhand can't update itself".into(),
        }),
        #[cfg(test)]
        Target::Decline => Err(UpdateProblem::Declined),
        #[cfg(windows)]
        Target::WindowsAllUsers => windows::run_installer(file, true),
        #[cfg(windows)]
        Target::WindowsUser => windows::run_installer(file, false),
        #[cfg(target_os = "macos")]
        Target::App(app) => macos::replace(app, file),
        #[cfg(target_os = "linux")]
        Target::Deb(exe) => linux::install(exe, file),
    }
}

/// 在浏览器里打开项目或发布页面。只打开 GitHub 的地址
pub fn open_url(url: &str) {
    if !url.starts_with("https://github.com/") {
        return;
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        #[cfg(windows)]
        windows::open(&url);
        #[cfg(target_os = "macos")]
        let r = std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .status();
        #[cfg(target_os = "linux")]
        let r = std::process::Command::new("xdg-open").arg(&url).status();
        #[cfg(not(windows))]
        if let Err(e) = r {
            warn!("can't open {url}: {e}");
        }
    });
}

/// macOS / Linux：等本进程退出之后在后台运行 `script`（`$1` 是本进程的 pid，后面是 `args`）。
/// 脚本在自己的会话里（setsid），本进程退出时不会跟着结束
#[cfg(unix)]
fn after_exit(script: &str, args: &[&std::ffi::OsStr]) -> Result<(), UpdateProblem> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg(script)
        .arg("sh")
        .arg(std::process::id().to_string())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid 是异步信号安全的
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(drop).map_err(|e| UpdateProblem::Install {
        detail: format!("can't schedule the restart: {e}"),
    })
}

#[cfg(windows)]
mod windows {
    use std::path::Path;

    use tracing::{info, warn};
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
        ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    use super::{Done, UpdateProblem};

    /// 安装包没有提升权限、又需要管理员权限时的退出码（见 hooks.nsh）
    const ERROR_ELEVATION_REQUIRED: u32 = 740;

    /// 运行安装包（被动模式），等它结束。`elevate`：以管理员身份运行（为所有用户安装的那一份）。
    /// 一般等不到结束：安装包停下这一份 Airhand 的时候本进程就退出了
    pub(super) fn run_installer(file: &Path, elevate: bool) -> Result<Done, UpdateProblem> {
        // ShellExecuteEx 可能用到外壳扩展（COM）
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        let path = HSTRING::from(file.as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: if elevate { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(path.as_ptr()),
            // 被动模式：有进度条，不问问题（安装方式按已有的那一份，见 hooks.nsh）
            lpParameters: w!("/P"),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
            // 用户在用户账户控制的确认里选了"否"
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Err(UpdateProblem::Declined);
            }
            return Err(UpdateProblem::Install {
                detail: format!("can't start the installer: {e}"),
            });
        }
        info!(elevate, "the installer is running");
        if info.hProcess.is_invalid() {
            return Ok(Done::InstallerExited);
        }
        let mut code = 0u32;
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
        match code {
            0 => Ok(Done::InstallerExited),
            ERROR_ELEVATION_REQUIRED => Err(UpdateProblem::Declined),
            c => {
                warn!(code = c, "the installer failed");
                Err(UpdateProblem::Install {
                    detail: format!("the installer exited with code {c}"),
                })
            }
        }
    }

    pub(super) fn open(url: &str) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let r = ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(url),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if r.0 as usize <= 32 {
                warn!("can't open {url} ({})", r.0 as usize);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use tracing::info;

    use super::{Done, UpdateProblem, after_exit};

    /// 复制过来的新 App、换下来的旧 App（藏起来的名字，在现在的 App 旁边）。没删掉的之后启动时删（见 [`super::sweep`]）
    pub(super) const STAGED: &str = ".Airhand-update-";
    pub(super) const OLD: &str = ".Airhand-old-";

    fn failed(what: &str, e: impl std::fmt::Display) -> UpdateProblem {
        UpdateProblem::Install {
            detail: format!("{what}: {e}"),
        }
    }

    fn run(cmd: &mut Command) -> Result<(), UpdateProblem> {
        let out = cmd.output().map_err(|e| failed(&format!("{cmd:?}"), e))?;
        if out.status.success() {
            return Ok(());
        }
        Err(failed(
            &format!("{cmd:?}"),
            format!(
                "{} {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ))
    }

    fn writable(p: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
            return false;
        };
        unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 }
    }

    /// 磁盘映像里的 App，而且确实是 Airhand（bundle ID 对得上）
    fn find_app(mnt: &Path) -> Result<PathBuf, UpdateProblem> {
        let app = std::fs::read_dir(mnt)
            .map_err(|e| failed("can't read the disk image", e))?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension() == Some(OsStr::new("app")))
            .ok_or_else(|| failed("the disk image", "no app inside"))?;
        let out = Command::new("/usr/bin/plutil")
            .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
            .arg(app.join("Contents/Info.plist"))
            .output()
            .map_err(|e| failed("plutil", e))?;
        let id = String::from_utf8_lossy(&out.stdout);
        if id.trim() != crate::config::BUNDLE_ID {
            return Err(failed(
                "the disk image",
                format!("unexpected app {}", id.trim()),
            ));
        }
        Ok(app)
    }

    /// 用 `dmg` 里的新版本换掉 `app`，退出之后打开新的
    pub(super) fn replace(app: &Path, dmg: &Path) -> Result<Done, UpdateProblem> {
        let parent = app.parent().ok_or(UpdateProblem::NoPermission)?;
        // 换名字要能写 App 所在的文件夹（换到别处的目录还要能写它自己）
        if !writable(parent) || !writable(app) {
            return Err(UpdateProblem::NoPermission);
        }
        let work = dmg
            .parent()
            .ok_or_else(|| failed("download", "no folder"))?;
        let mnt = work.join("mnt");
        std::fs::create_dir(&mnt).map_err(|e| failed("mount point", e))?;
        run(Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-noautoopen",
                "-readonly",
                "-quiet",
                "-mountpoint",
            ])
            .arg(&mnt)
            .arg(dmg))?;
        let tag = format!("{:016x}", rand::random::<u64>());
        let staged = parent.join(format!("{STAGED}{tag}.app"));
        let copied = find_app(&mnt)
            .and_then(|src| run(Command::new("/usr/bin/ditto").arg(src).arg(&staged)));
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&mnt)
            .status();
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(e);
        }
        // 换名字之前看：换好之后旧的就不在原来的位置了
        let stale = permissions_go_stale(app, &staged);
        let old = parent.join(format!("{OLD}{tag}.app"));
        if let Err(e) = std::fs::rename(app, &old) {
            let _ = std::fs::remove_dir_all(&staged);
            return Err(if e.kind() == std::io::ErrorKind::PermissionDenied {
                UpdateProblem::NoPermission
            } else {
                failed("can't move the old version aside", e)
            });
        }
        if let Err(e) = std::fs::rename(&staged, app) {
            let _ = std::fs::rename(&old, app);
            let _ = std::fs::remove_dir_all(&staged);
            return Err(failed("can't put the new version in place", e));
        }
        info!(stale, "replaced {}", app.display());
        // 权限记录在本进程退出之后清：还在运行时清的话，正在录屏的被控端会被系统拦下、可能弹出请求权限的对话框。
        // 这时新的 App 已经在原来的位置，系统按 bundle ID 找得到它（找不到就清不了，见 uninstall.rs）
        let reset = if stale {
            OsStr::new(crate::config::BUNDLE_ID)
        } else {
            OsStr::new("")
        };
        after_exit(
            r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; [ -z "$4" ] || /usr/bin/tccutil reset All "$4"; rm -rf "$2"; exec /usr/bin/open "$3""#,
            &[old.as_os_str(), app.as_os_str(), reset],
        )?;
        Ok(Done::Restart)
    }

    /// 换成 `new` 之后，之前给 `app` 的权限是不是就不管用了。系统记下权限时连同 App 的指定要求（designated requirement）
    /// 一起记下，之后按它认 App：ad-hoc 签名的是 `cdhash H"…"`，每个版本都不一样；用开发者证书签名的是
    /// bundle ID 加团队，换了版本也认，不用清。看不出来就当不管用了（发布的都是 ad-hoc 签名的）
    fn permissions_go_stale(app: &Path, new: &Path) -> bool {
        match (requirement(app), requirement(new)) {
            (Some(a), Some(b)) => a != b,
            _ => true,
        }
    }

    /// `codesign -d -r-` 输出的指定要求（`# designated => …`）
    fn requirement(app: &Path) -> Option<String> {
        let out = Command::new("/usr/bin/codesign")
            .args(["-d", "-r-"])
            .arg(app)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let text = text.trim();
        (out.status.success() && text.contains("designated")).then(|| text.to_owned())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// 一个最小的 App；`sign`：ad-hoc 签名。`marker` 让每个「版本」的内容不一样
        fn make_app(dir: &Path, name: &str, marker: &str, sign: bool) -> PathBuf {
            let app = dir.join(name);
            std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
            std::fs::write(
                app.join("Contents/Info.plist"),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>app.airhand.update-test</string>
<key>CFBundleExecutable</key><string>x</string><key>CFBundleShortVersionString</key><string>{marker}</string></dict></plist>"#
                ),
            )
            .unwrap();
            let exe = app.join("Contents/MacOS/x");
            if sign {
                std::fs::copy("/usr/bin/true", &exe).unwrap();
                run(Command::new("/usr/bin/codesign")
                    .args(["-s", "-", "-f"])
                    .arg(&app))
                .unwrap();
            } else {
                // 复制来的 /usr/bin/true 带着苹果的签名：没签名的用脚本
                std::fs::write(&exe, "#!/bin/sh\n").unwrap();
            }
            app
        }

        #[test]
        fn ad_hoc_permissions_go_stale_across_versions() {
            let dir =
                std::env::temp_dir().join(format!("airhand-update-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let a = make_app(&dir, "A.app", "1.0", true);
            let b = make_app(&dir, "B.app", "2.0", true);
            let unsigned = make_app(&dir, "C.app", "3.0", false);
            assert!(requirement(&a).is_some_and(|r| r.contains("cdhash")));
            assert!(permissions_go_stale(&a, &b));
            assert!(!permissions_go_stale(&a, &a));
            // 看不出来：当不管用了
            assert!(requirement(&unsigned).is_none());
            assert!(permissions_go_stale(&a, &unsigned));
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::process::Command;

    use tracing::info;

    use super::{Done, UpdateProblem, after_exit};

    /// pkexec：用户关掉了输入密码的对话框
    const PKEXEC_DISMISSED: i32 = 126;
    /// pkexec：没有授权（密码错了、没有输入密码的程序……）
    const PKEXEC_NOT_AUTHORIZED: i32 = 127;

    /// 以管理员身份装 deb，装好后退出、重新打开 `exe`
    pub(super) fn install(exe: &Path, deb: &Path) -> Result<Done, UpdateProblem> {
        // apt-get 会顺带装上新版本多出来的依赖；没有它就用 dpkg
        let mut cmd = Command::new("pkexec");
        if Path::new("/usr/bin/apt-get").exists() {
            cmd.args(["/usr/bin/apt-get", "install", "-y"]);
        } else {
            cmd.args(["/usr/bin/dpkg", "-i"]);
        }
        let status = cmd.arg(deb).status().map_err(|e| UpdateProblem::Install {
            detail: format!("can't run pkexec: {e}"),
        })?;
        match status.code() {
            Some(0) => {}
            Some(PKEXEC_DISMISSED) => return Err(UpdateProblem::Declined),
            Some(PKEXEC_NOT_AUTHORIZED) => {
                return Err(UpdateProblem::Install {
                    detail: "pkexec: not authorized (is a polkit authentication agent running?)"
                        .into(),
                });
            }
            _ => {
                return Err(UpdateProblem::Install {
                    detail: format!("installing the package failed ({status})"),
                });
            }
        }
        info!("the new package is installed");
        after_exit(
            r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2""#,
            &[exe.as_os_str()],
        )?;
        Ok(Done::Restart)
    }
}
