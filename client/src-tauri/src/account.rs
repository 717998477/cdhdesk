//! 账号（桌面客户端）：登录同一个账号的电脑互相看得见，列表里点一下就直接连，不用抄控制码。
//!
//! 账号接口在网页控制台那边（`web/src/account.rs`）：注册、登录、同账号设备列表、心跳。这台电脑登录之后
//! 每隔一分钟报一次自己的控制码（见 [`start_heartbeat`]），别人（或者你在另一台电脑上）就能在列表里看到它。
//! 心跳放在后台线程里：关掉主窗口、只剩托盘（或者窗口最小化到托盘）时照样要报，不然别的设备看到的是"离线"。
//!
//! 登录不是必须的：不登录照样能输控制码连。令牌和用户名存在当前用户的应用数据目录（`account.json`）。

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// 默认的账号服务器：网页控制台的地址（cdhwan.pw）
const DEFAULT_URL: &str = "https://cdhwan.pw:6688";
/// 以前写死的内网默认地址：读到它时自动迁到新域名
const OLD_DEFAULT_URL: &str = "https://192.168.88.2:6688";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Saved {
    pub url: String,
    pub token: Option<String>,
    pub username: Option<String>,
    /// 这台电脑自己的设备 id（每次装上都不一样，换机器就是新的一台）
    pub device: String,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            url: DEFAULT_URL.to_string(),
            token: None,
            username: None,
            device: String::new(),
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub url: String,
    pub signed_in: bool,
    pub username: Option<String>,
}

/// 同账号的一台设备
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub code: String,
    /// 现在开着共享（能直接连）吗
    #[serde(default)]
    pub hosting: bool,
    /// 这台现在的配对码：同账号的设备点一下直连，不用再问用户要配对码
    #[serde(default)]
    pub pairing: Option<String>,
    #[serde(alias = "seen_ago")]
    pub seen_ago: i64,
    pub online: bool,
}

static PATH: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));
static STATE: LazyLock<Mutex<Saved>> = LazyLock::new(|| Mutex::new(Saved::default()));

fn now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn random_id() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 16];
    rand::rng().fill(&mut bytes);
    let mut s = String::with_capacity(32);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 应用数据目录里的 `account.json`
pub fn attach(dir: PathBuf) {
    let path = dir.join("account.json");
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            tracing::warn!("can't create {}: {e}", parent.display());
        }
    }
    if let Ok(text) = std::fs::read_to_string(&path) {
        match serde_json::from_str::<Saved>(&text) {
            Ok(mut s) => {
                if s.url.trim().is_empty() || s.url.trim().trim_end_matches('/') == OLD_DEFAULT_URL {
                    s.url = DEFAULT_URL.to_string();
                }
                if s.device.is_empty() {
                    s.device = random_id();
                }
                *STATE.lock().unwrap() = s;
            }
            Err(e) => tracing::warn!("can't read {}: {e}", path.display()),
        }
    } else {
        let mut s = STATE.lock().unwrap();
        s.device = random_id();
    }
    *PATH.lock().unwrap() = Some(path);
    save();
}

fn save() {
    let path = PATH.lock().unwrap().clone();
    let Some(path) = path else { return };
    let state = STATE.lock().unwrap().clone();
    if let Ok(text) = serde_json::to_string_pretty(&state) {
        if let Err(e) = std::fs::write(&path, text) {
            tracing::warn!("can't save {}: {e}", path.display());
        }
    }
}

pub fn view() -> View {
    let s = STATE.lock().unwrap();
    View {
        url: s.url.clone(),
        signed_in: s.token.is_some(),
        username: s.username.clone(),
    }
}

fn base() -> String {
    let url = STATE.lock().unwrap().url.clone();
    url.trim().trim_end_matches('/').to_string()
}

fn token() -> Option<String> {
    STATE.lock().unwrap().token.clone()
}

/// 设备 id（心跳时用）。注意：这里只能各锁一次，锁着还去拿同一把锁会直接把界面卡死。
pub fn device_id() -> String {
    let known = STATE.lock().unwrap().device.clone();
    if !known.is_empty() {
        return known;
    }
    let fresh = random_id();
    STATE.lock().unwrap().device = fresh.clone();
    save();
    fresh
}

// ───────────────────────────── 心跳（后台线程） ─────────────────────────────

