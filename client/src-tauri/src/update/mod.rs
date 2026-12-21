//! 自动更新（桌面版）：从 GitHub Releases 查新版本，下载安装包，校验之后安装。
//!
//! * **更新源**：构建时的环境变量 `AIRHAND_UPDATE_REPO`（`owner/repo`，见 [`REPO`]）。发布流程
//!   （`.github/workflows/release.yml`）把它设成仓库自己（`sqlpxc/airhand`），发布的客户端就从这个仓库的 Releases 更新。
//!   没有设置时（自己构建的）不检查更新：发布的安装包里编译进去的是发布者的中转服务器，自己部署了服务器的人
//!   装上它就连到别人的服务器上去了；
//! * **通道**（[`Channel`]）：正式版（默认）只看正式发布的版本（GitHub 上没有标成 Pre-release、版本号不带 `-rc.N`）；
//!   预发布版也看 Pre-release，哪个版本号大就用哪个。只往新版本升级：从预发布版换回正式版不会降级，
//!   等比现在新的正式版出来了再升级；
//! * **检查**：打开了"自动检查更新"（默认打开）时，启动 1 分钟后检查一次，之后每 6 小时一次；托盘菜单、控制台里
//!   也可以马上检查。用 GitHub 的 REST API（不登录，每个 IP 每小时 60 次，够用）；
//! * **安装**：发现新版本只提示（托盘菜单、托盘图标的提示文字、控制台的设置），用户点了才下载、安装：装新版本要停下
//!   被控端，正在进行的远程控制会断开（控制端随后自动重连），不能挑用户不知道的时候装。编入更新公钥时按签名清单
//!   校验，检查和下载都可选 HTTPS 加速源。否则只直连，用 GitHub 的 SHA-256 或 SHA256SUMS.txt。各平台怎么装见 [`install`]；
//!   不能自己装的（调试构建、不是用安装包装的）打开发布页面，手动下载；
//! * 通道、加速源、自动检查记在 config.toml 的 `update_channel`、`update_proxy`、`check_updates` 里（见 [`crate::config`]）。
//!   下载的文件放在临时目录里，之后启动时删掉。没有授权安装时，本次运行里重试会重新校验、复用安装包。

mod install;
mod manifest;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use semver::Version;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::status::StatusHub;

pub use install::{Target, open_url};

/// 更新源：GitHub 仓库 `owner/repo`，构建时用环境变量 `AIRHAND_UPDATE_REPO` 指定（见模块说明）。
/// 没有设置（或者是空的）时为 `None`：不检查更新
pub const REPO: Option<&str> = match option_env!("AIRHAND_UPDATE_REPO") {
    Some(r) if !r.is_empty() => Some(r),
    _ => None,
};

/// 空字符串表示直连；其余只接受 HTTPS 前缀，不接受凭据、查询参数、片段、转义和相对路径。
/// 保留尾部一个斜杠，再直接拼上完整的 GitHub URL。和 Android 的 UpdateProxy 一致。
pub fn normalize_proxy(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return Some(String::new());
    }
    let rest = value.strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    if value.len() > 512
        || authority.is_empty()
        || authority.ends_with(':')
        || !rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]/_~".contains(&b))
        || rest.split('/').any(|part| matches!(part, "." | ".."))
    {
        return None;
    }
    let url = tauri::Url::parse(value).ok()?;
    if !url.has_host() || url.port() == Some(0) || url.path().contains([':', '[', ']']) {
        return None;
    }
    let prefix = format!("{}/", value.trim_end_matches('/'));
    (prefix.len() <= 512).then_some(prefix)
}

// 写错了在编译时就报错（拼进 URL 里，只允许 GitHub 用户名、仓库名里的字符）
const _: () = assert!(
    match REPO {
        Some(r) => repo_is_valid(r),
        None => true,
    },
    "AIRHAND_UPDATE_REPO must be a GitHub repository like sqlpxc/airhand"
);

const fn repo_is_valid(s: &str) -> bool {
    let b = s.as_bytes();
    let (mut i, mut slashes, mut part) = (0, 0, 0);
    while i < b.len() {
        let c = b[i];
        if c == b'/' {
            if part == 0 {
                return false;
            }
            slashes += 1;
            part = 0;
        } else if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c == b'.' {
            part += 1;
        } else {
            return false;
        }
        i += 1;
    }
    slashes == 1 && part > 0
}

/// 本平台的安装包在发布里叫 `Airhand_<版本>_<这个>`（见 release.yml 的"发布的文件"）
pub const ASSET_SUFFIX: &str = if cfg!(windows) {
    "windows-x64-setup.exe"
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "macos-arm64.dmg"
} else if cfg!(target_os = "macos") {
    "macos-x64.dmg"
} else if cfg!(target_arch = "aarch64") {
    "linux-arm64.deb"
} else {
    "linux-x64.deb"
};

/// 启动后多久第一次自动检查（不和启动时的其它事情抢；安装包重新打开托盘时也已经退出了，下载目录删得掉）
const FIRST_CHECK: Duration = Duration::from_secs(60);
/// 之后多久自动检查一次
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);

/// 更新通道
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// 只升级到正式版（默认）
    #[default]
    Stable,
    /// 也升级到预发布版（`-rc.N`）
    Prerelease,
}

