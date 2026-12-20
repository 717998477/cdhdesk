//! 控制端额外使用的中转服务器。主服务器仍由本机被控端和默认控制台共用。
//! 地址也是保存设备时的命名空间；名称只用于显示，不参与连接或信任判断。

use std::sync::{Arc, LazyLock, Mutex};

use airhand_link::LinkConfig;
use airhand_link::net::{MemoryTrust, TrustStore, format_fingerprint, parse_fingerprint};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use super::ServerChoice;

const MAX_RELAYS: usize = 16;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Relay {
    pub name: String,
    pub server: String,
    pub fingerprint: String,
    /// 自定义中继接入令牌；空字符串表示使用编译进程序的默认令牌
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub remembered: Option<String>,
}

impl Relay {
    fn normalize(&mut self) -> Result<()> {
        let choice = ServerChoice::new(&self.server, &self.fingerprint)?.with_token(&self.token)?;
        self.server = choice.server;
        self.fingerprint = choice.fingerprint;
        self.token = choice.token;
        self.name = self.name.trim().to_owned();
        ensure!(self.server.len() <= 512, "server address too long");
        ensure!(
            self.name.chars().count() <= 60 && !self.name.chars().any(char::is_control),
            "invalid server name"
        );
        Ok(())
    }

    #[cfg(windows)]
    pub fn same_settings(&self, other: &Self) -> bool {
        self.name == other.name
            && self.server == other.server
            && self.fingerprint == other.fingerprint
            && self.token == other.token
    }
}

fn read(doc: &DocumentMut) -> Vec<Relay> {
    let mut list = Vec::new();
    let Some(tables) = doc.get("relay").and_then(Item::as_array_of_tables) else {
        return list;
    };
    for table in tables.iter().take(MAX_RELAYS) {
        let Some(server) = table.get("server").and_then(Item::as_str) else {
            continue;
        };
        let mut relay = Relay {
            server: server.into(),
            name: table
                .get("name")
                .and_then(Item::as_str)
                .unwrap_or("")
                .into(),
            fingerprint: match table.get("fingerprint") {
                None => String::new(),
                Some(item) => match item.as_str() {
                    Some(fp) => fp.into(),
                    None => continue,
                },
            },
            token: table
                .get("token")
                .and_then(Item::as_str)
                .unwrap_or("")
                .into(),
            remembered: match table.get("remembered") {
                None => None,
                Some(item) => match item
                    .as_str()
                    .and_then(|s| parse_fingerprint(s).ok().flatten())
                {
                    Some(fp) => Some(format_fingerprint(&fp)),
                    None => continue, // 不能把损坏的证书记录当成首次连接
                },
            },
        };
        if relay.normalize().is_ok()
            && !relay
                .server
                .eq_ignore_ascii_case(super::configured_server(doc))
            && !contains(&list, &relay.server)
        {
            list.push(relay);
        }
    }
    list
}

pub fn contains(list: &[Relay], server: &str) -> bool {
    list.iter().any(|r| r.server.eq_ignore_ascii_case(server))
}

static RELAYS: LazyLock<watch::Sender<Vec<Relay>>> = LazyLock::new(|| {
    let list = super::read_text()
        .and_then(|s| s.parse().ok())
        .map(|doc| read(&doc))
        .unwrap_or_default();
    watch::Sender::new(list)
});

pub fn current() -> Vec<Relay> {
    RELAYS.borrow().clone()
}

pub fn watch() -> watch::Receiver<Vec<Relay>> {
    RELAYS.subscribe()
}

pub fn apply(list: Vec<Relay>) {
    RELAYS.send_if_modified(|old| {
        if *old == list {
            return false;
        }
        *old = list;
        true
    });
}

/// 不接受界面或命名管道提交的首次信任记录。修改名称、调整列表时按地址保留。
pub fn validate(list: &mut [Relay], primary: &str) -> Result<()> {
    ensure!(list.len() <= MAX_RELAYS, "too many relay servers");
    for i in 0..list.len() {
        list[i].normalize()?;
        list[i].remembered = None;
        let server = &list[i].server;
        ensure!(
            !primary.eq_ignore_ascii_case(server) && !contains(&list[..i], server),
            "duplicate relay server"
        );
    }
    Ok(())
}

fn put(doc: &mut DocumentMut, list: &[Relay]) {
    let mut tables = ArrayOfTables::new();
    for r in list {
        let mut t = Table::new();
        t["name"] = value(&r.name);
        t["server"] = value(&r.server);
        t["fingerprint"] = value(&r.fingerprint);
        if !r.token.is_empty() {
            t["token"] = value(&r.token);
        }
        if let Some(fp) = &r.remembered {
            t["remembered"] = value(fp);
        }
        tables.push(t);
    }
    if list.is_empty() {
        doc.remove("relay");
    } else {
        doc["relay"] = Item::ArrayOfTables(tables);
    }
}