/// 没有本机控制码时（还没连上服务器）多久检查一次
const HEARTBEAT_IDLE: Duration = Duration::from_secs(15);
/// 报了心跳之后隔多久再报（和前端一样一分钟一次，别人最多一两分钟看不到）
const HEARTBEAT_EVERY: Duration = Duration::from_secs(60);

/// 后台心跳用的本机信息（控制码、配对码）
pub struct HostInfo {
    /// 6 位控制码（已经格式化成字母数字）
    pub code: String,
    /// 配对码；没开或者读不出来时 `None`
    pub pairing: Option<String>,
}

type HostProvider = Box<dyn Fn() -> Option<HostInfo> + Send + Sync>;

/// 从正在运行的被控端拿控制码（`lib.rs` 注册）。为什么不直接读配置文件：安装版的密钥是系统服务
/// （SYSTEM）用 DPAPI 加密的，托盘进程解不开，读出来就没有控制码，心跳会一直被跳过，
/// 别人看到的就是"关掉窗口过一会就离线"。
static HOST: std::sync::Mutex<Option<HostProvider>> = std::sync::Mutex::new(None);

/// 机器级的位置：记下登录用户的账号目录（服务里的被控端开机后照着读，见 [`attach_console_user`]）
#[cfg(windows)]
fn pointer() -> PathBuf {
    PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into()))
        .join("Airhand")
        .join("account-dir.txt")
}

/// 托盘进程（登录的用户）启动时调用：把账号目录记到机器级的位置。
/// 服务里的被控端在登录界面/锁屏时也要报心跳（那时还没有登录用户，只能照这里记的路径去读）
#[cfg(windows)]
pub fn remember_dir(dir: &Path) {
    let p = pointer();
    if let Some(parent) = p.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        tracing::warn!("can't create {}: {e}", parent.display());
        return;
    }
    if let Err(e) = std::fs::write(&p, dir.display().to_string()) {
        tracing::debug!("can't write {}: {e}", p.display());
    }
}

/// 服务里的被控端（SYSTEM、控制台会话）用登录用户的账号信息报心跳。
/// 先读 [`remember_dir`] 记下的路径；还没有（从没登录过）就按"这台机器只有一个真实用户"去找。
/// 读到了账号（有令牌）返回 true
#[cfg(windows)]
pub fn attach_console_user() -> bool {
    if token().is_some() {
        return true;
    }
    let remembered = std::fs::read_to_string(pointer())
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_dir());
    match remembered.or_else(single_profile_dir) {
        Some(dir) => {
            tracing::info!("serving the account of {}", dir.display());
            attach(dir);
            token().is_some()
        }
        None => false,
    }
}

/// 这台机器只有一个真实用户时，用他的应用数据目录（`%APPDATA%\app.airhand.client`）
#[cfg(windows)]
fn single_profile_dir() -> Option<PathBuf> {
    let mut found: Option<PathBuf> = None;
    for e in std::fs::read_dir(r"C:\Users").ok()? {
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
        found = Some(p.join("AppData").join("Roaming").join("app.airhand.client"));
    }
    found.filter(|p| p.is_dir())
}

/// 注册"从运行中的被控端取控制码"的办法：进程里只调一次
pub fn provide_host(f: impl Fn() -> Option<HostInfo> + Send + Sync + 'static) {
    if let Ok(mut h) = HOST.lock() {
        *h = Some(Box::new(f));
    }
}

/// 开始后台报心跳：进程里只调一次（见 `lib.rs` 的 setup）。关掉窗口不影响它。
pub fn start_heartbeat() {
    std::thread::Builder::new()
        .name("account-heartbeat".into())
        .spawn(|| {
            loop {
                let wait = match beat_once() {
                    Beat::Skip => HEARTBEAT_IDLE,
                    Beat::Sent => HEARTBEAT_EVERY,
                    // 出错（服务器连不上、没登录）：也按一分钟重试，日志里能看到
                    Beat::Failed => HEARTBEAT_EVERY,
                };
                std::thread::sleep(wait);
            }
        })
        .ok();
}

enum Beat {
    /// 没登录 / 没有控制码：不用报
    Skip,
    Sent,
    Failed,
}