impl Channel {
    /// 配置文件里的写法（`update_channel`）
    pub fn code(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Prerelease => "prerelease",
        }
    }

    /// [`Channel::code`] 反过来，认不出来时为 `None`
    pub fn from_code(code: &str) -> Option<Channel> {
        match code.trim() {
            "stable" => Some(Channel::Stable),
            "prerelease" => Some(Channel::Prerelease),
            _ => None,
        }
    }
}

/// 找到的新版本
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// 版本号（`0.4.2`、`0.4.2-rc.1`）
    pub version: String,
    /// 是预发布版
    pub prerelease: bool,
    /// 发布页面（更新说明、手动下载）
    pub page: String,
    /// 本平台的安装包
    #[serde(skip)]
    pub asset: Asset,
}

/// 发布里的一个文件
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// 签名清单里的 SHA-256。未配置公钥、直连时用 GitHub 的 `digest` 或 [`Asset::sums`]
    pub sha256: Option<[u8; 32]>,
    /// 同一个发布里的 SHA256SUMS.txt
    pub sums: Option<String>,
}

/// 更新的状态（托盘菜单、控制台显示）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateState {
    /// 还没检查过
    #[default]
    Idle,
    Checking,
    /// 已经是最新的
    UpToDate,
    Available {
        release: Release,
    },
    Downloading {
        release: Release,
        received: u64,
        total: u64,
    },
    /// 安装包在运行（Windows），或者正在换新版本（macOS、Linux）
    Installing {
        release: Release,
    },
    /// 检查、下载或者安装失败了。`release`：已经找到的新版本（重试就是再装一次）
    Failed {
        problem: UpdateProblem,
        release: Option<Release>,
    },
}

impl UpdateState {
    /// 找到了的新版本
    pub fn release(&self) -> Option<&Release> {
        match self {
            UpdateState::Available { release }
            | UpdateState::Downloading { release, .. }
            | UpdateState::Installing { release } => Some(release),
            UpdateState::Failed { release, .. } => release.as_ref(),
            UpdateState::Idle | UpdateState::Checking | UpdateState::UpToDate => None,
        }
    }

    /// 正在检查、下载或者安装
    pub fn busy(&self) -> bool {
        matches!(
            self,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Installing { .. }
        )
    }
}

/// 为什么没能更新。和别的问题一样只传类型，界面按语言显示（见 `client/src/locales/`、`tray.rs`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateProblem {
    /// 连不上 GitHub、GitHub 回答了错误（`detail`：技术信息，英文）
    Network { detail: String },
    /// 没有发布者的签名清单、签名无效或内容不匹配
    Manifest,
    /// 下载下来的文件和发布时记下的校验值对不上（或者没有校验值）：不装
    Corrupted,
    /// 用户在系统的提示里没有允许（Windows 的用户账户控制、Linux 的管理员密码）
    Declined,
    /// 没有权限换掉现在的 Airhand（macOS：放在了普通用户写不了的地方）
    NoPermission,
    /// 安装失败（`detail`：技术信息，英文）
    Install { detail: String },
}

/// 托盘菜单、控制台里的更新状态（[`crate::status::AppStatus::update`]）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// 这个构建有更新源（[`REPO`]）。没有时托盘和控制台里都没有更新的选项
    pub enabled: bool,
    /// 现在的版本
    pub current: String,
    pub channel: Channel,
    /// None：没有更新公钥，不提供加速选项；空串：GitHub 直连；否则为规范化的 HTTPS 前缀。
    pub proxy: Option<String>,
    /// 自动检查更新
    pub auto_check: bool,
    /// 这一份 Airhand 能自己装新版本；不能的话"更新"打开发布页面
    pub can_install: bool,
    #[serde(flatten)]
    pub state: UpdateState,
}

// ───────────────────────────── 选版本 ─────────────────────────────

/// GitHub API 里的一个发布（只取用得到的字段）
#[derive(Debug, Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
    /// `sha256:<64 位十六进制>`（GitHub 2025 年起给每个文件记下的）
    #[serde(default)]
    pub digest: Option<String>,
}

/// tag（`v0.4.2`、`v0.4.2-rc.1`）里的版本号
pub fn parse_tag(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().strip_prefix('v')?).ok()
}

/// `sha256:…` → 32 字节
fn parse_digest(d: &str) -> Option<[u8; 32]> {
    let hex = d.trim().strip_prefix("sha256:")?;
    airhand_link::secure::unhex32(&hex.to_ascii_lowercase())
}

