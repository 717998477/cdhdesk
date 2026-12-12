//! 共享磁盘：被控端把一个盘符（`C:`、`D:`……）共享给控制端，控制端用 WinFsp 挂成本机的盘符。
//!
//! 和剪贴板里的文件（[`crate::files`]）不一样，这里是**随机读写**的远程文件系统：打开、读、写、列目录、
//! 改名、删除都由控制端发起，被控端在自己的盘上直接做（`std::fs`），每次请求都回答。
//!
//! # 路径
//!
//! 路径一律相对被挂载的那个共享根，用 `/` 分开（`""` 是根，`"Windows/System32/drivers"`）。被控端按
//! [`valid_path`] 检查每一段：不能是空的、`.`、`..`，不能带 `\`、`:`、NUL，不能太深。检查通过的路径再拼到
//! 共享根上，所以控制端没法跳出共享根。
//!
//! # 通道
//!
//! 一条消息装数据的（[`DiskMsg::ReadReply`]、[`DiskMsg::Write`]）走大块通道：一次最多 [`READ_MAX`] 字节，
//! 加头也远小于 [`crate::MAX_BULK_MSG`]。别的都走控制通道。
//!
//! # 句柄
//!
//! [`DiskMsg::Open`] 返回一个句柄编号（被控端分配，一个会话里递增），之后的读、写、截断、关闭都用它。
//! 关闭没有回答：控制端（WinFsp）关文件时不能等一个往返。

use minicbor::{Decode, Encode};
use serde::{Deserialize, Serialize};

use crate::SessionLane;
use crate::cbor::open_enum;

/// 一次读最多这么多字节（大块通道一条消息最多 [`crate::MAX_BULK_MSG`]）
pub const READ_MAX: u32 = 1024 * 1024;

/// 一次写最多这么多字节
pub const WRITE_MAX: u32 = 1024 * 1024;

/// 列目录一次最多这么多项（更多的列到哪儿算哪儿，WinFsp 会再列）
pub const MAX_LIST: usize = 4096;

/// 路径最多这么多段
pub const MAX_DEPTH: usize = 64;

/// 路径的一段最多这么多字节（UTF-8）
pub const MAX_NAME: usize = 255;

open_enum! {
    /// 磁盘操作为什么失败（控制端按自己的界面语言显示，WinFsp 里换成对应的 NTSTATUS）
    pub enum DiskError {
        NotFound = 0 => "notFound",
        Denied = 1 => "denied",
        Exists = 2 => "exists",
        NotEmpty = 3 => "notEmpty",
        Invalid = 4 => "invalid",
        Io = 5 => "io",
        /// 这个共享是只读的
        ReadOnly = 6 => "readOnly",
        TooLarge = 7 => "tooLarge",
        Busy = 8 => "busy",
        Closed = 9 => "closed",
    }
}

/// 被控端共享出来的一个盘
#[derive(Encode, Decode, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskRoot {
    /// 盘符，`"C:"` 这样
    #[n(0)]
    pub name: String,
    /// 可以写（否则只读）
    #[n(1)]
    pub write: bool,
    /// 总共多少字节（0：不知道）
    #[n(2)]
    pub size: u64,
    /// 还剩多少字节（0：不知道）
    #[n(3)]
    pub free: u64,
}

/// 一项文件 / 目录。JSON（交给界面的）是 camelCase
#[derive(Encode, Decode, Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    /// 名称（不含目录）
    #[n(0)]
    pub name: String,
    #[n(1)]
    pub dir: bool,
    #[n(2)]
    pub size: u64,
    /// 修改时间（Unix 毫秒）
    #[n(3)]
    pub mtime: u64,
    /// 创建时间（Unix 毫秒）
    #[cbor(n(4), default)]
    #[serde(default)]
    pub ctime: u64,
    #[n(5)]
    pub readonly: bool,
    #[n(6)]
    pub hidden: bool,
}

impl DiskEntry {
    /// 目录的大小按 0 算
    pub fn size_bytes(&self) -> u64 {
        if self.dir { 0 } else { self.size }
    }
}

