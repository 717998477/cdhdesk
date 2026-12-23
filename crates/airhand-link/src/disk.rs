//! 共享磁盘的被控端：把本机的一些盘按协议 [`airhand_proto::disk`] 交给控制端读写。
//!
//! 各平台给 [`share`] 一份可以共享的根（Windows：`C:`、`D:`……；Linux/macOS：`/`、家目录……），控制端
//! [`DiskMsg::Roots`] 时回这些。请求都在阻塞线程里做（本机磁盘慢的时候不挡住会话的读任务——Ping、
//! 输入还要照常走），回答经会话的 `Outbox` 发回去。

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, UNIX_EPOCH};

use airhand_proto::disk::{DiskEntry, DiskError, DiskMsg, DiskRoot, MAX_LIST, READ_MAX, WRITE_MAX};
use airhand_proto::session::HostMsg;
use tokio::sync::Semaphore;
use tracing::debug;

use crate::host::queue::{Outbox, SendError};

/// 一个可以共享给控制端的根
#[derive(Debug, Clone)]
pub struct ShareRoot {
    /// 显示的名字，`"C:"`、`"/"` 这样
    pub label: String,
    /// 本机的路径
    pub base: PathBuf,
    /// 可以让控制端写
    pub write: bool,
}

/// 这台被控端现在共享哪些根：会话开始之前由平台设一次（改了之后新的会话才按新的来）
static SHARED: RwLock<Vec<ShareRoot>> = RwLock::new(Vec::new());

/// 设成现在共享哪些根（`None`：不共享，控制端挂不上）
pub fn share(roots: Vec<ShareRoot>) {
    *SHARED.write().unwrap() = roots;
}

/// 现在共享哪些根
pub fn shared() -> Vec<ShareRoot> {
    SHARED.read().unwrap().clone()
}

/// 请求在日志里的名字（回答返回空：回答不走这里）
fn op_name(msg: &DiskMsg) -> &'static str {
    match msg {
        DiskMsg::Roots { .. } => "Roots",
        DiskMsg::Stat { .. } => "Stat",
        DiskMsg::List { .. } => "List",
        DiskMsg::Open { .. } => "Open",
        DiskMsg::Close { .. } => "Close",
        DiskMsg::Read { .. } => "Read",
        DiskMsg::Write { .. } => "Write",
        DiskMsg::Truncate { .. } => "Truncate",
        DiskMsg::Rename { .. } => "Rename",
        DiskMsg::Remove { .. } => "Remove",
        DiskMsg::Mkdir { .. } => "Mkdir",
        _ => "",
    }
}

/// 同时最多做这么多个磁盘操作（多的排队）。控制端现在 4 条背写线程、一批最多 24 块，
/// 32 这个数会让后两批在原地等前一排，抬到 64 才跟得上
const MAX_OPS: usize = 64;

/// 一个打开着的句柄
struct Handle {
    /// 目录没有文件句柄（Windows 上 `File::open` 打开目录会被拒，以前就是这个让所有目录打不开）。
    /// 每个句柄单独一把锁：读写时把 `Arc` 抄出来就放开全局的 `state`，不然所有块都排成一队——
    /// 一个来回才传一块，速度就被钉在"块大小 ÷ 来回时间"（一块 1MB、来回 15ms 就只有 60MB/s）
    file: Option<Arc<File>>,
    path: PathBuf,
    dir: bool,
    write: bool,
}

struct State {
    roots: Vec<ShareRoot>,
    handles: HashMap<u32, Handle>,
    next: u32,
}

/// 一个会话的共享磁盘
#[derive(Clone)]
pub struct Disk {
    inner: Arc<Inner>,
}

/// 回答怎么发出去（被控端：会话的 `Outbox`；控制端：控制通道 / 大块通道）。
/// `Err(msg)`：下游排满了，过一会儿拿这条再试（回答不能丢，也不能在这里阻塞——调用点在 tokio 任务里）
pub type Sender = Arc<dyn Fn(DiskMsg) -> Result<(), DiskMsg> + Send + Sync>;