/// 从 `releases` 里挑出这个通道上比 `current` 新、有本平台安装包（`Airhand_<版本>_<suffix>`）的最新版本。
/// 文件的地址必须在 `repo` 的发布下载地址下面
pub fn pick(
    releases: Vec<GhRelease>,
    channel: Channel,
    current: &Version,
    repo: &str,
    suffix: &str,
) -> Option<Release> {
    let download = format!("https://github.com/{repo}/releases/download/");
    let page = format!("https://github.com/{repo}/releases/");
    releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let v = parse_tag(&r.tag_name)?;
            let pre = r.prerelease || !v.pre.is_empty();
            if (channel == Channel::Stable && pre) || v <= *current {
                return None;
            }
            let name = format!("Airhand_{v}_{suffix}");
            let a = r.assets.iter().find(|a| a.name == name)?;
            if !a.browser_download_url.starts_with(&download) {
                return None;
            }
            let sums = r
                .assets
                .iter()
                .find(|a| {
                    a.name == "SHA256SUMS.txt" && a.browser_download_url.starts_with(&download)
                })
                .map(|a| a.browser_download_url.clone());
            let release = Release {
                version: v.to_string(),
                prerelease: pre,
                page: if r.html_url.starts_with(&page) {
                    r.html_url.clone()
                } else {
                    format!("https://github.com/{repo}/releases/tag/{}", r.tag_name)
                },
                asset: Asset {
                    name,
                    url: a.browser_download_url.clone(),
                    size: a.size,
                    sha256: a.digest.as_deref().and_then(parse_digest),
                    sums,
                },
            };
            Some((v, release))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r)
}

/// SHA256SUMS.txt（`sha256sum` 的输出：`<64 位十六进制>  <文件名>`）里 `name` 的校验值
pub fn sum_of(sums: &str, name: &str) -> Option<[u8; 32]> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name)
            .then(|| airhand_link::secure::unhex32(&hash.to_ascii_lowercase()))
            .flatten()
    })
}

// ───────────────────────────── 检查、安装 ─────────────────────────────

enum Cmd {
    /// 检查（`manual`：用户点的，失败了要说）
    Check { manual: bool },
    /// 下载、安装找到的新版本（还没找过就先检查）
    Install,
    /// 打开、关掉了自动检查
    Auto,
}

/// 后台的更新线程（[`start`]）。网络请求是阻塞的（ureq），都在这个线程上做
pub struct Updater {
    tx: mpsc::Sender<Cmd>,
    hub: StatusHub,
}

impl Updater {
    /// 马上检查一次（托盘菜单、控制台里点的）
    pub fn check(&self) {
        let _ = self.tx.send(Cmd::Check { manual: true });
    }

    /// 更新到找到的新版本。这一份不能自己装（或者刚才没有权限换掉它）时打开发布页面，手动下载
    pub fn install(&self) {
        let st = self.hub.borrow().update.clone();
        let no_permission = matches!(
            st.state,
            UpdateState::Failed {
                problem: UpdateProblem::NoPermission,
                ..
            }
        );
        if !st.can_install || no_permission {
            open_url(&page_of(st.state.release()));
            return;
        }
        let _ = self.tx.send(Cmd::Install);
    }

    /// 换通道或加速源，先清掉原来的候选版本（包括失败重试），不让它沿用旧的下载地址。
    pub fn set_source(&self, channel: Option<Channel>, proxy: Option<String>) {
        let mut recheck = false;
        let changed = self.hub.send_if_modified(|s| {
            let u = &mut s.update;
            if matches!(
                u.state,
                UpdateState::Downloading { .. } | UpdateState::Installing { .. }
            ) {
                return false;
            }
            let channel = channel.unwrap_or(u.channel);
            let proxy = proxy.or_else(|| u.proxy.clone());
            if u.channel == channel && u.proxy == proxy {
                return false;
            }
            u.channel = channel;
            u.proxy = proxy;
            recheck = u.auto_check || u.state != UpdateState::Idle;
            if recheck {
                u.state = UpdateState::Checking;
            }
            true
        });
        if changed && recheck {
            self.check();
        }
    }

    /// 打开、关掉自动检查。记进配置文件由调用方做
    pub fn set_auto_check(&self, on: bool) {
        let changed = self.hub.send_if_modified(|s| {
            let changed = s.update.auto_check != on;
            s.update.auto_check = on;
            changed
        });
        if changed {
            info!(on, "automatic update check changed");
            let _ = self.tx.send(Cmd::Auto);
        }
    }

    /// 打开发布页面：找到了新版本的话是它的页面
    pub fn open_page(&self) {
        let st = self.hub.borrow().update.clone();
        open_url(&page_of(st.state.release()));
    }
}

/// 发布页面：`release` 的，或者全部发布的列表
fn page_of(release: Option<&Release>) -> String {
    match (release, REPO) {
        (Some(r), _) => r.page.clone(),
        (None, Some(repo)) => format!("https://github.com/{repo}/releases"),
        (None, None) => String::new(),
    }
}

/// 更新的初始状态（写进 [`crate::status::AppStatus::update`]）：设置从 config.toml 读
pub fn initial(target: &Target) -> UpdateStatus {
    let s = crate::config::settings();
    UpdateStatus {
        enabled: REPO.is_some(),
        current: crate::config::VERSION.to_string(),
        channel: s.update_channel,
        proxy: manifest::PUBLIC_KEY.map(|_| s.update_proxy.clone()),
        auto_check: s.check_updates,
        can_install: target.can_install(),
        state: UpdateState::Idle,
    }
}

