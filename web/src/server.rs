//! 网页控制台连接哪个中转服务器：启动时读 `AIRHAND_SERVER` / `AIRHAND_SERVER_FP`，
//! 在控制台的"设置 → 服务器"里改过之后写进数据目录（Docker 镜像里是 `/data/server.json`），
//! 重启后继续使用改过的设置。改了之后新打开的标签页用新地址；旧标签页刷新后跟着换。

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use airhand_link::LinkConfig;
use airhand_link::net::{format_fingerprint, parse_fingerprint};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::trust::FileTrust;

/// 保存在文件里的服务器设置
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub server: String,
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub token: String,
}

/// 前端 `ServerConfig` 需要的形状（桌面版和网页版共用一套设置界面）
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    /// 网页控制台只有一个中转服务器
    pub relays: Vec<serde_json::Value>,
    pub server: String,
    pub fingerprint: String,
    pub token: String,
    /// 没有固定指纹时，第一次连接记住的证书
    pub remembered: Option<String>,
    pub default_server: String,
    pub default_fingerprint: String,
}

struct Current {
    choice: Choice,
    link: Arc<LinkConfig>,
}

pub struct ServerState {
    name: String,
    os: String,
    default_choice: Choice,
    file: Option<PathBuf>,
    trust_file: Option<PathBuf>,
    current: RwLock<Current>,
}

impl ServerState {
    /// `server` / `fingerprint`：环境变量里的默认设置；`file`：改过之后保存的位置；
    /// `trust_file`：没有固定指纹时记住服务器证书的位置
    pub fn load(
        server: &str,
        fingerprint: &str,
        token: &str,
        name: String,
        os: String,
        file: Option<PathBuf>,
        trust_file: Option<PathBuf>,
    ) -> Result<Self> {
        let default_choice =
            Choice::parse(server, fingerprint, token).map_err(anyhow::Error::msg)?;

        let mut choice = default_choice.clone();
        if let Some(path) = &file {
            match std::fs::read_to_string(path) {
                Ok(text) => match serde_json::from_str::<Choice>(&text)
                    .map_err(anyhow::Error::from)
                    .and_then(|c| {
                        Choice::parse(&c.server, &c.fingerprint, &c.token)
                            .map_err(anyhow::Error::msg)
                    }) {
                    Ok(saved) => {
                        info!(path = %path.display(), server = %saved.server, "using the relay server saved from the web console");
                        choice = saved;
                    }
                    Err(e) => {
                        warn!(path = %path.display(), "ignoring an invalid saved relay server setting: {e:#}")
                    }
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    warn!(path = %path.display(), "can't read the saved relay server setting: {e}")
                }
            }
        }

        let state = Self {
            name,
            os,
            default_choice,
            file,
            trust_file,
            current: RwLock::new(Current {
                link: Arc::new(LinkConfig::new("", "", "", "")?),
                choice: choice.clone(),
            }),
        };
        let link = state.build_link(&choice)?;
        state.replace(choice, link);
        Ok(state)
    }

    fn build_link(&self, choice: &Choice) -> Result<Arc<LinkConfig>> {
        let mut link = LinkConfig::new(
            &choice.server,
            &choice.fingerprint,
            self.name.clone(),
            self.os.clone(),
        )
        .context("invalid relay server certificate fingerprint")?;
        if !choice.token.is_empty() {
            link = link.with_token(&choice.token);
        }
        if !link.pinned() {
            match &self.trust_file {
                Some(path) => {
                    link = link.with_store(Arc::new(FileTrust::new(path.clone())));
                }
                None => warn!(
                    "AIRHAND_SERVER_FP is not set: the relay server's certificate is remembered on the first connection, but only until restart (set AIRHAND_SERVER_TRUST to keep it, or AIRHAND_SERVER_FP to pin it)"
                ),
            }
        }
        Ok(Arc::new(link))
    }

    fn replace(&self, choice: Choice, link: Arc<LinkConfig>) {
        let mut cur = self.current.write().unwrap_or_else(|e| e.into_inner());
        cur.choice = choice;
        cur.link = link;
    }

    /// 现在每个新标签页连接用的配置
    pub fn current(&self) -> Arc<LinkConfig> {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .link
            .clone()
    }

    pub fn config(&self) -> ServerConfig {
        let cur = self.current.read().unwrap_or_else(|e| e.into_inner());
        let remembered = if cur.choice.fingerprint.is_empty() {
            cur.link.trusted_fingerprint()
        } else {
            None
        };
        ServerConfig {
            relays: Vec::new(),
            server: cur.choice.server.clone(),
            fingerprint: cur.choice.fingerprint.clone(),
            token: cur.choice.token.clone(),
            remembered,
            default_server: self.default_choice.server.clone(),
            default_fingerprint: self.default_choice.fingerprint.clone(),
        }
    }

    /// 保存并立即换到新服务器。写文件失败时不换，免得重启后悄悄回到旧设置。
    pub fn set(
        &self,
        server: &str,
        fingerprint: &str,
        token: &str,
    ) -> std::result::Result<ServerConfig, String> {
        let choice = Choice::parse(server, fingerprint, token)?;
        let link = self.build_link(&choice).map_err(|e| format!("{e:#}"))?;
        // 不固定指纹（留空）时清掉上次自动记住的证书，让新证书能在第一次连接时重新被记住。
        // 只删 trust 文件，不改服务器地址或令牌。
        if choice.fingerprint.is_empty() {
            if let Some(path) = &self.trust_file {
                match std::fs::remove_file(path) {
                    Ok(()) => info!(
                        path = %path.display(),
                        "cleared the remembered relay certificate fingerprint"
                    ),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(format!(
                            "清掉上次记住的中继证书失败（{}）：{e}",
                            path.display()
                        ));
                    }
                }
            }
        }
        if let Some(path) = &self.file {
            write_choice(path, &choice).map_err(|e| format!("保存服务器设置失败：{e:#}"))?;
        } else {
            warn!(
                "no persistent data directory is configured; the new relay server setting lasts until restart"
            );
        }
        info!(server = %choice.server, pinned = !choice.fingerprint.is_empty(), "relay server settings changed from the web console");
        self.replace(choice, link);
        Ok(self.config())
    }
}