struct Inner {
    out: Mutex<Option<Sender>>,
    state: Mutex<State>,
    ops: Arc<Semaphore>,
}

impl Disk {
    /// 会话开始时建一个：`out` 是这个会话的发送端（被控端，共享的根由 [`share`] 设）
    pub fn start(out: Outbox) -> Self {
        let send: Sender = Arc::new(move |m: DiskMsg| {
            let msg = HostMsg::Disk(Some(m));
            match out.send(&msg) {
                Ok(()) => Ok(()),
                Err(SendError::Full) => match msg {
                    HostMsg::Disk(Some(m)) => Err(m),
                    _ => Ok(()),
                },
                Err(_) => Ok(()),
            }
        });
        Self::start_with(shared(), send)
    }

    /// 同上，但根和发送端自己给：控制端也当服务端（把自己的盘给它连着的被控端挂）
    pub fn start_with(roots: Vec<ShareRoot>, send: Sender) -> Self {
        debug!(roots = roots.len(), "shared disk started");
        Self {
            inner: Arc::new(Inner {
                out: Mutex::new(Some(send)),
                state: Mutex::new(State {
                    roots,
                    handles: HashMap::new(),
                    next: 1,
                }),
                ops: Arc::new(Semaphore::new(MAX_OPS)),
            }),
        }
    }

    /// 换掉现在共享的根（反向共享中途打开/关掉开关时用，不用重连）
    pub fn set_roots(&self, roots: Vec<ShareRoot>) {
        let mut st = self.inner.state.lock().unwrap();
        st.roots = roots;
    }

    /// 处理控制端的一条消息（回答由它自己发）。会话结束时 [`Disk::close`]
    pub fn handle(&self, msg: DiskMsg) {
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let Ok(_permit) = inner.ops.clone().acquire_owned().await else {
                return;
            };
            let work = inner.clone();
            let started = std::time::Instant::now();
            let what = op_name(&msg);
            // 一条磁盘请求出意外不能把整程序带走：兜住、记下来、这条请求不回话
            let reply = tokio::task::spawn_blocking(move || {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work.run(msg)))
                    .unwrap_or_else(|_| {
                        tracing::error!("a shared-disk request crashed, skipped it");
                        None
                    })
            })
            .await
            .unwrap_or(None);
            // 慢操作记一行（被控端的 stream.log）：Remove 拖了十几秒，到底是本机磁盘/杀毒把它扣住了，
            // 还是请求没送到——到被控端日志里一看这一行就知道
            let took = started.elapsed();
            let limit = if matches!(what, "Read" | "Write") {
                Duration::from_millis(3000)
            } else {
                Duration::from_millis(800)
            };
            if !what.is_empty() && took >= limit {
                crate::trace::line(
                    "disk",
                    format!("{what} 在本机做了 {} ms", took.as_millis()),
                );
            }
            if let Some(mut reply) = reply {
                // 下游排满了就等一下再交：丢一个回答，对面就卡在那儿等它
                while let Some(back) = inner.try_send(reply) {
                    reply = back;
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            }
        });
    }

    /// 会话结束：放开发送端，之后不再回答
    pub fn close(&self) {
        self.inner.out.lock().unwrap().take();
    }
}

impl Inner {
    /// 交出去。`Some(msg)`：没交出去，等会儿用这个再试
    fn try_send(&self, msg: DiskMsg) -> Option<DiskMsg> {
        let out = self.out.lock().unwrap().clone();
        out.and_then(|out| out(msg).err())
    }