/// 启动更新线程。没有更新源（[`REPO`]）时返回 `None`。`restart`：macOS / Linux 换好了新版本之后退出
/// （重新打开由 [`install`] 安排好了）
pub fn start(
    hub: StatusHub,
    target: Target,
    restart: impl Fn() + Send + 'static,
) -> Option<Updater> {
    let repo = REPO?;
    let (tx, rx) = mpsc::channel();
    let worker = Worker {
        hub: hub.clone(),
        repo,
        target,
        restart: Box::new(restart),
        agent: install::agent(),
        declined: None,
    };
    let spawned = std::thread::Builder::new()
        .name("airhand-update".into())
        .spawn(move || worker.run(rx));
    if let Err(e) = spawned {
        warn!("can't start the updater: {e}");
        return None;
    }
    Some(Updater { tx, hub })
}

struct Worker {
    hub: StatusHub,
    repo: &'static str,
    target: Target,
    restart: Box<dyn Fn() + Send>,
    agent: ureq::Agent,
    /// 上次用户没有授权安装的文件。只留在更新线程里，不放进界面的 UpdateState。
    declined: Option<install::Download>,
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let mut next = Instant::now() + FIRST_CHECK;
        let mut swept = false;
        loop {
            let auto = self.hub.borrow().update.auto_check;
            let wait = if auto {
                next.saturating_duration_since(Instant::now())
            } else {
                CHECK_EVERY
            };
            let cmd = match rx.recv_timeout(wait) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            // 上次下载的文件：安装包重新打开托盘的时候它还在运行，删不掉，等一会儿再删
            if !swept && (cmd.is_some() || Instant::now() >= next) {
                swept = true;
                install::sweep(&self.target);
            }
            match cmd {
                Some(Cmd::Check { manual }) => self.check(manual),
                Some(Cmd::Install) => self.install(),
                // 刚打开自动检查：过一会儿就查（不用等 6 小时）
                Some(Cmd::Auto) => next = next.min(Instant::now() + Duration::from_secs(5)),
                None if auto => {
                    next = Instant::now() + CHECK_EVERY;
                    if !self.hub.borrow().update.state.busy() {
                        self.check(false);
                    }
                }
                None => {}
            }
        }
    }

    fn set(&self, state: UpdateState) {
        self.hub.send_if_modified(|s| {
            let changed = s.update.state != state;
            s.update.state = state;
            changed
        });
    }

    /// 自动检查遇到网络错误时保留之前的结果；没有签名、验签失败时不保留更新按钮。
    fn check(&self, manual: bool) {
        let status = self.hub.borrow().update.clone();
        let before = status.state;
        if matches!(
            before,
            UpdateState::Downloading { .. } | UpdateState::Installing { .. }
        ) {
            return;
        }
        let channel = status.channel;
        self.set(UpdateState::Checking);
        let current = Version::parse(crate::config::VERSION).expect("CARGO_PKG_VERSION is semver");
        let next = match install::check(
            &self.agent,
            self.repo,
            channel,
            &current,
            status.proxy.as_deref().unwrap_or_default(),
            manifest::PUBLIC_KEY,
        ) {
            Ok(found) => {
                match &found {
                    Some(r) => info!(version = r.version, "a new version is available"),
                    None => info!(channel = channel.code(), "Airhand is up to date"),
                }
                match found {
                    Some(release) => UpdateState::Available { release },
                    None => UpdateState::UpToDate,
                }
            }
            Err(problem) => {
                warn!(?problem, "checking for updates failed");
                let kept = !manual
                    && matches!(problem, UpdateProblem::Network { .. })
                    && matches!(
                        before,
                        UpdateState::Available { .. } | UpdateState::UpToDate
                    );
                if kept {
                    before
                } else {
                    UpdateState::Failed {
                        problem,
                        release: None,
                    }
                }
            }
        };
        // 检查途中切换来源时，连错误也不能覆盖新来源的状态。新检查已经排队。
        self.hub.send_if_modified(|s| {
            if s.update.channel != channel || s.update.proxy != status.proxy {
                return false;
            }
            s.update.state = next;
            true
        });
    }

    fn prepare_installer(&mut self, release: &Release) -> Result<install::Download, UpdateProblem> {
        if let Some(file) = self.declined.take().and_then(|d| d.reuse(&release.asset)) {
            return Ok(file);
        }
        info!(version = release.version, "downloading the update");
        let mut shown = (0u64, Instant::now());
        let progress = |received: u64, total: u64| {
            // 托盘菜单每次都要重建：百分之一以上、隔 300 毫秒以上才更新
            let step = (total / 100).max(256 * 1024);
            if received < total
                && (received < shown.0 + step || shown.1.elapsed() < Duration::from_millis(300))
            {
                return;
            }
            shown = (received, Instant::now());
            self.set(UpdateState::Downloading {
                release: release.clone(),
                received,
                total,
            });
        };
        install::download(&self.agent, &release.asset, progress)
    }

    fn failed(&self, release: Release, problem: UpdateProblem) {
        warn!(?problem, "updating failed");
        self.set(UpdateState::Failed {
            problem,
            release: Some(release),
        });
    }

    fn install(&mut self) {
        let mut release = self.hub.borrow().update.state.release().cloned();
        if self.hub.borrow().update.state.busy() {
            return;
        }
        if release.is_none() {
            self.check(true);
            match &self.hub.borrow().update.state {
                UpdateState::Available { release: r } => release = Some(r.clone()),
                _ => return,
            }
        }
        let Some(release) = release else { return };
        // 在拿到候选版本和锁定下载之间，用户可能切换了加速源。复用缓存也要先锁定。
        if !self.hub.send_if_modified(|s| {
            if s.update.state.busy() || s.update.state.release() != Some(&release) {
                return false;
            }
            s.update.state = UpdateState::Downloading {
                release: release.clone(),
                received: 0,
                total: release.asset.size,
            };
            true
        }) {
            return;
        }
        let file = match self.prepare_installer(&release) {
            Ok(f) => f,
            Err(p) => return self.failed(release, p),
        };
        info!(version = release.version, "installing the update");
        self.set(UpdateState::Installing {
            release: release.clone(),
        });
        match install::install(&self.target, &file.path) {
            Ok(install::Done::Restart) => {
                info!("the new version is in place, restarting");
                (self.restart)();
            }
            // Windows：安装包停下这一份 Airhand、装好之后重新打开托盘，一般等不到这里；
            // 等到了（例如装的是别的地方的那一份）就当装好了，再查一次
            Ok(install::Done::InstallerExited) => {
                info!("the installer finished");
                self.check(false);
            }
            Err(p) => {
                if p == UpdateProblem::Declined {
                    self.declined = Some(file);
                }
                self.failed(release, p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "sqlpxc/airhand";
    const SUFFIX: &str = "windows-x64-setup.exe";

    fn release(tag: &str, prerelease: bool, with_asset: bool) -> GhRelease {
        let v = tag.trim_start_matches('v');
        let mut assets = vec![GhAsset {
            name: "SHA256SUMS.txt".into(),
            browser_download_url: format!(
                "https://github.com/{REPO}/releases/download/{tag}/SHA256SUMS.txt"
            ),
            size: 100,
            digest: None,
        }];
        if with_asset {
            assets.push(GhAsset {
                name: format!("Airhand_{v}_{SUFFIX}"),
                browser_download_url: format!(
                    "https://github.com/{REPO}/releases/download/{tag}/Airhand_{v}_{SUFFIX}"
                ),
                size: 4_000_000,
                digest: Some(format!("sha256:{}", "AB".repeat(32))),
            });
        }
        GhRelease {
            tag_name: tag.into(),
            draft: false,
            prerelease,
            html_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
            assets,
        }
    }

    fn list() -> Vec<GhRelease> {
        vec![
            release("v0.4.1-rc.4", true, true),
            release("v0.4.1-rc.10", true, true),
            release("v0.4.0", false, true),
            release("v0.4.0-rc.5", true, true),
            release("v0.3.1", false, true),
        ]
    }

    fn picked(list: Vec<GhRelease>, channel: Channel, current: &str) -> Option<String> {
        pick(
            list,
            channel,
            &Version::parse(current).unwrap(),
            REPO,
            SUFFIX,
        )
        .map(|r| r.version)
    }

    #[test]
    fn stable_channel_only_takes_releases() {
        assert_eq!(
            picked(list(), Channel::Stable, "0.3.1"),
            Some("0.4.0".into())
        );
        assert_eq!(picked(list(), Channel::Stable, "0.4.0"), None);
        // 装着预发布版、换回了正式版：不降级，等新的正式版
        assert_eq!(picked(list(), Channel::Stable, "0.4.1-rc.4"), None);
    }

    #[test]
    fn prerelease_channel_takes_the_newest() {
        // rc.10 比 rc.4 新（按数字比，不按字符串）
        assert_eq!(
            picked(list(), Channel::Prerelease, "0.4.0"),
            Some("0.4.1-rc.10".into())
        );
        assert_eq!(picked(list(), Channel::Prerelease, "0.4.1-rc.10"), None);
        // 正式版比同一版本的 rc 新
        let mut l = list();
        l.push(release("v0.4.1", false, true));
        assert_eq!(
            picked(l, Channel::Prerelease, "0.4.1-rc.10"),
            Some("0.4.1".into())
        );
    }

    #[test]
    fn skips_drafts_odd_tags_and_releases_without_the_installer() {
        let mut draft = release("v0.5.0", false, true);
        draft.draft = true;
        // 版本号带 -rc 却没标成 Pre-release 的也算预发布
        let unmarked = release("v0.4.2-rc.1", false, true);
        let l = vec![
            draft,
            unmarked,
            release("nightly", false, true),
            release("v0.4.3", false, false),
            release("v0.4.1", false, true),
        ];
        assert_eq!(picked(l, Channel::Stable, "0.4.0"), Some("0.4.1".into()));
    }

    #[test]
    fn asset_must_come_from_the_repo() {
        let mut r = release("v0.4.1", false, true);
        r.assets[1].browser_download_url = "https://example.com/Airhand.exe".into();
        assert_eq!(picked(vec![r], Channel::Stable, "0.4.0"), None);
    }

    #[test]
    fn picked_release_details() {
        let r = pick(
            vec![release("v0.4.1", false, true)],
            Channel::Stable,
            &Version::parse("0.4.0").unwrap(),
            REPO,
            SUFFIX,
        )
        .unwrap();
        assert!(!r.prerelease);
        assert_eq!(
            r.page,
            format!("https://github.com/{REPO}/releases/tag/v0.4.1")
        );
        assert_eq!(r.asset.name, "Airhand_0.4.1_windows-x64-setup.exe");
        assert_eq!(r.asset.size, 4_000_000);
        assert_eq!(r.asset.sha256, Some([0xab; 32]));
        assert!(r.asset.sums.unwrap().ends_with("/v0.4.1/SHA256SUMS.txt"));
    }

    #[test]
    fn github_json() {
        // GitHub API 的回答（截取）
        let json = r#"[{"tag_name":"v0.4.1-rc.4","draft":false,"prerelease":true,
            "html_url":"https://github.com/sqlpxc/airhand/releases/tag/v0.4.1-rc.4","published_at":"2026-11-28T10:09:12Z",
            "assets":[{"name":"Airhand_0.4.1-rc.4_windows-x64-setup.exe","size":4331010,
            "digest":"sha256:eb9901c6be1e4a137095007aeeeb9d3d52a24fd02f3a6c13054db6291d13e714",
            "browser_download_url":"https://github.com/sqlpxc/airhand/releases/download/v0.4.1-rc.4/Airhand_0.4.1-rc.4_windows-x64-setup.exe"}]}]"#;
        let list: Vec<GhRelease> = serde_json::from_str(json).unwrap();
        let r = pick(
            list,
            Channel::Prerelease,
            &Version::parse("0.4.0").unwrap(),
            REPO,
            SUFFIX,
        )
        .unwrap();
        assert_eq!(r.version, "0.4.1-rc.4");
        assert!(r.prerelease);
        assert_eq!(r.asset.sha256.unwrap()[..2], [0xeb, 0x99]);
    }

    #[test]
    fn sums_file() {
        let sums = format!(
            "{}  Airhand_0.4.1_android.apk\n{}  Airhand_0.4.1_windows-x64-setup.exe\n",
            "11".repeat(32),
            "CD".repeat(32)
        );
        assert_eq!(
            sum_of(&sums, "Airhand_0.4.1_windows-x64-setup.exe"),
            Some([0xcd; 32])
        );
        assert_eq!(sum_of(&sums, "Airhand_0.4.1_linux-x64.deb"), None);
        // sha256sum -b 的写法
        assert_eq!(
            sum_of(&format!("{} *a.deb", "22".repeat(32)), "a.deb"),
            Some([0x22; 32])
        );
    }

    #[test]
    fn repo_names() {
        assert!(repo_is_valid("sqlpxc/airhand"));
        assert!(repo_is_valid("a-b_c/d.e"));
        for bad in [
            "", "airhand", "/airhand", "sqlpxc/", "a/b/c", "a/b?c", "a b/c",
        ] {
            assert!(!repo_is_valid(bad), "{bad}");
        }
    }

    #[test]
    fn channel_codes() {
        for c in [Channel::Stable, Channel::Prerelease] {
            assert_eq!(Channel::from_code(c.code()), Some(c));
        }
        assert_eq!(Channel::from_code("beta"), None);
        assert_eq!(Channel::default(), Channel::Stable);
    }

    #[test]
    fn proxy_prefixes() {
        assert_eq!(normalize_proxy("").as_deref(), Some(""));
        assert_eq!(
            normalize_proxy(" https://gh-proxy.org/// ").as_deref(),
            Some("https://gh-proxy.org/")
        );
        assert_eq!(
            normalize_proxy("https://mirror.example:8443/gh").as_deref(),
            Some("https://mirror.example:8443/gh/")
        );
        for bad in [
            "http://mirror.org",
            "file:///tmp",
            "https:///github.com",
            "https://a@b.org",
            "https://a:b@b.org",
            "https://b.org?q",
            "https://a.org/#",
            "https://a.org/%2e",
            "https://b.org/../a",
            "https://b.org:0",
            "https://b.org:65536",
            "https://a.org\\b",
            "https://a.org/\nb",
            &format!("https://a.org/{}", "x".repeat(512)),
        ] {
            assert_eq!(normalize_proxy(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn proxy_switch_clears_the_old_retry_and_respects_manual_checks() {
        let (tx, rx) = mpsc::channel();
        let hub = crate::status::new_hub();
        hub.send_modify(|s| {
            s.update = UpdateStatus {
                proxy: Some(String::new()),
                ..Default::default()
            }
        });
        let updater = Updater {
            tx,
            hub: hub.clone(),
        };
        let proxy = "https://example.org/".to_string();
        updater.set_source(None, Some(proxy.clone()));
        assert_eq!(hub.borrow().update.proxy.as_ref(), Some(&proxy));
        assert!(rx.try_recv().is_err()); // 从未查过，且关闭了自动检查
        let release = pick(
            vec![release("v1.2.3", false, true)],
            Channel::Stable,
            &Version::parse("1.0.0").unwrap(),
            REPO,
            SUFFIX,
        )
        .unwrap();
        hub.send_modify(|s| {
            s.update.state = UpdateState::Failed {
                problem: UpdateProblem::Network {
                    detail: "interrupted".into(),
                },
                release: Some(release.clone()),
            }
        });
        updater.set_source(None, Some(String::new()));
        assert_eq!(hub.borrow().update.state, UpdateState::Checking);
        assert!(matches!(rx.try_recv(), Ok(Cmd::Check { .. })));
        hub.send_modify(|s| {
            s.update.state = UpdateState::Downloading {
                release,
                received: 0,
                total: 3,
            }
        });
        updater.set_source(None, Some(proxy));
        assert_eq!(hub.borrow().update.proxy.as_deref(), Some(""));
        assert!(rx.try_recv().is_err());
    }

    // Node 发布脚本签出的样例，和 Android 共用。生产构建只认编译进去的公钥。
    const FIXTURE: &str = include_str!("../../../../.github/scripts/test-update.json");

    #[test]
    fn signed_update_through_proxy() {
        use ureq::http::{Request, Response};
        use ureq::middleware::MiddlewareNext;

        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let key = fixture["key"].as_str().unwrap();
        let proxy = "https://mirror.example/gh/";
        let current = Version::parse("1.2.2").unwrap();
        let name = format!("Airhand_1.2.3_{ASSET_SUFFIX}");
        let base = format!("https://github.com/{REPO}/releases");
        let api = format!("{proxy}https://api.github.com/repos/{REPO}/releases");
        let manifest = format!("{proxy}{base}/download/v1.2.3/Airhand-update.json");
        let download = format!("{proxy}{base}/download/v1.2.3/{name}");
        let hint = serde_json::json!({
            "tag_name":"v1.2.3", "html_url": format!("{base}/tag/other"),
            "assets": [{
                "name": name, "browser_download_url": format!("{base}/download/v1.2.3/wrong"),
                "size": 999, "digest": format!("sha256:{}", "aa".repeat(32)),
            }]
        });
        let (tx, rx) = mpsc::channel();
        let agent = ureq::Agent::config_builder()
            .middleware(move |req: Request<ureq::SendBody>, _: MiddlewareNext| {
                tx.send(req.uri().to_string()).unwrap();
                let body = match req.uri().path() {
                    p if p.ends_with("/latest") => hint.to_string(),
                    p if p.ends_with("/releases") => format!("[{hint}]"),
                    p if p.ends_with("/Airhand-update.json") => FIXTURE.to_owned(),
                    p if p.ends_with(ASSET_SUFFIX) => "abc".to_owned(),
                    p => panic!("unexpected request: {p}"),
                };
                Ok(Response::new(ureq::Body::builder().data(body)))
            })
            .build()
            .new_agent();
        for (channel, query) in [
            (Channel::Stable, "/latest"),
            (Channel::Prerelease, "?per_page=30"),
        ] {
            let r = install::check(&agent, REPO, channel, &current, proxy, Some(key))
                .unwrap()
                .unwrap();
            assert_eq!(r.page, format!("{base}/tag/v1.2.3"));
            assert_eq!(r.asset.name, name);
            assert_eq!(r.asset.size, 3);
            assert_eq!(r.asset.url, download);
            assert_eq!(r.asset.sums, None);
            let file = install::download(&agent, &r.asset, |_, _| {}).unwrap();
            std::fs::remove_dir_all(file.path.parent().unwrap()).unwrap();
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [format!("{api}{query}"), manifest.clone(), download.clone()]
            );
        }
        // 没有公钥不能请求加速源；错误公钥无论直连还是加速都不回退到 API 里的摘要。
        assert_eq!(
            install::check(&agent, REPO, Channel::Stable, &current, proxy, None),
            Err(UpdateProblem::Manifest)
        );
        assert!(rx.try_recv().is_err());
        for prefix in [proxy, ""] {
            assert_eq!(
                install::check(
                    &agent,
                    REPO,
                    Channel::Stable,
                    &current,
                    prefix,
                    Some("invalid")
                ),
                Err(UpdateProblem::Manifest)
            );
        }
    }

    #[test]
    fn signed_manifest_rejects_tampering_and_substitution() {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let key = fixture["key"].as_str().unwrap();
        let mut candidate = pick(
            vec![release("v1.2.3", false, true)],
            Channel::Stable,
            &Version::parse("1.0.0").unwrap(),
            REPO,
            SUFFIX,
        )
        .unwrap();
        let verify = |text: &str, repo: &str, r: &Release, suffix: &str| {
            manifest::verify(text, key, repo, r, suffix, "")
        };
        assert!(verify(FIXTURE, REPO, &candidate, SUFFIX).is_some());
        assert!(verify("{}", REPO, &candidate, SUFFIX).is_none());
        assert!(
            verify(
                &FIXTURE.replace("ba7816bf", "ff7816bf"),
                REPO,
                &candidate,
                SUFFIX
            )
            .is_none()
        );
        assert!(verify(FIXTURE, "other/airhand", &candidate, SUFFIX).is_none());
        assert!(verify(FIXTURE, REPO, &candidate, "unknown").is_none());
        candidate.prerelease = true;
        assert!(verify(FIXTURE, REPO, &candidate, SUFFIX).is_none());
        candidate.prerelease = false;
        candidate.version = "1.2.4".into();
        assert!(verify(FIXTURE, REPO, &candidate, SUFFIX).is_none());
    }

    #[test]
    fn retry_after_declining_install() {
        use sha2::{Digest, Sha256};
        use ureq::http::{Request, Response};
        use ureq::middleware::MiddlewareNext;

        // 用本地数据模拟发布，记录所有请求（包括 SHA256SUMS.txt）。
        let mut release = Release {
            version: "0.4.1".into(),
            prerelease: false,
            page: String::new(),
            asset: Asset {
                name: "setup".into(),
                url: "https://example.invalid/setup".into(),
                size: 3,
                sha256: None,
                sums: Some("https://example.invalid/SHA256SUMS.txt".into()),
            },
        };
        let (tx, requests) = mpsc::channel();
        let agent = ureq::Agent::config_builder()
            .middleware(move |req: Request<ureq::SendBody>, _: MiddlewareNext| {
                tx.send(()).unwrap();
                let data = match req.uri().path() {
                    "/SHA256SUMS.txt" => format!("{:x}  setup", Sha256::digest(b"abc")),
                    "/setup" | "/new" => "abc".to_owned(),
                    path => panic!("unexpected request: {path}"),
                };
                Ok(Response::new(ureq::Body::builder().data(data)))
            })
            .build()
            .new_agent();
        let mut worker = Worker {
            hub: crate::status::new_hub(),
            repo: REPO,
            target: Target::Decline,
            restart: Box::new(|| unreachable!()),
            agent,
            declined: None,
        };
        let attempt = |w: &mut Worker, expected_requests| {
            w.install();
            assert_eq!(requests.try_iter().count(), expected_requests);
            assert!(matches!(
                w.hub.borrow().update.state,
                UpdateState::Failed {
                    problem: UpdateProblem::Declined,
                    release: Some(_),
                }
            ));
            w.declined.as_ref().unwrap().path.clone()
        };
        worker.set(UpdateState::Available {
            release: release.clone(),
        });
        let first = attempt(&mut worker, 2);
        assert_eq!(attempt(&mut worker, 0), first);

        // 换成同样大小的文件也要发现；文件不在了也重新下载。
        std::fs::write(&first, b"xyz").unwrap();
        let second = attempt(&mut worker, 2);
        assert!(!first.parent().unwrap().exists());
        std::fs::remove_file(&second).unwrap();
        let third = attempt(&mut worker, 2);
        assert!(!second.parent().unwrap().exists());

        // 重新检查找到了另一个安装包，不能用上一次的。
        release.asset.url = "https://example.invalid/new".into();
        release.asset.sha256 = Some(Sha256::digest(b"abc").into());
        worker.set(UpdateState::Available { release });
        let new = attempt(&mut worker, 1);
        assert!(!third.parent().unwrap().exists());
        assert_eq!(attempt(&mut worker, 0), new);

        // 其它安装错误不保留重试用的文件。
        worker.target = Target::Manual;
        worker.install();
        assert!(worker.declined.is_none());
        std::fs::remove_dir_all(new.parent().unwrap()).unwrap();
    }

    /// 真的问 GitHub、下载一个安装包并校验（要联网）：`cargo test --lib update::tests::live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live() {
        let agent = install::agent();
        let old = Version::parse("0.3.0").unwrap();
        for channel in [Channel::Stable, Channel::Prerelease] {
            let list = install::releases(&agent, REPO, channel, "").unwrap();
            assert!(!list.is_empty(), "{channel:?}");
            let r = pick(list, channel, &old, REPO, ASSET_SUFFIX).unwrap();
            println!(
                "{channel:?}: {} {} {:?}",
                r.version,
                r.asset.url,
                r.asset.sha256.is_some()
            );
            assert_eq!(
                r.prerelease,
                !Version::parse(&r.version).unwrap().pre.is_empty()
            );
        }
        let list = install::releases(&agent, REPO, Channel::Prerelease, "").unwrap();
        let r = pick(list, Channel::Prerelease, &old, REPO, ASSET_SUFFIX).unwrap();
        let mut last = 0;
        let file = install::download(&agent, &r.asset, |got, total| {
            assert!(got >= last && got <= total);
            last = got;
        })
        .unwrap();
        assert_eq!(std::fs::metadata(&file.path).unwrap().len(), r.asset.size);
        // 没有 digest 时按 SHA256SUMS.txt 校验
        let mut by_sums = r.asset.clone();
        by_sums.sha256 = None;
        let again = install::download(&agent, &by_sums, |_, _| {}).unwrap();
        // 校验值对不上：不要
        let mut wrong = r.asset.clone();
        wrong.sha256 = Some([0; 32]);
        assert_eq!(
            install::download(&agent, &wrong, |_, _| {}),
            Err(UpdateProblem::Corrupted)
        );
        for f in [file, again] {
            std::fs::remove_dir_all(f.path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn status_json() {
        let st = UpdateStatus {
            enabled: true,
            current: "0.4.0".into(),
            channel: Channel::Prerelease,
            proxy: Some("https://example.org/".into()),
            auto_check: true,
            can_install: true,
            state: UpdateState::Failed {
                problem: UpdateProblem::Network {
                    detail: "timeout".into(),
                },
                release: None,
            },
        };
        let v = serde_json::to_value(&st).unwrap();
        assert_eq!(v["state"], "failed");
        assert_eq!(v["channel"], "prerelease");
        assert_eq!(v["proxy"], "https://example.org/");
        assert_eq!(v["autoCheck"], true);
        assert_eq!(v["problem"]["kind"], "network");
        assert_eq!(v["problem"]["detail"], "timeout");
    }
}