/// 共享磁盘的消息（两个方向都在这里，`req` 由发起的一方分配，回答照抄）
#[derive(Encode, Decode, Debug, Clone, PartialEq, Eq)]

pub enum DiskMsg {
    /// 有哪些盘可以挂
    #[n(0)]
    Roots {
        #[n(0)]
        req: u32,
    },
    #[n(1)]
    RootsReply {
        #[n(0)]
        req: u32,
        #[n(1)]
        roots: Vec<DiskRoot>,
        #[cbor(n(2), default)]
        error: Option<DiskError>,
    },
    /// 看一项东西的样子
    #[n(2)]
    Stat {
        #[n(0)]
        req: u32,
        #[n(1)]
        path: String,
    },
    #[n(3)]
    StatReply {
        #[n(0)]
        req: u32,
        #[cbor(n(1), default)]
        entry: Option<DiskEntry>,
        #[cbor(n(2), default)]
        error: Option<DiskError>,
    },
    /// 列目录
    #[n(4)]
    List {
        #[n(0)]
        req: u32,
        #[n(1)]
        path: String,
    },
    #[n(5)]
    ListReply {
        #[n(0)]
        req: u32,
        #[n(1)]
        entries: Vec<DiskEntry>,
        #[cbor(n(2), default)]
        more: bool,
        #[cbor(n(3), default)]
        error: Option<DiskError>,
    },
    /// 打开（承诺写权限时带着 `write`）；`create` 时不存在就建（`dir` 时建目录）
    #[n(6)]
    Open {
        #[n(0)]
        req: u32,
        #[n(1)]
        path: String,
        #[n(2)]
        write: bool,
        #[n(3)]
        create: bool,
        #[n(4)]
        dir: bool,
        /// 打开时覆盖（`create` 且不是目录）
        #[cbor(n(5), default)]
        truncate: bool,
    },
    #[n(7)]
    OpenReply {
        #[n(0)]
        req: u32,
        #[cbor(n(1), default)]
        id: Option<u32>,
        #[cbor(n(2), default)]
        entry: Option<DiskEntry>,
        #[cbor(n(3), default)]
        error: Option<DiskError>,
        /// 被控端自己写的一句诊断（哪个进程、共享了几个根、拼出来的本机路径）
        #[cbor(n(4), default)]
        detail: Option<String>,
    },
    /// 从 `offset` 读最多 `len` 字节
    #[n(8)]
    Read {
        #[n(0)]
        req: u32,
        #[n(1)]
        id: u32,
        #[n(2)]
        offset: u64,
        #[n(3)]
        len: u32,
    },
    #[n(9)]
    ReadReply {
        #[n(0)]
        req: u32,
        #[cbor(n(1), with = "minicbor::bytes")]
        data: Vec<u8>,
        #[cbor(n(2), default)]
        error: Option<DiskError>,
    },
    /// 从 `offset` 写 `data`
    #[n(10)]
    Write {
        #[n(0)]
        req: u32,
        #[n(1)]
        id: u32,
        #[n(2)]
        offset: u64,
        #[cbor(n(3), with = "minicbor::bytes")]
        data: Vec<u8>,
    },
    #[n(11)]
    WriteReply {
        #[n(0)]
        req: u32,
        #[n(1)]
        written: u32,
        #[cbor(n(2), default)]
        entry: Option<DiskEntry>,
        #[cbor(n(3), default)]
        error: Option<DiskError>,
    },
    /// 改成 `size` 那么大
    #[n(12)]
    Truncate {
        #[n(0)]
        req: u32,
        #[n(1)]
        id: u32,
        #[n(2)]
        size: u64,
    },
    /// 把 `from` 改名成 `to`
    #[n(13)]
    Rename {
        #[n(0)]
        req: u32,
        #[n(1)]
        from: String,
        #[n(2)]
        to: String,
        #[n(3)]
        replace: bool,
    },
    /// 删掉（`dir` 时删目录，只能删空的）
    #[n(14)]
    Remove {
        #[n(0)]
        req: u32,
        #[n(1)]
        path: String,
        #[n(2)]
        dir: bool,
    },
    /// 建目录
    #[n(15)]
    Mkdir {
        #[n(0)]
        req: u32,
        #[n(1)]
        path: String,
    },
    /// 关掉句柄（不回答）
    #[n(16)]
    Close {
        #[n(0)]
        id: u32,
    },
    /// 一般的回答：成功（没有 `error`）或失败
    #[n(17)]
    Reply {
        #[n(0)]
        req: u32,
        #[cbor(n(1), default)]
        entry: Option<DiskEntry>,
        #[cbor(n(2), default)]
        error: Option<DiskError>,
    },
}