    fn run(&self, msg: DiskMsg) -> Option<DiskMsg> {
        match msg {
            DiskMsg::Roots { req } => {
                let roots = self
                    .state
                    .lock()
                    .unwrap()
                    .roots
                    .iter()
                    .map(|r| {
                        let (size, free) = capacity(&r.base);
                        DiskRoot {
                            name: r.label.clone(),
                            write: r.write,
                            size,
                            free,
                        }
                    })
                    .collect();
                Some(DiskMsg::RootsReply {
                    req,
                    roots,
                    error: None,
                })
            }
            DiskMsg::Stat { req, path } => {
                let r = self
                    .resolve(&path)
                    .and_then(|p| stat(&p).map_err(Into::into));
                Some(match r {
                    Ok(e) => DiskMsg::StatReply {
                        req,
                        entry: Some(e),
                        error: None,
                    },
                    Err(e) => DiskMsg::StatReply {
                        req,
                        entry: None,
                        error: Some(e),
                    },
                })
            }
            DiskMsg::List { req, path } => {
                let r = self
                    .resolve(&path)
                    .and_then(|p| list(&p).map_err(Into::into));
                Some(match r {
                    Ok((entries, more)) => DiskMsg::ListReply {
                        req,
                        entries,
                        more,
                        error: None,
                    },
                    Err(e) => DiskMsg::ListReply {
                        req,
                        entries: Vec::new(),
                        more: false,
                        error: Some(e),
                    },
                })
            }
            DiskMsg::Open {
                req,
                path,
                write,
                create,
                dir,
                truncate,
            } => {
                let r = self.open(&path, write, create, dir, truncate);
                // 诊断：哪个进程答的、共享了几个根、拼出来的本机路径
                let labels: Vec<String> = {
                    let st = self.state.lock().unwrap();
                    st.roots.iter().map(|r| r.label.clone()).collect()
                };
                let p = self.resolve(&path).ok();
                let detail = Some(format!(
                    "pid={} roots={labels:?} path={path:?} → {:?} dir={dir} write={write}",
                    std::process::id(),
                    p,
                ));
                match r {
                    Ok((id, entry)) => Some(DiskMsg::OpenReply {
                        req,
                        id: Some(id),
                        entry: Some(entry),
                        error: None,
                        detail,
                    }),
                    Err(e) => Some(DiskMsg::OpenReply {
                        req,
                        id: None,
                        entry: None,
                        error: Some(e),
                        detail,
                    }),
                }
            }
            DiskMsg::Read {
                req,
                id,
                offset,
                len,
            } => {
                let len = len.min(READ_MAX) as usize;
                let mut buf = vec![0u8; len];
                let r = self
                    .with_handle(id, |file| read_into(file, offset, &mut buf))
                    .map(|done| {
                        buf.truncate(done);
                    });
                Some(match r {
                    Ok(()) => DiskMsg::ReadReply {
                        req,
                        data: buf,
                        error: None,
                    },
                    Err(e) => DiskMsg::ReadReply {
                        req,
                        data: Vec::new(),
                        error: Some(e),
                    },
                })
            }
            DiskMsg::Write {
                req,
                id,
                offset,
                mut data,
            } => {
                data.truncate(WRITE_MAX as usize);
                let len = data.len() as u32;
                let r = self
                    .check_write(id)
                    .and_then(|()| self.with_handle(id, |file| write_all_at(file, offset, &data)));
                match r {
                    Ok(()) => {
                        let entry = stat_handle(self, id).ok();
                        Some(DiskMsg::WriteReply {
                            req,
                            written: len,
                            entry,
                            error: None,
                        })
                    }
                    Err(e) => Some(DiskMsg::WriteReply {
                        req,
                        written: 0,
                        entry: None,
                        error: Some(e),
                    }),
                }
            }
            DiskMsg::Truncate { req, id, size } => {
                let r = self
                    .check_write(id)
                    .and_then(|()| self.with_handle(id, |file| file.set_len(size)));
                Some(match r {
                    Ok(()) => DiskMsg::Reply {
                        req,
                        entry: stat_handle(self, id).ok(),
                        error: None,
                    },
                    Err(e) => DiskMsg::Reply {
                        req,
                        entry: None,
                        error: Some(e),
                    },
                })
            }
            DiskMsg::Rename {
                req,
                from,
                to,
                replace,
            } => {
                let r = (|| {
                    let a = self.resolve(&from)?;
                    let b = self.resolve(&to)?;
                    if !self.writable(&a) {
                        return Err(DiskError::ReadOnly);
                    }
                    if !replace && b.exists() {
                        return Err(DiskError::Exists);
                    }
                    rename(&a, &b).map_err(|e| io_error(&e))
                })();
                Some(DiskMsg::Reply {
                    req,
                    entry: None,
                    error: r.err(),
                })
            }
            DiskMsg::Remove { req, path, dir } => {
                let r = (|| {
                    let p = self.resolve(&path)?;
                    if !self.writable(&p) {
                        return Err(DiskError::ReadOnly);
                    }
                    let res = if dir {
                        std::fs::remove_dir(&p)
                    } else {
                        std::fs::remove_file(&p)
                    };
                    res.map_err(|e| io_error(&e))
                })();
                Some(DiskMsg::Reply {
                    req,
                    entry: None,
                    error: r.err(),
                })
            }
            DiskMsg::Mkdir { req, path } => {
                let r = (|| {
                    let p = self.resolve(&path)?;
                    if !self.writable(&p) {
                        return Err(DiskError::ReadOnly);
                    }
                    std::fs::create_dir(&p).map_err(|e| io_error(&e))
                })();
                Some(DiskMsg::Reply {
                    req,
                    entry: None,
                    error: r.err(),
                })
            }
            DiskMsg::Close { id } => {
                self.state.lock().unwrap().handles.remove(&id);
                None
            }
            // 回答不该到这儿来（控制端的请求才有）
            _ => None,
        }
    }

