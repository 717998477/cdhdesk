//! 双栏文件互传：一边是本机、一边是对方，列目录、往对面复制，带进度、暂停、取消。
//!
//! 两个方向用的通道不一样，因为它们的瓶颈本来就不一样：
//!
//! * **本机 → 对面**（写）：走"复制文件粘贴到对方"那条路（[`crate::files`] 的公告 + 文件通道上的额度流），
//!   对面按自己的速度取，一块一块连续发。共享磁盘的写是一块一问一答，一块 1MiB 等一个来回，写满千兆的
//!   十几分之一都到不了，所以传文件不用它；
//! * **对面 → 本机**（读）：还是共享磁盘那条通道，同时几块在路上（[`DEPTH`]），读本来就快；
//! * 复制在 tokio 任务里跑，进度通过 [`Sink`] 交回控制台；暂停、取消对上传是"让对面别再取"，
//!   对下载是"自己别再读"。
//!
//! 路径的写法：本机是平台自己的（Windows 上 `C:\Users\...`），对面是共享磁盘的（`C:`、`C:/Users/...`，用 `/`）。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use airhand_proto::disk::DiskMsg;
use serde::Serialize;

use crate::controller::disk::DiskClient;

/// 一块多大（读、写都按它切：共享磁盘的上限就是 1 MiB，见 `airhand_proto::disk::WRITE_MAX`）
const CHUNK: usize = 1024 * 1024;
/// 同时几块在路上
const DEPTH: usize = 4;
/// 进度最多隔这么久报一次（每块都报的话，一个 GB 就是一千条消息）
const PROGRESS_EVERY: Duration = Duration::from_millis(120);

/// 文件列表里的一项
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PaneEntry {
    pub name: String,
    /// 这一项自己的路径（本机是平台路径，对面是 `/` 分隔的）
    pub path: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: u64,
}

/// 一层目录
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PaneListing {
    /// 现在在哪（空的是盘符那一层）
    pub path: String,
    /// 上一层（已经是顶了就是 `None`）
    pub parent: Option<String>,
    pub entries: Vec<PaneEntry>,
}

/// 一次复制走到了哪儿
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: u32,
    /// 正在传的那个文件的名字
    pub name: String,
    pub done: u64,
    pub total: u64,
    /// `running` / `paused` / `done` / `failed` / `cancelled`
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 进度往哪儿报
pub type Sink = Arc<dyn Fn(Progress) + Send + Sync>;

/// 一个进行中的复制：控制台拿着它暂停、继续、取消
#[derive(Debug)]
pub struct Handle {
    pub id: u32,
    paused: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
}

impl Handle {
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        // 暂停着也能取消：放开开关，让任务醒过来看到取消
        self.paused.store(false, Ordering::Relaxed);
    }
}

fn err(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

// ───────────────────────────── 列目录 ─────────────────────────────

/// 本机的根：Windows 是各个盘符，别的系统是 `/` 和用户目录
pub fn local_roots() -> Vec<PaneEntry> {
    let mut out = Vec::new();
    #[cfg(windows)]
    {
        for c in 'A'..='Z' {
            let path = format!("{c}:\\");
            if Path::new(&path).exists() {
                out.push(PaneEntry {
                    name: format!("{c}:"),
                    path,
                    dir: true,
                    size: 0,
                    mtime: 0,
                });
            }
        }
    }
    #[cfg(not(windows))]
    {
        out.push(PaneEntry {
            name: "/".into(),
            path: "/".into(),
            dir: true,
            size: 0,
            mtime: 0,
        });
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            out.push(PaneEntry {
                name: "~".into(),
                path: home.to_string_lossy().into_owned(),
                dir: true,
                size: 0,
                mtime: 0,
            });
        }
    }
    out
}

fn mtime_ms(m: Option<std::time::SystemTime>) -> u64 {
    m.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 本机的一层目录（`""` 是盘符那一层）
pub fn list_local(path: &str) -> Result<PaneListing, String> {
    if path.is_empty() {
        return Ok(PaneListing {
            path: String::new(),
            parent: None,
            entries: local_roots(),
        });
    }
    let dir = PathBuf::from(path);
    let mut entries = Vec::new();
    let read = std::fs::read_dir(&dir).map_err(|e| format!("{e}"))?;
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let meta = match item.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        entries.push(PaneEntry {
            name,
            path: item.path().to_string_lossy().into_owned(),
            dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            mtime: mtime_ms(meta.modified().ok()),
        });
    }
    sort(&mut entries);
    Ok(PaneListing {
        path: path.to_string(),
        parent: dir
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| Some(String::new())),
        entries,
    })
}