fn beat_once() -> Beat {
    if token().is_none() {
        return Beat::Skip;
    }
    let name = crate::config::self_name();
    // 先从运行中的被控端取（控制码、配对码都是它现在真正在用的），取不到再退回读配置文件
    let from_host = HOST.lock().ok().and_then(|h| h.as_ref().and_then(|f| f()));
    let (code, pairing) = match from_host {
        Some(h) => (h.code, h.pairing),
        None => {
            // 每次都读配置文件：控制码可能刚被改过（见 `config::settings_now`）
            let settings = crate::config::settings_now();
            let Some(code) = settings.code().map(|r| airhand_proto::code_chars(r.code)) else {
                return Beat::Skip;
            };
            // 配对码是明文的状态（没解出来时是空的）
            let pairing_text = crate::config::host_security().pairing.code;
            let pairing = (!pairing_text.trim().is_empty()).then_some(pairing_text);
            (code, pairing)
        }
    };
    match heartbeat(&name, "pc", &code, pairing.as_deref()) {
        Ok(_list) => Beat::Sent,
        Err(e) => {
            tracing::debug!("account heartbeat failed: {e:#}");
            Beat::Failed
        }
    }
}

// ───────────────────────────── 网络 ─────────────────────────────

/// 连账号服务器用的 HTTP 客户端。账号服务器往往是自签名证书（自家 NAS），所以不校验证书；
/// 登录时传的是口令，走 HTTPS 至少不会被旁路看到明文。
fn agent() -> ureq::Agent {
    use ureq::tls::TlsConfig;
    ureq::Agent::config_builder()
        .user_agent(format!("Airhand/{} ({})", crate::config::VERSION, std::env::consts::OS))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .tls_config(TlsConfig::builder().disable_verification(true).build())
        .build()
        .new_agent()
}

#[derive(Deserialize)]
struct SignedIn {
    token: String,
    username: String,
}