    /// 相对路径 → 本机路径。不在任何共享根里、路径不合规矩：`Invalid`（或 `Denied`）
    fn resolve(&self, path: &str) -> Result<PathBuf, DiskError> {
        if !airhand_proto::disk::valid_path(path) {
            return Err(DiskError::Invalid);
        }
        let first = path.split('/').next().unwrap_or("");
        let roots = self.state.lock().unwrap().roots.clone();
        // 先按路径第一段直接找共享根（安卓的“手机存储”不是盘符）；找不到再按盘符/`/` 的旧规则找
        let root = roots
            .iter()
            .find(|r| r.label == first)
            .or_else(|| {
                let fallback = root_of(path);
                roots.iter().find(|r| r.label == fallback)
            })
            .ok_or(DiskError::NotFound)?;
        // 空的相对路径是根自己：`resolve` 传进来的是 `""`，段里的 `C:` 单独处理
        let mut p = root.base.clone();
        for (i, seg) in path.split('/').enumerate() {
            // 盘符/共享根名字本身不算目录段（`手机存储/Download` 里的第一段）
            if seg.is_empty() || is_drive(seg) || (i == 0 && seg == root.label) {
                continue;
            }
            p.push(seg);
        }
        Ok(p)
    }

    /// 这个本机路径在哪个共享根里、那个根让不让写
    fn writable(&self, p: &Path) -> bool {
        let roots = self.state.lock().unwrap().roots.clone();
        roots.iter().any(|r| r.write && p.starts_with(&r.base))
    }