/// 对面的一层目录（`""` 是它共享了哪些盘）
pub async fn list_remote(disk: &DiskClient, path: &str) -> Result<PaneListing, String> {
    if path.is_empty() {
        let roots = match disk.call(DiskMsg::Roots { req: 0 }).await {
            Some(DiskMsg::RootsReply { roots, error, .. }) => match error {
                Some(e) => return Err(err(e)),
                None => roots,
            },
            _ => return Err("对方没有回答".into()),
        };
        let entries = roots
            .into_iter()
            .map(|r| PaneEntry {
                name: format!("{}（可用 {:.1} GB）", r.name, r.free as f64 / 1e9),
                path: r.name,
                dir: true,
                size: 0,
                mtime: 0,
            })
            .collect();
        return Ok(PaneListing {
            path: String::new(),
            parent: None,
            entries,
        });
    }
    let mut entries = Vec::new();
    loop {
        let msg = match disk
            .call(DiskMsg::List {
                req: 0,
                path: path.into(),
            })
            .await
        {
            Some(msg) => msg,
            None => return Err("对方没有回答".into()),
        };
        let DiskMsg::ListReply {
            entries: mut batch,
            more,
            error,
            ..
        } = msg
        else {
            return Err("对方答非所问".into());
        };
        if let Some(e) = error {
            return Err(err(e));
        }
        entries.append(&mut batch);
        if !more {
            break;
        }
    }
    let entries = entries
        .into_iter()
        .map(|e| PaneEntry {
            name: e.name.clone(),
            path: join(path, &e.name),
            dir: e.dir,
            size: e.size_bytes(),
            mtime: e.mtime,
        })
        .collect::<Vec<_>>();
    let mut entries = entries;
    sort(&mut entries);
    Ok(PaneListing {
        path: path.to_string(),
        parent: parent_of(path),
        entries,
    })
}

/// 目录优先、名字按不区分大小写排
fn sort(entries: &mut [PaneEntry]) {
    entries.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn parent_of(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) => Some(String::new()),
        Some(i) => Some(trimmed[..i].to_string()),
        None => Some(String::new()),
    }
}

// ───────────────────────────── 复制 ─────────────────────────────

/// 一个要传的文件：从哪、到哪
struct Job {
    name: String,
    from: String,
    to: String,
    size: u64,
}

/// 复制时的公共状态
struct Run {
    id: u32,
    paused: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    sink: Sink,
    done: u64,
    total: u64,
    last: Instant,
}

impl Run {
    fn report(&mut self, name: &str, state: &'static str, error: Option<String>) {
        (self.sink)(Progress {
            id: self.id,
            name: name.to_string(),
            done: self.done,
            total: self.total,
            state,
            error,
        });
        self.last = Instant::now();
    }

    /// 每块之后：取消了吗；暂停着就等
    async fn gate(&mut self, name: &str) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            return false;
        }
        if self.paused.load(Ordering::Relaxed) {
            self.report(name, "paused", None);
            while self.paused.load(Ordering::Relaxed) {
                if self.cancel.load(Ordering::Relaxed) {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            self.report(name, "running", None);
        }
        if self.last.elapsed() >= PROGRESS_EVERY {
            self.report(name, "running", None);
        }
        true
    }
}

/// 本机 → 对面：`sources` 是本机的文件/目录，`dest` 是对面的目录（`C:/Users/x` 这样）
pub fn upload(
    files: crate::files::Files,
    sources: Vec<String>,
    dest: String,
    id: u32,
    sink: Sink,
) -> Handle {
    let paused = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    let (p, c) = (paused.clone(), cancel.clone());
    tokio::spawn(async move {
        // 对面目录：`C:/Users/x` → `["C:", "Users", "x"]`（共享磁盘的写法）
        let dest_segs: Vec<String> = dest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let paths: Vec<PathBuf> = sources.iter().map(PathBuf::from).collect();
        let names: Vec<String> = sources
            .iter()
            .map(|s| {
                PathBuf::from(s)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| s.clone())
            })
            .collect();
        // 总量：本机的文件，算起来很快（目录展开成文件）
        let total = {
            let paths = paths.clone();
            tokio::task::spawn_blocking(move || paths.iter().map(|p| size_of(p)).sum::<u64>())
                .await
                .unwrap_or(0)
        };
        let report = |done: u64, state: &'static str, error: Option<String>| {
            (sink)(Progress {
                id,
                name: names.first().cloned().unwrap_or_default(),
                done,
                total,
                state,
                error,
            })
        };
        let local = crate::files::LocalFs::new(&paths);
        let Some(clip) = files.offer_pane(Arc::new(local), dest_segs) else {
            report(0, "failed", Some("这些文件读不了".into()));
            return;
        };
        report(0, "running", None);
        let mut held: Option<bool> = None;
        loop {
            if c.load(Ordering::Relaxed) {
                files.abort_serving(clip);
                report(files.served(clip).unwrap_or(0), "cancelled", None);
                return;
            }
            // 暂停：让正在发的那条停下来等（对面也不再往后取）
            let want = p.load(Ordering::Relaxed);
            if held != Some(want) {
                files.pause_serving(clip, want);
                held = Some(want);
                report(
                    files.served(clip).unwrap_or(0),
                    if want { "paused" } else { "running" },
                    None,
                );
            }
            let Some(done) = files.served(clip) else {
                // 公告被换掉了（又发了一批）：这一条就到这儿
                return;
            };
            report(done, if want { "paused" } else { "running" }, None);
            if !want && total > 0 && done >= total {
                report(done, "done", None);
                return;
            }
            tokio::time::sleep(PROGRESS_EVERY).await;
        }
    });
    Handle { id, paused, cancel }
}