// 首次连上和用户保存列表可能同时发生。写入成功后再通知托盘和控制台。
fn update(change: impl FnOnce(&mut Vec<Relay>) -> Result<()>) -> Result<()> {
    static WRITER: Mutex<()> = Mutex::new(());
    let _lock = WRITER.lock().unwrap();
    let mut list = current();
    change(&mut list)?;
    super::edit(|doc| {
        put(doc, &list);
        Ok(())
    })?;
    apply(list);
    Ok(())
}

pub fn save(mut list: Vec<Relay>) -> Result<()> {
    validate(&mut list, &super::link().server)?;
    update(|old| {
        for r in &mut list {
            if let Some(previous) = old.iter().find(|s| s.server == r.server) {
                r.remembered = previous.remembered.clone();
            }
        }
        *old = list;
        Ok(())
    })
}

pub fn remember(server: &str, fp: &[u8; 32]) -> Result<()> {
    update(|list| {
        if let Some(r) = list
            .iter_mut()
            .find(|r| r.server == server && r.fingerprint.is_empty())
        {
            r.remembered.get_or_insert_with(|| format_fingerprint(fp));
        }
        Ok(())
    })
}

struct RelayTrust<F> {
    memory: MemoryTrust,
    save: F,
}

impl<F: Fn(&str, [u8; 32]) + Send + Sync + 'static> TrustStore for RelayTrust<F> {
    fn load(&self, server: &str) -> Option<[u8; 32]> {
        self.memory.load(server)
    }
    fn save(&self, server: &str, fp: [u8; 32]) {
        self.memory.save(server, fp);
        (self.save)(server, fp);
    }
}

/// 只允许已配置的地址。找不到时绝不回退到主服务器。
pub fn link(
    list: &[Relay],
    server: &str,
    save: impl Fn(&str, [u8; 32]) + Send + Sync + 'static,
) -> Option<Arc<LinkConfig>> {
    let r = list.iter().find(|r| r.server == server)?;
    let (name, os) = crate::sysinfo::host_identity();
    let link = LinkConfig::new(server, &r.fingerprint, name, os).ok()?;
    let link = if r.token.is_empty() {
        link
    } else {
        link.with_token(&r.token)
    };
    let remembered = parse_fingerprint(r.remembered.as_deref().unwrap_or("")).ok()?;
    Some(Arc::new(link.with_store(Arc::new(RelayTrust {
        memory: MemoryTrust::with(server, remembered),
        save,
    }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_certificates_never_turn_into_first_use() {
        let doc = r#"
server = "primary:4433"
[[relay]]
server = "primary:4433"
[[relay]]
server = "bad:4433"
fingerprint = "oops"
[[relay]]
server = "broken:4433"
remembered = "?"
[[relay]]
server = "extra:4433"
"#
        .parse()
        .unwrap();
        let list = read(&doc);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].server, "extra:4433");
    }

    #[test]
    fn relay_settings_and_trust_are_scoped_by_address() {
        let mut list = vec![
            Relay {
                name: " A ".into(),
                server: " a:4433 ".into(),
                fingerprint: "AB".repeat(32),
                token: " relay-a-token ".into(),
                remembered: None,
            },
            Relay {
                name: "B".into(),
                server: "b:4433".into(),
                fingerprint: String::new(),
                token: String::new(),
                remembered: Some("ff".repeat(32)),
            },
        ];
        validate(&mut list, "main:4433").unwrap();
        assert_eq!(list[0].name, "A");
        assert_eq!(list[0].fingerprint, "ab".repeat(32));
        assert!(list[1].remembered.is_none());
        assert!(validate(&mut list.clone(), "A:4433").is_err());
        let mut dup = list.clone();
        dup.push(list[0].clone());
        assert!(validate(&mut dup, "main:4433").is_err());
        list[1].remembered = Some("cc".repeat(32));
        let mut doc = DocumentMut::new();
        put(&mut doc, &list);
        let again = super::super::regenerate(Some(&doc.to_string())).unwrap();
        assert_eq!(read(&again), list);
        assert!(link(&list, "unknown:4433", |_, _| {}).is_none());
        assert!(link(&list, "a:4433", |_, _| {}).unwrap().pinned());
        let b = link(&list, "b:4433", |_, _| {}).unwrap();
        let airhand_link::net::Trust::FirstUse(store) = &b.trust else {
            panic!()
        };
        assert_eq!(store.load("b:4433"), Some([0xcc; 32]));
        assert_eq!(store.load("a:4433"), None);
        put(&mut doc, &[]);
        assert!(read(&doc).is_empty());
    }
}