impl DiskMsg {
    /// 这条消息走哪条通道
    pub fn lane(&self) -> SessionLane {
        match self {
            DiskMsg::ReadReply { .. } | DiskMsg::Write { .. } => SessionLane::Bulk,
            _ => SessionLane::Control,
        }
    }

    /// 是回答（控制端收到时据此放进等着的那个请求里）
    pub fn is_reply(&self) -> bool {
        matches!(
            self,
            DiskMsg::RootsReply { .. }
                | DiskMsg::StatReply { .. }
                | DiskMsg::ListReply { .. }
                | DiskMsg::OpenReply { .. }
                | DiskMsg::ReadReply { .. }
                | DiskMsg::WriteReply { .. }
                | DiskMsg::Reply { .. }
        )
    }

    /// 请求的编号（回答里是被回答的那个）
    pub fn req(&self) -> u32 {
        match self {
            DiskMsg::Roots { req }
            | DiskMsg::RootsReply { req, .. }
            | DiskMsg::Stat { req, .. }
            | DiskMsg::StatReply { req, .. }
            | DiskMsg::List { req, .. }
            | DiskMsg::ListReply { req, .. }
            | DiskMsg::Open { req, .. }
            | DiskMsg::OpenReply { req, .. }
            | DiskMsg::Read { req, .. }
            | DiskMsg::ReadReply { req, .. }
            | DiskMsg::Write { req, .. }
            | DiskMsg::WriteReply { req, .. }
            | DiskMsg::Truncate { req, .. }
            | DiskMsg::Rename { req, .. }
            | DiskMsg::Remove { req, .. }
            | DiskMsg::Mkdir { req, .. }
            | DiskMsg::Reply { req, .. } => *req,
            DiskMsg::Close { .. } => 0,
        }
    }
}

/// 协议里的路径段：不是空的、`.`、`..`，没有 `\`、`:`、NUL，不太长
pub fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.len() <= MAX_NAME
        && !s.contains(['/', '\\', ':', '\0'])
}

