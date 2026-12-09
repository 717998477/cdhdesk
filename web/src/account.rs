//! 账号与"我的设备"：同一个账号下登录过的电脑互相看得见（就是 UU 远程那种设备列表）。
//!
//! 存在一个 JSON 文件里（`AIRHAND_WEB_ACCOUNTS`，默认 `data/accounts.json`）：
//! * 用户：用户名（不分大小写）、盐、口令的哈希（`sha256` 迭代 [`PASSWORD_ROUNDS`] 次）；不存明文；
//! * 设备：属于哪个用户、设备名、类型（`pc` / `phone` / `web`）、控制码、最后一次心跳的时刻。
//!   电脑登录后每隔一会儿报一次自己的控制码（`/api/heartbeat`），列表就是这样攒出来的；
//! * 会话令牌：只在内存里（服务重启后要重新登录一次）。
//!
//! 接口都用 JSON，Bearer 令牌（`Authorization: Bearer ...`）。没有账号的人照样能输控制码直连：
//! 账号只影响"看不看得见同账号的设备"。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::http::App;

/// 口令哈希迭代次数（个人自用够用，拖慢暴力破解）
const PASSWORD_ROUNDS: u32 = 2000;
/// 用户名长度（字符）
const NAME_MAX: usize = 24;
/// 口令长度（字符）
const PASSWORD_MIN: usize = 6;
const PASSWORD_MAX: usize = 64;
/// 每个账号最多记多少台设备
const DEVICES_MAX: usize = 64;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub users: Vec<User>,
    #[serde(default)]
    pub devices: Vec<DeviceRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    /// 显示用的用户名（注册时输入的）
    pub name: String,
    /// 小写后的用户名，查重用
    pub key: String,
    pub salt: String,
    pub hash: String,
    pub created: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub id: String,
    /// 属于哪个用户（`User::id`）
    pub user: String,
    pub name: String,
    /// `pc` / `phone` / `web`
    pub kind: String,
    /// 控制码（6 位字母数字）
    pub code: String,
    /// 最后一次心跳的时刻（Unix 秒）
    pub seen: u64,
    /// 现在开着共享（能被连）吗
    #[serde(default)]
    pub hosting: bool,
    /// 有人在同账号列表里点了这台、请它把共享打开：请求的时刻（0 = 没有请求）
    #[serde(default)]
    pub wake: u64,
    /// 本机的配对码（同账号的设备互相连不用再手输，直接带着它连）
    #[serde(default)]
    pub pairing: String,
    /// 用户在列表里给这台起的名字（空 = 用它自己报的名字）
    #[serde(default)]
    pub label: String,
}

/// 账号库 + 会话令牌
pub struct Accounts {
    path: Option<PathBuf>,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    store: Store,
    /// 令牌 → (用户 id, 过期时刻)
    sessions: HashMap<String, (String, u64)>,
}

impl Accounts {
    /// `path`：存到哪里（`None`：只在内存里，重启就没了）
    pub fn load(path: Option<PathBuf>) -> Arc<Self> {
        let store = match &path {
            Some(p) => match std::fs::read_to_string(p) {
                Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                    warn!("can't read {}: {e}; starting with no accounts", p.display());
                    Store::default()
                }),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
                Err(e) => {
                    warn!("can't read {}: {e}; starting with no accounts", p.display());
                    Store::default()
                }
            },
            None => Store::default(),
        };
        info!(
            users = store.users.len(),
            devices = store.devices.len(),
            "accounts loaded"
        );
        Arc::new(Self {
            path,
            inner: Mutex::new(Inner {
                store,
                sessions: HashMap::new(),
            }),
        })
    }

    fn save(&self, inner: &Inner) {
        let Some(path) = &self.path else {
            return;
        };
        if let Some(dir) = path.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            warn!("can't create {}: {e}", dir.display());
            return;
        }
        match serde_json::to_string_pretty(&inner.store) {
            Ok(text) => {
                let tmp = path.with_extension("json.tmp");
                if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path))
                {
                    warn!("can't save {}: {e}", path.display());
                }
            }
            Err(e) => warn!("can't serialize the accounts: {e}"),
        }
    }

    /// 令牌对应的用户（没登录、过期了返回 `None`）
    fn user_of(&self, token: &str) -> Option<String> {
        let now = now();
        let mut inner = self.inner.lock().unwrap();
        match inner.sessions.get(token) {
            Some((user, until)) if *until > now => Some(user.clone()),
            Some(_) => {
                inner.sessions.remove(token);
                None
            }
            None => None,
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 随机 id：进程随机的哈希种子 + 时间 + 计数器，再 sha256
fn random_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(now());
    h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let seed = h.finish();
    hex(&Sha256::digest(seed.to_le_bytes()))
}

fn hash_password(salt: &str, password: &str) -> String {
    let mut h = Sha256::digest(format!("airhand\0{salt}\0{password}").as_bytes()).to_vec();
    for _ in 1..PASSWORD_ROUNDS {
        h = Sha256::digest(&h).to_vec();
    }
    hex(&h)
}

fn same(a: &str, b: &str) -> bool {
    // 长度不同也照样比较，时间上不泄露
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= (*a.get(i).unwrap_or(&0) ^ *b.get(i).unwrap_or(&0)) as usize;
    }
    diff == 0
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.trim().split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim().to_string())
}