/// 一个文件 / 一整个目录有多少字节（不跟随链接）
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|e| size_of(&e.path()))
        .sum()
}

/// 对面 → 本机
pub fn download(
    disk: DiskClient,
    sources: Vec<String>,
    dest: String,
    id: u32,
    sink: Sink,
) -> Handle {
    let paused = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    let (p, c) = (paused.clone(), cancel.clone());
    tokio::spawn(async move {
        let mut run = Run {
            id,
            paused: p,
            cancel: c,
            sink,
            done: 0,
            total: 0,
            last: Instant::now(),
        };
        let mut jobs = Vec::new();
        for src in &sources {
            let name = src.rsplit('/').next().unwrap_or(src).to_string();
            let to = PathBuf::from(&dest)
                .join(&name)
                .to_string_lossy()
                .into_owned();
            walk_remote(&disk, src, &to, &name, &mut jobs).await;
        }
        run.total = jobs.iter().map(|j| j.size).sum();
        run.report("", "running", None);
        for job in jobs {
            if !run.gate(&job.name).await {
                run.report(&job.name, "cancelled", None);
                return;
            }
            if let Err(e) = copy_down(&disk, &job, &mut run).await {
                run.report(&job.name, "failed", Some(e));
                return;
            }
        }
        run.report("", "done", None);
    });
    Handle { id, paused, cancel }
}

/// 本机的一个文件/目录展开成要传的文件
async fn walk_remote(disk: &DiskClient, src: &str, to: &str, name: &str, jobs: &mut Vec<Job>) {
    let mut queue: VecDeque<(String, String, String)> =
        VecDeque::from([(src.to_string(), to.to_string(), name.to_string())]);
    while let Some((from, to, name)) = queue.pop_front() {
        let msg = disk
            .call(DiskMsg::Stat {
                req: 0,
                path: from.clone(),
            })
            .await;
        let entry = match msg {
            Some(DiskMsg::StatReply { entry, .. }) => entry,
            _ => None,
        };
        let Some(e) = entry else { continue };
        if !e.dir {
            jobs.push(Job {
                name,
                from,
                to,
                size: e.size_bytes(),
            });
            continue;
        }
        let mut list = Vec::new();
        loop {
            let msg = disk
                .call(DiskMsg::List {
                    req: 0,
                    path: from.clone(),
                })
                .await;
            let Some(DiskMsg::ListReply {
                entries: mut batch,
                more,
                ..
            }) = msg
            else {
                break;
            };
            list.append(&mut batch);
            if !more {
                break;
            }
        }
        for e in list {
            queue.push_back((join(&from, &e.name), join(&to, &e.name), e.name));
        }
    }
}

/// 一个文件：本机读到对面（同时几块在路上）
async fn copy_down(disk: &DiskClient, job: &Job, run: &mut Run) -> Result<(), String> {
    if let Some(dir) = Path::new(&job.to).parent() {
        let _ = tokio::fs::create_dir_all(dir).await;
    }
    let open = disk
        .call(DiskMsg::Open {
            req: 0,
            path: job.from.clone(),
            write: false,
            create: false,
            dir: false,
            truncate: false,
        })
        .await;
    let id = match open {
        Some(DiskMsg::OpenReply { id, error, .. }) => match (id, error) {
            (Some(id), None) => id,
            (_, e) => return Err(err(e)),
        },
        _ => return Err("对面没有回答".into()),
    };
    use tokio::io::AsyncWriteExt;
    let mut out = tokio::fs::File::create(&job.to)
        .await
        .map_err(|e| format!("{e}"))?;
    let mut offset = 0u64;
    loop {
        if !run.gate(&job.name).await {
            let _ = disk.call(DiskMsg::Close { id });
            let _ = tokio::fs::remove_file(&job.to).await;
            return Ok(());
        }
        // 一次要几块，一起等
        let mut batch = Vec::with_capacity(DEPTH);
        for i in 0..DEPTH {
            batch.push(disk.call(DiskMsg::Read {
                req: 0,
                id,
                offset: offset + (i * CHUNK) as u64,
                len: CHUNK as u32,
            }));
        }
        let mut got = Vec::with_capacity(DEPTH);
        for f in batch {
            got.push(f.await);
        }
        let mut end = false;
        for reply in got {
            let data = match reply {
                Some(DiskMsg::ReadReply { data, error, .. }) if error.is_none() => data,
                other => {
                    let _ = disk.call(DiskMsg::Close { id });
                    return Err(format!("读不出来：{other:?}"));
                }
            };
            if data.is_empty() {
                end = true;
                break;
            }
            out.write_all(&data).await.map_err(|e| format!("{e}"))?;
            offset += data.len() as u64;
            run.done += data.len() as u64;
            if data.len() < CHUNK {
                end = true;
                break;
            }
        }
        if end {
            break;
        }
    }
    let _ = disk.call(DiskMsg::Close { id });
    Ok(())
}