    fn open(
        &self,
        path: &str,
        write: bool,
        create: bool,
        dir: bool,
        truncate: bool,
    ) -> Result<(u32, DiskEntry), DiskError> {
        let p = self.resolve(path)?;
        if write && !self.writable(&p) {
            return Err(DiskError::ReadOnly);
        }
        if create {
            match (dir, &p) {
                (true, _) => {
                    if !p.exists() {
                        std::fs::create_dir(&p).map_err(|e| io_error(&e))?;
                    }
                }
                (false, _) => {
                    if !p.exists() {
                        if let Some(parent) = p.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        std::fs::File::create(&p).map_err(|e| io_error(&e))?;
                    }
                }
            }
        }
        let dir = dir || p.is_dir();
        let handle = if dir {
            // 只确认这个目录读得动；句柄不占，读/写本来就走不到这里（见 with_handle）
            std::fs::read_dir(&p).map_err(|e| io_error(&e))?;
            Handle {
                file: None,
                path: p.clone(),
                dir: true,
                write: false,
            }
        } else {
            let mut opt = OpenOptions::new();
            opt.read(true);
            if write {
                opt.write(true);
            }
            if truncate {
                if !write {
                    return Err(DiskError::ReadOnly);
                }
                opt.truncate(true);
            }
            Handle {
                file: Some(Arc::new(opt.open(&p).map_err(|e| io_error(&e))?)),
                path: p.clone(),
                dir: false,
                write,
            }
        };
        let entry = stat(&p)?;
        let mut st = self.state.lock().unwrap();
        let id = st.next;
        st.next = st.next.wrapping_add(1).max(1);
        st.handles.insert(id, handle);
        Ok((id, entry))
    }

    /// 这个句柄能不能写（只读的共享、只读打开的都不能）
    fn check_write(&self, id: u32) -> Result<(), DiskError> {
        let st = self.state.lock().unwrap();
        match st.handles.get(&id) {
            Some(h) if h.write => Ok(()),
            Some(_) => Err(DiskError::ReadOnly),
            None => Err(DiskError::Closed),
        }
    }

    /// 拿到句柄的文件做一次读写：只在找句柄那一小会儿占着全局锁，读写本身用的是定位读写
    /// （`seek_read`/`read_at`），不碰文件位置指针，所以同一个文件的几块可以真正同时读
    fn with_handle<F, R>(&self, id: u32, f: F) -> Result<R, DiskError>
    where
        F: FnOnce(&File) -> std::io::Result<R>,
    {
        let file = {
            let st = self.state.lock().unwrap();
            let Some(h) = st.handles.get(&id) else {
                return Err(DiskError::Closed);
            };
            if h.dir {
                return Err(DiskError::Invalid);
            }
            h.file.clone().ok_or(DiskError::Closed)?
        };
        f(&file).map_err(|e| io_error(&e))
    }
}

/// 从 `offset` 读满 `buf`（定位读，不动文件指针，可以几块同时读）
fn read_into(file: &File, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        let n = read_at(file, &mut buf[done..], offset + done as u64)?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(done)
}

/// 往 `offset` 写满 `data`（定位写）
fn write_all_at(file: &File, mut offset: u64, data: &[u8]) -> std::io::Result<()> {
    let mut done = 0;
    while done < data.len() {
        let n = write_at(file, &data[done..], offset)?;
        if n == 0 {
            return Err(std::io::Error::from(std::io::ErrorKind::WriteZero));
        }
        done += n;
        offset += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_read(buf, offset)
}

#[cfg(windows)]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_write(buf, offset)
}

#[cfg(not(windows))]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.read_at(buf, offset)
}

#[cfg(not(windows))]
fn write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.write_at(buf, offset)
}

fn stat_handle(inner: &Inner, id: u32) -> Result<DiskEntry, DiskError> {
    let path = {
        let st = inner.state.lock().unwrap();
        st.handles.get(&id).map(|h| h.path.clone())
    };
    match path {
        Some(p) => stat(&p),
        None => Err(DiskError::Closed),
    }
}

/// 路径的第一段是哪个盘：`"C:/Windows"` 的第一段是 `C:`，`"/home"`（Linux）的第一段就是 `/`
fn root_of(path: &str) -> String {
    let first = path.split('/').next().unwrap_or("");
    if is_drive(first) {
        first.to_string()
    } else {
        // 没有盘符的（Linux/macOS 的 `/`）：只有 `/` 这一个根
        "/".to_string()
    }
}

fn is_drive(seg: &str) -> bool {
    seg.len() == 2
        && seg.ends_with(':')
        && seg.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
}