#[derive(Deserialize)]
struct DevicesReply {
    devices: Vec<Device>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

/// 发一个请求：`body` 为空是 GET，否则 POST 一段 JSON
fn send(
    agent: &ureq::Agent,
    url: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> Result<ureq::http::Response<ureq::Body>> {
    match body {
        None => {
            let mut req = agent.get(url);
            if let Some(t) = token {
                req = req.header("authorization", &format!("Bearer {t}"));
            }
            Ok(req.call()?)
        }
        Some(v) => {
            let mut req = agent.post(url).header("content-type", "application/json");
            if let Some(t) = token {
                req = req.header("authorization", &format!("Bearer {t}"));
            }
            let bytes = serde_json::to_vec(v)?;
            Ok(req.send(&bytes[..])?)
        }
    }
}

/// 服务器回的错误说明（4xx/5xx 的正文里是 `{"error":"…"}`）
fn problem_of(res: ureq::http::Response<ureq::Body>) -> String {
    let text = res.into_body().read_to_string().unwrap_or_default();
    match serde_json::from_str::<ErrorBody>(&text) {
        Ok(b) => b.error,
        Err(_) => "账号服务器拒绝了这次请求".to_string(),
    }
}

fn json_of<T: DeserializeOwned>(res: ureq::http::Response<ureq::Body>) -> Result<T> {
    let text = res.into_body().read_to_string()?;
    serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("账号服务器回的格式不对：{e}"))
}

// ───────────────────────────── 对外 ─────────────────────────────

pub fn set_url(url: &str) -> View {
    let url = url.trim().to_string();
    let url = if url.is_empty() { DEFAULT_URL.to_string() } else { url };
    {
        let mut s = STATE.lock().unwrap();
        s.url = url;
        // 换了服务器，原来的令牌用不上了
        s.token = None;
        s.username = None;
    }
    save();
    view()
}

/// 登录（`register` 为假）或注册（`register` 为真）
pub fn sign_in_or_up(username: &str, password: &str, register: bool) -> Result<View> {
    let name = username.trim();
    ensure!(!name.is_empty(), "用户名不能为空");
    ensure!(!password.is_empty(), "密码不能为空");
    let url = base();
    let agent = agent();
    let path = if register { "register" } else { "login" };
    let payload = serde_json::json!({ "username": name, "password": password });
    let res = send(&agent, &format!("{url}/api/{path}"), None, Some(&payload))?;
    if !res.status().is_success() {
        bail!("{}", problem_of(res));
    }
    let signed: SignedIn = json_of(res)?;
    {
        let mut s = STATE.lock().unwrap();
        s.token = Some(signed.token);
        s.username = Some(signed.username);
    }
    save();
    Ok(view())
}

pub fn sign_out() -> View {
    {
        let mut s = STATE.lock().unwrap();
        s.token = None;
        s.username = None;
    }
    save();
    view()
}

fn authed(path: &str, body: Option<serde_json::Value>) -> Result<ureq::http::Response<ureq::Body>> {
    let url = base();
    let tok = token().ok_or_else(|| anyhow::anyhow!("还没登录"))?;
    let agent = agent();
    let full = format!("{url}{path}");
    let res = send(&agent, &full, Some(&tok), body.as_ref())?;
    if res.status() == 401 {
        // 令牌过期了（服务重启也会这样）：回到没登录
        {
            let mut s = STATE.lock().unwrap();
            s.token = None;
            s.username = None;
        }
        save();
        bail!("登录过期了，重新登录一下");
    }
    if !res.status().is_success() {
        bail!("{}", problem_of(res));
    }
    Ok(res)
}

fn devices() -> Result<Vec<Device>> {
    let res = authed("/api/devices", None)?;
    let reply: DevicesReply = json_of(res)?;
    Ok(reply.devices)
}

/// 报一下本机现在的控制码（列表靠它更新；一分钟一次）
pub fn heartbeat(name: &str, kind: &str, code: &str, pairing: Option<&str>) -> Result<Vec<Device>> {
    let id = device_id();
    // 桌面版只要有控制码就是开着共享的，别人点一下能直接连
    let body = serde_json::json!({
        "id": id,
        "name": name,
        "kind": kind,
        "code": code,
        "hosting": true,
        "pairing": pairing.unwrap_or(""),
    });
    let res = authed("/api/heartbeat", Some(body))?;
    let reply: DevicesReply = json_of(res)?;
    Ok(reply.devices)
}

/// 在列表里点了同账号的一台（它没开共享，多半是手机）：请它把共享打开。
/// 它下次心跳会拿到 `wake`，自己开共享；这边轮询列表等它变成 `hosting`。
pub fn wake(id: &str) -> Result<Vec<Device>> {
    let res = authed("/api/devices/wake", Some(serde_json::json!({ "id": id })))?;
    let reply: DevicesReply = json_of(res)?;
    Ok(reply.devices)
}

/// 给同账号里的某台设备改个名字（`name` 留空 = 用它自己报的名字）。名字存在服务器上，所有同账号设备看到的都一样
pub fn rename(id: &str, name: &str) -> Result<Vec<Device>> {
    let body = serde_json::json!({ "id": id, "name": name.trim() });
    let res = authed("/api/devices/rename", Some(body))?;
    let reply: DevicesReply = json_of(res)?;
    Ok(reply.devices)
}

/// 从列表里删掉一台（那台电脑下次心跳还会回来，除非它也退出账号）
pub fn forget(id: &str) -> Result<Vec<Device>> {
    let res = authed("/api/devices/forget", Some(serde_json::json!({ "id": id })))?;
    let reply: DevicesReply = json_of(res)?;
    Ok(reply.devices)
}


/// 改账号的用户名（同账号的设备列表里跟着换）
pub fn rename_account(name: &str) -> Result<View> {
    let body = serde_json::json!({ "name": name.trim() });
    let res = authed("/api/account/rename", Some(body))?;
    let reply: SignedIn = json_of(res)?;
    let mut s = STATE.lock().unwrap();
    s.username = Some(reply.username);
    drop(s);
    save();
    Ok(view())
}

/// 改口令（要先给现在的口令）
pub fn change_password(current: &str, next: &str) -> Result<View> {
    let body = serde_json::json!({ "current": current, "next": next });
    let res = authed("/api/account/password", Some(body))?;
    let _: SignedIn = json_of(res)?;
    Ok(view())
}

/// 现在登录着的话顺手拿一次列表（没登录就是空的）
pub fn list() -> Vec<Device> {
    devices().unwrap_or_default()
}

/// 列表；没登录就报"要先登录"（界面据此提示去登录）
pub fn list_result() -> Result<Vec<Device>> {
    devices()
}
