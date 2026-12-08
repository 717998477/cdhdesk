//! 客户端锁定（"界面锁"）：远程协助期间别人碰不了这台电脑上的 Airhand，设置、控制码都改不了，
//! 要口令才能解锁。设置存在当前用户的应用数据目录里（`client-lock.json`），只有界面（托盘进程）读写，
//! 被控端服务不需要它。
//!
//! * `enabled`：总开关；
//! * `during_remote`：本机正在被远程控制时自动锁，控制结束后自动解开；
//! * `at_startup`：打开 Airhand 时锁着；
//! * `on_minimize`：最小化时锁上（回来时要口令）。

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 口令哈希迭代次数
const ROUNDS: u32 = 2000;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Lock {
    pub enabled: bool,
    pub during_remote: bool,
    pub at_startup: bool,
    pub on_minimize: bool,
    pub salt: String,
    pub hash: String,
}

impl Default for Lock {
    fn default() -> Self {
        Self {
            enabled: false,
            during_remote: true,
            at_startup: false,
            on_minimize: false,
            salt: String::new(),
            hash: String::new(),
        }
    }
}

/// 发给界面的状态（不含口令）
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub enabled: bool,
    pub has_password: bool,
    pub during_remote: bool,
    pub at_startup: bool,
    pub on_minimize: bool,
}

impl Lock {
    fn view(&self) -> View {
        View {
            enabled: self.enabled,
            has_password: !self.hash.is_empty(),
            during_remote: self.during_remote,
            at_startup: self.at_startup,
            on_minimize: self.on_minimize,
        }
    }
}

static PATH: LazyLock<Mutex<Option<PathBuf>>> = LazyLock::new(|| Mutex::new(None));
static STATE: LazyLock<Mutex<Lock>> = LazyLock::new(|| Mutex::new(Lock::default()));

fn now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn salt() -> String {
    let mut rng = rand::rng();
    use rand::Rng;
    let mut bytes = [0u8; 16];
    rng.fill(&mut bytes);
    hex(&bytes)
}

fn hash(salt: &str, password: &str) -> String {
    let mut h = Sha256::digest(format!("airhand-lock\0{salt}\0{password}").as_bytes()).to_vec();
    for _ in 1..ROUNDS {
        h = Sha256::digest(&h).to_vec();
    }
    hex(&h)
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0)) as usize;
    }
    diff == 0
}

/// 应用数据目录里的 `client-lock.json`
pub fn attach(dir: PathBuf) {
    let path = dir.join("client-lock.json");
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            tracing::warn!("can't create {}: {e}", parent.display());
        }
    }
    if let Ok(text) = std::fs::read_to_string(&path) {
        match serde_json::from_str::<Lock>(&text) {
            Ok(l) => *STATE.lock().unwrap() = l,
            Err(e) => tracing::warn!("can't read {}: {e}", path.display()),
        }
    }
    *PATH.lock().unwrap() = Some(path);
}

fn save() {
    let path = PATH.lock().unwrap().clone();
    let Some(path) = path else {
        return;
    };
    let state = STATE.lock().unwrap().clone();
    match serde_json::to_string_pretty(&state) {
        Ok(text) => {
            if let Err(e) = std::fs::write(&path, text) {
                tracing::warn!("can't save {}: {e}", path.display());
            }
        }
        Err(e) => tracing::warn!("can't serialize the client lock: {e}"),
    }
}

/// 界面上改的几项（只带要改的那些）
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub enabled: Option<bool>,
    pub during_remote: Option<bool>,
    pub at_startup: Option<bool>,
    pub on_minimize: Option<bool>,
}

pub fn view() -> View {
    STATE.lock().unwrap().view()
}

/// 改某几项（`None` 表示不动）。总开关打开之前必须已经有口令
pub fn set(
    enabled: Option<bool>,
    during_remote: Option<bool>,
    at_startup: Option<bool>,
    on_minimize: Option<bool>,
) -> Result<View> {
    let mut s = STATE.lock().unwrap();
    if let Some(v) = enabled {
        ensure!(
            !v || !s.hash.is_empty(),
            "先设置安全密码，再打开客户端锁定"
        );
        s.enabled = v;
    }
    if let Some(v) = during_remote {
        s.during_remote = v;
    }
    if let Some(v) = at_startup {
        s.at_startup = v;
    }
    if let Some(v) = on_minimize {
        s.on_minimize = v;
    }
    let view = s.view();
    drop(s);
    save();
    Ok(view)
}

/// 设置 / 修改安全密码。已经设过要提供旧的（`old` 为空时只在还没设过时能用）
pub fn set_password(old: Option<&str>, new: &str) -> Result<View> {
    if new.chars().count() < 4 {
        bail!("密码要 4 位以上");
    }
    {
        let mut s = STATE.lock().unwrap();
        if !s.hash.is_empty() {
            let old = old.unwrap_or_default();
            ensure!(
                same(&hash(&s.salt, old), &s.hash),
                "原来的密码不对"
            );
        }
        s.salt = salt();
        s.hash = hash(&s.salt, new);
    }
    save();
    Ok(view())
}

/// 解锁时用：口令对不对
pub fn verify(password: &str) -> bool {
    let s = STATE.lock().unwrap();
    if s.hash.is_empty() {
        return true;
    }
    same(&hash(&s.salt, password), &s.hash)
}

/// 清掉密码（总开关随之关掉）
pub fn clear_password() -> View {
    {
        let mut s = STATE.lock().unwrap();
        s.hash.clear();
        s.salt.clear();
        s.enabled = false;
    }
    save();
    view()
}

/// 界面上"现在该不该自动锁上"：本机正在被控制（`remote`）时按 `during_remote`
pub fn should_lock_remote(remote: bool) -> bool {
    let s = STATE.lock().unwrap();
    s.enabled && s.has_password_() && remote && s.during_remote
}

/// 打开 Airhand 时锁着吗
pub fn lock_at_startup() -> bool {
    let s = STATE.lock().unwrap();
    s.enabled && s.has_password_() && s.at_startup
}

/// 最小化时锁上吗
pub fn lock_on_minimize() -> bool {
    let s = STATE.lock().unwrap();
    s.enabled && s.has_password_() && s.on_minimize
}

impl Lock {
    fn has_password_(&self) -> bool {
        !self.hash.is_empty()
    }
}