// ───────────────────────────── 请求 / 响应 ─────────────────────────────

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct SignedIn {
    token: String,
    username: String,
}

#[derive(Serialize)]
struct DeviceView {
    id: String,
    name: String,
    kind: String,
    code: String,
    /// 多久没心跳了（秒）；负数表示刚报过
    seen_ago: i64,
    online: bool,
    /// 现在开着共享（能被连）吗
    hosting: bool,
    /// 本机的配对码（同账号的连它不用手输）
    pairing: String,
}

#[derive(Serialize)]
struct DevicesReply {
    devices: Vec<DeviceView>,
    /// 只对发心跳的那台有意义：有人在列表里点了它，请它把共享打开
    #[serde(default)]
    wake: bool,
}

#[derive(Deserialize)]
struct Heartbeat {
    /// 设备自己的 id（每台电脑固定一个，存本地）
    id: String,
    name: String,
    kind: String,
    code: String,
    /// 现在开着共享吗（手机没开共享也照样报心跳，好让别人看得见）
    #[serde(default)]
    hosting: bool,
    /// 本机的配对码：同账号的设备点一下就能直连，不用再问用户
    #[serde(default)]
    pairing: String,
}

#[derive(Deserialize)]
struct DeviceId {
    id: String,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

fn fail(code: StatusCode, msg: impl Into<String>) -> Response {
    reply(code, ErrorBody { error: msg.into() })
}

/// 回一段 JSON（web 的 axum 没打开 `json` 特性，自己来）
fn reply<T: Serialize>(code: StatusCode, body: T) -> Response {
    match serde_json::to_vec(&body) {
        Ok(bytes) => (code, [(header::CONTENT_TYPE, "application/json")], bytes).into_response(),
        Err(e) => {
            warn!("can't serialize the reply: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "{}").into_response()
        }
    }
}

/// 读请求里的 JSON
fn read<T: DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|e| fail(StatusCode::BAD_REQUEST, format!("请求格式不对：{e}")))
}

/// 心跳超过这么久没来就当不在线（电脑每 60 秒报一次）
const ONLINE_WITHIN: i64 = 150;
/// "请对方打开共享"的请求活多久（秒）
const WAKE_WITHIN: i64 = 120;

fn devices_of(inner: &Inner, user: &str) -> Vec<DeviceView> {
    let now = now();
    let mut list: Vec<DeviceView> = inner
        .store
        .devices
        .iter()
        .filter(|d| d.user == user)
        .map(|d| {
            let ago = now as i64 - d.seen as i64;
            DeviceView {
                id: d.id.clone(),
                name: if d.label.trim().is_empty() { d.name.clone() } else { d.label.clone() },
                kind: d.kind.clone(),
                code: d.code.clone(),
                seen_ago: ago,
                online: ago < ONLINE_WITHIN,
                hosting: d.hosting,
                pairing: d.pairing.clone(),
            }
        })
        .collect();
    // 在线的排前面，然后近的在前
    list.sort_by_key(|d| (!d.online, d.seen_ago));
    list
}

// ───────────────────────────── 接口 ─────────────────────────────