impl Choice {
    pub fn parse(
        server: &str,
        fingerprint: &str,
        token: &str,
    ) -> std::result::Result<Self, String> {
        let server = normalize_server(server);
        check_server(&server).map_err(|e| format!("{e:#}"))?;
        let fingerprint = parse_fingerprint(fingerprint)
            .map_err(|e| format!("{e:#}"))?
            .map(|fp| format_fingerprint(&fp))
            .unwrap_or_default();
        let token = token.trim();
        let token = if token.is_empty() || token == airhand_link::net::default_access_token() {
            String::new()
        } else {
            if !(4..=128).contains(&token.chars().count()) || token.chars().any(char::is_control) {
                return Err("接入令牌要 4 到 128 个字符".to_string());
            }
            token.to_string()
        };
        Ok(Self {
            server,
            fingerprint,
            token,
        })
    }
}

fn write_choice(path: &Path, choice: &Choice) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("can't create {}", dir.display()))?;
    }
    let body = serde_json::to_vec_pretty(choice)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body).with_context(|| format!("can't write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("can't replace {}", path.display()))?;
    Ok(())
}

/// 数据文件的位置：`AIRHAND_WEB_SERVER_FILE`，否则 `AIRHAND_WEB_DATA/server.json`，否则证书旁边的 `server.json`
pub fn store_path(cert: Option<&Path>, data: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AIRHAND_WEB_SERVER_FILE") {
        return Some(PathBuf::from(p));
    }
    if let Some(dir) = data {
        return Some(dir.join("server.json"));
    }
    cert.and_then(|c| Some(c.parent()?.join("server.json")))
}

/// 去掉 http(s)://、路径和两端空白，顺便转全角符号（和桌面版 config::ServerChoice::new 相同）
fn normalize_server(s: &str) -> String {
    let fixed: String = s
        .trim()
        .chars()
        .map(|c| match c {
            '：' => ':',
            '／' => '/',
            '。' => '.',
            '　' => ' ',
            _ => c,
        })
        .collect();
    let mut t = fixed.trim();
    for scheme in ["http://", "https://"] {
        if let Some(rest) = t.strip_prefix(scheme) {
            t = rest;
            break;
        }
    }
    t.split('/').next().unwrap_or(t).trim().to_string()
}

fn check_server(s: &str) -> Result<()> {
    let Some((host, port)) = s.rsplit_once(':') else {
        bail!("the server address must be host:port, got {s:?}");
    };
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid server host {host:?}");
    }
    if port.is_empty()
        || !port.bytes().all(|b| b.is_ascii_digit())
        || !port.parse::<u16>().is_ok_and(|p| p != 0)
    {
        bail!("invalid server port {port:?}");
    }
    let bracketed = host.starts_with('[');
    if bracketed != host.ends_with(']') || (!bracketed && host.contains(':')) {
        bail!("write IPv6 server addresses in brackets, like [2001:db8::1]:4433");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_and_fingerprint_validation() {
        assert!(Choice::parse(" https://cdhwan.pw:6677/path ", "AA:bb", "").is_err());
        let c = Choice::parse("cdhwan.pw:6677", &"AB".repeat(32), " my-relay-token ").unwrap();
        assert_eq!(c.server, "cdhwan.pw:6677");
        assert_eq!(c.fingerprint, "ab".repeat(32));
        assert_eq!(c.token, "my-relay-token");
        assert!(Choice::parse("cdhwan.pw", "", "").is_err());
        assert!(Choice::parse("cdhwan.pw:0", "", "").is_err());
        assert!(Choice::parse("cdhwan.pw:6677", "", "abc").is_err());
    }

    #[test]
    fn saved_setting_overrides_env_and_persists() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("airhand-web-server-{}-{nanos}", std::process::id()));
        let file = dir.join("server.json");
        let trust = dir.join("server-trust.txt");
        let state = ServerState::load(
            "old.invalid:6677",
            "",
            "",
            "web".into(),
            "linux".into(),
            Some(file.clone()),
            Some(trust.clone()),
        )
        .unwrap();
        assert_eq!(state.config().server, "old.invalid:6677");
        // 固定过一次指纹，再改成留空时应该把记住的 trust 文件清掉
        state.set("cdhwan.pw:6677", &"AB".repeat(32), "").unwrap();
        std::fs::write(&trust, "cdhwan.pw:6677 old\n").unwrap();
        assert!(trust.exists());

        let updated = state.set("cdhwan.pw:6677", "", "my-relay-token").unwrap();
        assert!(!trust.exists());
        assert_eq!(updated.server, "cdhwan.pw:6677");
        assert_eq!(updated.token, "my-relay-token");
        assert_eq!(updated.default_server, "old.invalid:6677");
        assert_eq!(state.current().token, "my-relay-token");

        let loaded = ServerState::load(
            "old.invalid:6677",
            "",
            "",
            "web".into(),
            "linux".into(),
            Some(file),
            Some(trust),
        )
        .unwrap();
        assert_eq!(loaded.config().server, "cdhwan.pw:6677");
        assert_eq!(loaded.config().token, "my-relay-token");
        let _ = std::fs::remove_dir_all(dir);
    }
}