fn io_error(e: &std::io::Error) -> DiskError {
    match e.kind() {
        std::io::ErrorKind::NotFound => DiskError::NotFound,
        std::io::ErrorKind::PermissionDenied => DiskError::Denied,
        std::io::ErrorKind::AlreadyExists => DiskError::Exists,
        std::io::ErrorKind::DirectoryNotEmpty => DiskError::NotEmpty,
        _ => match e.raw_os_error() {
            // ERROR_DIR_NOT_EMPTY / ENOTEMPTY
            Some(145) | Some(39) => DiskError::NotEmpty,
            Some(5) | Some(13) => DiskError::Denied,
            Some(2) | Some(3) => DiskError::NotFound,
            _ => DiskError::Io,
        },
    }
}

fn mtime_of(md: &std::fs::Metadata) -> u64 {
    md.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn ctime_of(md: &std::fs::Metadata) -> u64 {
    md.created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn stat(p: &Path) -> Result<DiskEntry, DiskError> {
    let md = std::fs::symlink_metadata(p).map_err(|e| io_error(&e))?;
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.to_string_lossy().to_string());
    let is_dir = md.is_dir();
    Ok(DiskEntry {
        name,
        dir: is_dir,
        size: if is_dir { 0 } else { md.len() },
        mtime: mtime_of(&md),
        ctime: ctime_of(&md),
        readonly: md.permissions().readonly(),
        hidden: false,
    })
}

fn list(p: &Path) -> Result<(Vec<DiskEntry>, bool), DiskError> {
    let rd = std::fs::read_dir(p).map_err(|e| io_error(&e))?;
    let mut out = Vec::new();
    let mut more = false;
    for ent in rd.flatten() {
        if out.len() >= MAX_LIST {
            more = true;
            break;
        }
        let Ok(md) = ent.metadata() else { continue };
        let name = ent.file_name().to_string_lossy().to_string();
        // 隐藏、系统文件也照列（Explorer 自己会按属性隐藏）
        let is_dir = md.is_dir();
        out.push(DiskEntry {
            name,
            dir: is_dir,
            size: if is_dir { 0 } else { md.len() },
            mtime: mtime_of(&md),
            ctime: ctime_of(&md),
            readonly: md.permissions().readonly(),
            hidden: false,
        });
    }
    Ok((out, more))
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

#[cfg(windows)]
/// 这个盘一共多大、还剩多少（控制端拿它显示"1.00 TB 可用，共 1.00 TB"）
#[cfg(windows)]
fn capacity(base: &Path) -> (u64, u64) {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = base
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    let mut total = 0u64;
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    if ok != 0 { (total, free) } else { (0, 0) }
}

#[cfg(not(windows))]
fn capacity(base: &Path) -> (u64, u64) {
    let _ = base;
    (0, 0)
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    /// `lpFreeBytesAvailableToCaller`、`lpTotalNumberOfBytes`、`lpTotalNumberOfFreeBytes`
    fn GetDiskFreeSpaceExW(
        dir: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

/// 本机有哪些盘可以共享（Windows：`C:`、`D:`……；别的系统：`/`）
pub fn local_roots() -> Vec<(String, PathBuf)> {
    #[cfg(windows)]
    {
        let mut out = Vec::new();
        for c in 'C'..='Z' {
            let p = PathBuf::from(format!("{c}:\\"));
            if p.exists() {
                out.push((format!("{c}:"), p));
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        vec![("/".to_string(), PathBuf::from("/"))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_named_non_drive_root() {
        let disk = Disk::start_with(
            vec![ShareRoot {
                label: "手机存储".into(),
                base: PathBuf::from("/storage/emulated/0"),
                write: true,
            }],
            Arc::new(|_: DiskMsg| Ok(())),
        );
        assert_eq!(
            disk.inner.resolve("手机存储/Download").unwrap(),
            PathBuf::from("/storage/emulated/0/Download")
        );
        assert!(disk.inner.resolve("别处/Download").is_err());
    }
}