/// 注册（用户名 + 口令），成功就直接登录
async fn register(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let c: Credentials = match read(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let name = c.username.trim().to_string();
    if name.chars().count() < 2 || name.chars().count() > NAME_MAX {
        return fail(StatusCode::BAD_REQUEST, "用户名要 2–24 个字符");
    }
    if c.password.chars().count() < PASSWORD_MIN || c.password.chars().count() > PASSWORD_MAX {
        return fail(StatusCode::BAD_REQUEST, "口令要 6–64 个字符");
    }
    let key = name.to_lowercase();
    let accounts = &app.accounts;
    let mut inner = accounts.inner.lock().unwrap();
    if inner.store.users.iter().any(|u| u.key == key) {
        return fail(StatusCode::CONFLICT, "这个用户名已经有人用了");
    }
    let salt = random_id();
    let user = User {
        id: random_id(),
        name: name.clone(),
        key,
        hash: hash_password(&salt, &c.password),
        salt,
        created: now(),
    };
    inner.store.users.push(user.clone());
    let token = random_id();
    // 30 天
    inner.sessions.insert(token.clone(), (user.id.clone(), now() + 30 * 24 * 3600));
    accounts.save(&inner);
    info!(user = %name, "account registered");
    reply(StatusCode::OK, SignedIn { token, username: name })
}

async fn login(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let c: Credentials = match read(&body) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let key = c.username.trim().to_lowercase();
    let accounts = &app.accounts;
    let mut inner = accounts.inner.lock().unwrap();
    let Some(user) = inner.store.users.iter().find(|u| u.key == key).cloned() else {
        return fail(StatusCode::UNAUTHORIZED, "用户名或口令不对");
    };
    if !same(&hash_password(&user.salt, &c.password), &user.hash) {
        return fail(StatusCode::UNAUTHORIZED, "用户名或口令不对");
    }
    let token = random_id();
    inner.sessions.insert(token.clone(), (user.id.clone(), now() + 30 * 24 * 3600));
    info!(user = %user.name, "account signed in");
    reply(
        StatusCode::OK,
        SignedIn {
            token,
            username: user.name,
        },
    )
}

async fn devices(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let inner = accounts.inner.lock().unwrap();
    reply(
        StatusCode::OK,
        DevicesReply {
            devices: devices_of(&inner, &user),
            wake: false,
        },
    )
}

/// 电脑（被控端）登录之后，每隔一会儿报一次自己的控制码
async fn heartbeat(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let h: Heartbeat = match read(&body) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let name = h.name.trim().to_string();
    let kind = match h.kind.as_str() {
        "phone" | "web" | "pc" => h.kind.clone(),
        _ => "pc".to_string(),
    };
    let mut inner = accounts.inner.lock().unwrap();
    let now = now();
    let mut wake = false;
    match inner.store.devices.iter_mut().find(|d| d.id == h.id) {
        Some(d) => {
            d.user = user.clone();
            d.name = name;
            d.kind = kind;
            d.code = h.code;
            d.seen = now;
            d.hosting = h.hosting;
            d.pairing = h.pairing.trim().to_string();
            // 有人的"点一下连接"请求：取走它（过了两分钟就算了）
            if d.wake > 0 && now >= d.wake && now - d.wake < WAKE_WITHIN as u64 {
                wake = true;
            }
            d.wake = 0;
        }
        None => {
            let mine = inner.store.devices.iter().filter(|d| d.user == user).count();
            if mine < DEVICES_MAX {
                inner.store.devices.push(DeviceRecord {
                    id: h.id,
                    user: user.clone(),
                    name,
                    kind,
                    code: h.code,
                    seen: now,
                    hosting: h.hosting,
                    wake: 0,
                    pairing: h.pairing.trim().to_string(),
                    label: String::new(),
                });
            }
        }
    }
    accounts.save(&inner);
    reply(
        StatusCode::OK,
        DevicesReply {
            devices: devices_of(&inner, &user),
            wake,
        },
    )
}

/// 从列表里删掉一台（设备自己也会在下次心跳时回来，除非它也退出了账号）
async fn forget(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let d: DeviceId = match read(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let mut inner = accounts.inner.lock().unwrap();
    inner.store.devices.retain(|r| !(r.id == d.id && r.user == user));
    accounts.save(&inner);
    reply(
        StatusCode::OK,
        DevicesReply {
            devices: devices_of(&inner, &user),
            wake: false,
        },
    )
}

/// 在列表里点了同账号的某台设备：请它把共享打开（手机没开共享时，"按一下连接"就靠它）。
/// 目标那台下次心跳时会拿到 `wake: true`，把共享打开；这边轮询列表等它变成 `hosting`。
async fn wake(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let d: DeviceId = match read(&body) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let mut inner = accounts.inner.lock().unwrap();
    let now = now();
    match inner
        .store
        .devices
        .iter_mut()
        .find(|r| r.id == d.id && r.user == user)
    {
        Some(r) => {
            r.wake = now;
            info!(device = %r.name, "wake requested");
        }
        None => return fail(StatusCode::NOT_FOUND, "列表里没有这台设备"),
    }
    accounts.save(&inner);
    reply(
        StatusCode::OK,
        DevicesReply {
            devices: devices_of(&inner, &user),
            wake: false,
        },
    )
}

/// 在列表里给某台设备改个名字（只改这台的样子，它自己报的名字还在，清空就恢复）
async fn rename(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Rename {
        id: String,
        #[serde(default)]
        name: String,
    }
    let r: Rename = match read(&body) {
        Ok(r) => r,
        Err(x) => return x,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let label = r.name.trim().to_string();
    if label.chars().count() > 32 {
        return fail(StatusCode::BAD_REQUEST, "名字最多 32 个字");
    }
    let mut inner = accounts.inner.lock().unwrap();
    match inner
        .store
        .devices
        .iter_mut()
        .find(|d| d.id == r.id && d.user == user)
    {
        Some(d) => d.label = label,
        None => return fail(StatusCode::NOT_FOUND, "列表里没有这台设备"),
    }
    accounts.save(&inner);
    reply(
        StatusCode::OK,
        DevicesReply {
            devices: devices_of(&inner, &user),
            wake: false,
        },
    )
}


/// 改账号的用户名（同账号的设备列表里显示的名字跟着换）。查重不分大小写
async fn account_rename(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Rename {
        name: String,
    }
    let r: Rename = match read(&body) {
        Ok(r) => r,
        Err(x) => return x,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    let name = r.name.trim().to_string();
    if name.chars().count() < 2 || name.chars().count() > NAME_MAX {
        return fail(StatusCode::BAD_REQUEST, "用户名要 2–24 个字符");
    }
    let key = name.to_lowercase();
    let mut inner = accounts.inner.lock().unwrap();
    // 查重要在改之前做（借用检查）
    let taken = inner.store.users.iter().any(|o| o.key == key && o.id != user);
    match inner.store.users.iter_mut().find(|u| u.id == user) {
        Some(u) => {
            if u.key != key {
                if taken {
                    return fail(StatusCode::CONFLICT, "这个用户名已经有人用了");
                }
                u.key = key;
            }
            u.name = name.clone();
        }
        None => return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下"),
    }
    accounts.save(&inner);
    info!(user = %name, "account renamed");
    reply(
        StatusCode::OK,
        SignedIn {
            token,
            username: name,
        },
    )
}

/// 改口令：要先给现在的口令。改完其它地方的登录不受影响（令牌还在）
async fn account_password(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Change {
        current: String,
        #[serde(rename = "next")]
        next: String,
    }
    let c: Change = match read(&body) {
        Ok(c) => c,
        Err(x) => return x,
    };
    let Some(token) = bearer(&headers) else {
        return fail(StatusCode::UNAUTHORIZED, "要先登录");
    };
    let accounts = &app.accounts;
    let Some(user) = accounts.user_of(&token) else {
        return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下");
    };
    if c.next.chars().count() < PASSWORD_MIN || c.next.chars().count() > PASSWORD_MAX {
        return fail(StatusCode::BAD_REQUEST, "口令要 6–64 个字符");
    }
    let mut inner = accounts.inner.lock().unwrap();
    let name = match inner.store.users.iter_mut().find(|u| u.id == user) {
        Some(u) => {
            if !same(&hash_password(&u.salt, &c.current), &u.hash) {
                return fail(StatusCode::UNAUTHORIZED, "现在的口令不对");
            }
            let salt = random_id();
            u.hash = hash_password(&salt, &c.next);
            u.salt = salt;
            u.name.clone()
        }
        None => return fail(StatusCode::UNAUTHORIZED, "登录过期了，重新登录一下"),
    };
    accounts.save(&inner);
    info!(user = %name, "account password changed");
    reply(StatusCode::OK, SignedIn { token, username: name })
}


// ───────────────────────────── 后台管理（网页控制台的"管理"） ─────────────────────────────

/// 后台管理看到的一台设备
#[derive(Serialize)]
pub struct AdminDevice {
    pub id: String,
    /// 配对码（第一次连这台要输的）
    pub pairing: String,
    /// 它自己报的名字
    pub name: String,
    /// 列表里给它起的名字（空 = 用它自己报的）
    pub label: String,
    pub kind: String,
    pub code: String,
    /// 最后一次心跳的时刻（Unix 秒，0 = 没报过）
    pub seen: u64,
    pub online: bool,
}

/// 后台管理看到的一个账号
#[derive(Serialize)]
pub struct AdminUser {
    pub id: String,
    pub name: String,
    /// 注册时间（Unix 秒）
    pub created: u64,
    pub devices: Vec<AdminDevice>,
}

impl Accounts {
    /// 所有账号和它们的设备（控制台的管理页用）
    pub fn admin_users(&self) -> Vec<AdminUser> {
        let inner = self.inner.lock().unwrap();
        let now = now() as i64;
        inner
            .store
            .users
            .iter()
            .map(|u| AdminUser {
                id: u.id.clone(),
                name: u.name.clone(),
                created: u.created,
                devices: inner
                    .store
                    .devices
                    .iter()
                    .filter(|d| d.user == u.id)
                    .map(|d| AdminDevice {
                        id: d.id.clone(),
                        pairing: d.pairing.clone(),
                        name: d.name.clone(),
                        label: d.label.clone(),
                        kind: d.kind.clone(),
                        code: d.code.clone(),
                        seen: d.seen,
                        online: (now - d.seen as i64) < ONLINE_WITHIN,
                    })
                    .collect(),
            })
            .collect()
    }

    /// 后台管理：从账号里删掉一台设备（它那个控制码的记录也跟着没了；那台再回来会重新登记）。
    /// 返回它原来用的控制码（没有这台时是 `None`）：调用方拿它去让中继立即释放
    pub fn admin_delete_device(&self, id: &str) -> Option<String> {
        let mut inner = self.inner.lock().unwrap();
        let code = inner
            .store
            .devices
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.code.clone())?;
        inner.store.devices.retain(|d| d.id != id);
        self.save(&inner);
        info!(device = id, "device removed from an account (admin)");
        Some(code)
    }

    /// 后台管理：改账号的用户名（不用原口令）。返回 `Err` 是名字不合格 / 撞名
    pub fn admin_rename_user(&self, id: &str, name: &str) -> Result<String, String> {
        let name = name.trim().to_string();
        if name.chars().count() < 2 || name.chars().count() > NAME_MAX {
            return Err("用户名要 2–24 个字符".into());
        }
        let key = name.to_lowercase();
        let mut inner = self.inner.lock().unwrap();
        if inner.store.users.iter().any(|u| u.id != id && u.key == key) {
            return Err("这个用户名已经有人用了".into());
        }
        let Some(u) = inner.store.users.iter_mut().find(|u| u.id == id) else {
            return Err("没有这个账号".into());
        };
        u.name = name.clone();
        u.key = key;
        self.save(&inner);
        info!(user = %name, "account renamed (admin)");
        Ok(name)
    }

    /// 后台管理：直接给账号设一个新口令（不用原口令）
    pub fn admin_set_password(&self, id: &str, next: &str) -> Result<(), String> {
        if next.chars().count() < PASSWORD_MIN || next.chars().count() > PASSWORD_MAX {
            return Err("口令要 6–64 个字符".into());
        }
        let mut inner = self.inner.lock().unwrap();
        let Some(u) = inner.store.users.iter_mut().find(|u| u.id == id) else {
            return Err("没有这个账号".into());
        };
        let salt = random_id();
        u.hash = hash_password(&salt, next);
        u.salt = salt;
        let name = u.name.clone();
        self.save(&inner);
        info!(user = %name, "account password reset (admin)");
        Ok(())
    }

    /// 后台管理：整个账号删掉（它的设备记录、登录会话一起清掉）。返回删掉的设备数
    pub fn admin_delete_user(&self, id: &str) -> usize {
        let mut inner = self.inner.lock().unwrap();
        let before = inner.store.devices.len();
        inner.store.devices.retain(|d| d.user != id);
        let gone = before - inner.store.devices.len();
        inner.store.users.retain(|u| u.id != id);
        inner.sessions.retain(|_, (user, _)| user != id);
        self.save(&inner);
        info!(user = id, devices = gone, "account removed (admin)");
        gone
    }
}

/// `/api` 下的路由（不经过网页的访问密码：账号自己就是凭据）
pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/api/register", post(register))
        .route("/api/login", post(login))
        .route("/api/devices", get(devices))
        .route("/api/heartbeat", post(heartbeat))
        .route("/api/devices/forget", post(forget))
        .route("/api/devices/wake", post(wake))
        .route("/api/devices/rename", post(rename))
        .route("/api/account/rename", post(account_rename))
        .route("/api/account/password", post(account_password))
}

/// 账号库存在哪里：`AIRHAND_WEB_ACCOUNTS`，默认和证书放在一起（`accounts.json`）
pub fn store_path(cert: Option<&Path>, data: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AIRHAND_WEB_ACCOUNTS") {
        return Some(PathBuf::from(p));
    }
    if let Some(dir) = data {
        return Some(dir.join("accounts.json"));
    }
    cert.and_then(|c| Some(c.parent()?.join("accounts.json")))
}