/// 路径合不合规矩（`""` 是根）。
///
/// 控制端挂着一个共享根，发过来的路径以这个根的盘符开头（`"C:"`、`"C:/Users"`）：一个会话可能挂着好几个盘，
/// 被控端靠开头这一段找根。没有盘符的（Linux / macOS 的 `/` 根）就是相对根。
pub fn valid_path(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    if path.starts_with('/') || path.ends_with("/") || path.contains("//") {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > MAX_DEPTH {
        return false;
    }
    match parts.split_first() {
        // 开头是盘符（`C:`）：允许，后面照常检查
        Some((drive, rest)) if is_drive(drive) => rest.iter().all(|s| valid_name(s)),
        Some(_) => parts.iter().all(|s| valid_name(s)),
        None => true,
    }
}

/// 是不是盘符（`"C:"`）
pub fn is_drive(seg: &str) -> bool {
    let mut chars = seg.chars();
    matches!((chars.next(), chars.next(), chars.next()), (Some(c), Some(':'), None) if c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert!(valid_path(""));
        assert!(valid_path("Windows"));
        assert!(valid_path("Windows/System32/drivers/etc"));
        assert!(valid_path("中文 目录/文件.txt"));
        // 盘符开头的（一个会话挂好几个盘）
        assert!(valid_path("C:"));
        assert!(valid_path("C:/Windows"));
        assert!(!valid_path("C:/"));
        assert!(!valid_path("CC:"));
        for bad in [
            "/",
            "/Windows",
            "Windows/",
            "a//b",
            "..",
            "../x",
            "a/../../x",
            "a\\b",
            "1:/x",
            "a/b:c",
            "a\0b",
        ] {
            assert!(!valid_path(bad), "{bad:?}");
        }
    }

    #[test]
    fn messages_roundtrip() {
        let entry = DiskEntry {
            name: "a.txt".into(),
            dir: false,
            size: 5,
            mtime: 1,
            ctime: 2,
            readonly: false,
            hidden: false,
        };
        let msgs = [
            DiskMsg::Roots { req: 1 },
            DiskMsg::RootsReply {
                req: 1,
                roots: vec![DiskRoot {
                    name: "C:".into(),
                    write: true,
                    size: 0,
                    free: 0,
                }],
                error: None,
            },
            DiskMsg::Stat {
                req: 2,
                path: "a".into(),
            },
            DiskMsg::StatReply {
                req: 2,
                entry: Some(entry.clone()),
                error: None,
            },
            DiskMsg::List {
                req: 3,
                path: "".into(),
            },
            DiskMsg::ListReply {
                req: 3,
                entries: vec![entry.clone()],
                more: false,
                error: None,
            },
            DiskMsg::Open {
                req: 4,
                path: "a".into(),
                write: true,
                create: false,
                dir: false,
                truncate: false,
            },
            DiskMsg::OpenReply {
                req: 4,
                id: Some(7),
                entry: Some(entry.clone()),
                error: None,
                detail: None,
            },
            DiskMsg::Read {
                req: 5,
                id: 7,
                offset: 0,
                len: READ_MAX,
            },
            DiskMsg::ReadReply {
                req: 5,
                data: vec![1, 2, 3],
                error: None,
            },
            DiskMsg::Write {
                req: 6,
                id: 7,
                offset: 0,
                data: vec![4, 5],
            },
            DiskMsg::WriteReply {
                req: 6,
                written: 2,
                entry: Some(entry),
                error: None,
            },
            DiskMsg::Truncate {
                req: 7,
                id: 7,
                size: 0,
            },
            DiskMsg::Rename {
                req: 8,
                from: "a".into(),
                to: "b".into(),
                replace: true,
            },
            DiskMsg::Remove {
                req: 9,
                path: "b".into(),
                dir: false,
            },
            DiskMsg::Mkdir {
                req: 10,
                path: "d".into(),
            },
            DiskMsg::Close { id: 7 },
            DiskMsg::Reply {
                req: 11,
                entry: None,
                error: Some(DiskError::Denied),
            },
        ];
        for m in msgs {
            let wire = minicbor::to_vec(&m).unwrap();
            let back: DiskMsg = minicbor::decode(&wire).unwrap();
            assert_eq!(back, m);
            assert!(wire.len() <= crate::MAX_BULK_MSG);
        }
        assert_eq!(
            DiskMsg::ReadReply {
                req: 5,
                data: vec![],
                error: None
            }
            .lane(),
            SessionLane::Bulk
        );
        assert_eq!(
            DiskMsg::Read {
                req: 5,
                id: 1,
                offset: 0,
                len: 1
            }
            .lane(),
            SessionLane::Control
        );
    }
}

impl DiskMsg {
    /// 这是请求（要对方做事）还是回答（回答前面的请求）？
    ///
    /// 会话两端都可能当"服务端"：被控端把本机的盘给控制端挂（请求由控制端发、被控端答），
    /// 反过来控制端也能把自己的盘给被控端挂（请求由被控端发、控制端答）。
    pub fn is_request(&self) -> bool {
        matches!(
            self,
            Self::Roots { .. }
                | Self::Stat { .. }
                | Self::List { .. }
                | Self::Open { .. }
                | Self::Read { .. }
                | Self::Write { .. }
                | Self::Truncate { .. }
                | Self::Rename { .. }
                | Self::Remove { .. }
                | Self::Mkdir { .. }
                | Self::Close { .. }
        )
    }
}
