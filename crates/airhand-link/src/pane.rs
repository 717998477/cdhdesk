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

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use airhand_proto::disk::DiskMsg;
use airhand_proto::files::FileKind;
use serde::Serialize;

use crate::controller::disk::DiskClient;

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
        note(&format!("双栏：第 {} 个复制 → 收到暂停", self.id));
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
        note(&format!("双栏：第 {} 个复制 → 收到继续", self.id));
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        // 暂停着也能取消：放开开关，让任务醒过来看到取消
        self.paused.store(false, Ordering::Relaxed);
        note(&format!("双栏：第 {} 个复制 → 收到取消", self.id));
    }
}

/// 记一行到 `%ProgramData%\Airhand\recv.log`：双栏的暂停/取消点了到底有没有到后端，看这个
pub(crate) fn note(msg: &str) {
    use std::io::Write;
    let dir = std::env::var_os("ProgramData")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("Airhand");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("recv.log"))
    {
        let _ = writeln!(f, "{msg}");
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
        // 目标停在盘符列表（根上）：对面没有"根目录"这个东西可放，别发出去让两边干等
        if dest_segs.is_empty() {
            (sink)(Progress {
                id,
                name: String::new(),
                done: 0,
                total: 0,
                state: "failed",
                error: Some("目标在盘符列表上：先进一个文件夹再传".into()),
            });
            return;
        }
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
        note(&format!(
            "双栏：第 {id} 个复制 → 已公告 {} 项 / {} 字节，等对面来取",
            names.len(),
            total
        ));
        report(0, "running", None);
        let mut held: Option<bool> = None;
        // 上一次看到的已发字节：公告被顶掉时用它收尾（见下面 served() 为空的处理）
        let mut last = 0u64;
        // 对面一张嘴都没动过就说明它没接（版本太老、路径不合规矩）：等这么久就报失败
        let mut idle = 0u32;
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
                if want {
                    note(&format!("双栏：第 {id} 个复制 → 发的一边已经停下"));
                }
                held = Some(want);
                report(
                    files.served(clip).unwrap_or(0),
                    if want { "paused" } else { "running" },
                    None,
                );
            }
            let Some(done) = files.served(clip) else {
                // 公告没了：又发了一批把它顶掉，或者对面已经取完、发的一边收尾了。
                // 不能不出声地 return（界面会一直停在 0%），按已经发出去的字节收尾
                if last > 0 || total == 0 {
                    report(last, "done", None);
                } else {
                    report(
                        0,
                        "failed",
                        Some("对面没有接收这个文件（对面可能不让写，或者版本太老）".into()),
                    );
                }
                return;
            };
            last = done;
            report(done, if want { "paused" } else { "running" }, None);
            if done == 0 && !want {
                idle += 1;
                if idle * PROGRESS_EVERY.as_millis() as u32 > 20_000 {
                    files.abort_serving(clip);
                    report(
                        0,
                        "failed",
                        Some("对面一直没有开始接收（版本太老，或者那边不让写）".into()),
                    );
                    return;
                }
            } else {
                idle = 0;
            }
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

/// 对面 → 本机：`sources` 是对面的文件/目录（`C:/Users/x` 这样），`dest` 是本机的目录。
///
/// 和上传走同一条路：请对面把这几项公告过来（编号带 [`airhand_proto::files::PANE_CLIP`]），本机按自己的速度取，
/// 一块一块在文件通道上收。读共享磁盘那种一块一问一答在这儿也一样慢，所以也换成这条。
pub fn download(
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
        let report = |done: u64, total: u64, state: &'static str, error: Option<String>| {
            (sink)(Progress {
                id,
                name: String::new(),
                done,
                total,
                state,
                error,
            })
        };
        // 对面路径 → 路径段（`C:/Users/x` → `["C:", "Users", "x"]`）
        let paths: Vec<Vec<String>> = sources
            .iter()
            .map(|s| {
                s.split('/')
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|p| !p.is_empty())
            .collect();
        if dest.split('/').all(|s| s.is_empty()) {
            report(
                0,
                0,
                "failed",
                Some("本机这边停在盘符列表：先进一个文件夹再收".into()),
            );
            return;
        }
        if !files.peer_pane_ask() {
            report(
                0,
                0,
                "failed",
                Some("对面的版本太老（0.5.1 及以前），升级后才能用文件通道下载".into()),
            );
            return;
        }
        if paths.is_empty() {
            report(0, 0, "failed", Some("没有要下载的东西".into()));
            return;
        }
        let clip = airhand_proto::files::PANE_CLIP | (id & !airhand_proto::files::PANE_CLIP);
        files.ask(clip, paths);
        // 等对面的公告（最多十秒：对面可能正在建目录树）
        let mut offer = None;
        for _ in 0..200 {
            if c.load(Ordering::Relaxed) {
                report(0, 0, "cancelled", None);
                return;
            }
            if let Some(o) = files.pane_offer(clip) {
                offer = Some(o);
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let Some(offer) = offer else {
            report(0, 0, "failed", Some("对面没有把这个目录给我".into()));
            return;
        };
        let base = PathBuf::from(&dest);
        // 先把清单摸一遍：总量出来，进度条才对得上
        let mut jobs: Vec<(Vec<String>, u64, Option<u64>, PathBuf)> = Vec::new();
        for item in offer.items().to_vec() {
            let target = base.join(&item.path[0]);
            match item.kind {
                FileKind::File => jobs.push((item.path.clone(), item.size, item.mtime, target)),
                FileKind::Dir => {
                    let listed = match offer.list(&item.path, true).await {
                        Ok(l) => l,
                        Err(e) => {
                            report(0, 0, "failed", Some(err(&e)));
                            return;
                        }
                    };
                    for e in listed {
                        if e.kind != FileKind::File {
                            continue;
                        }
                        let target = e.path.iter().fold(target.clone(), |p, s| p.join(s));
                        jobs.push((e.path.clone(), e.size, e.mtime, target));
                    }
                }
                _ => {}
            }
        }
        let total: u64 = jobs.iter().map(|j| j.1).sum();
        let mut done = 0u64;
        for (path, size, mtime, target) in jobs {
            if let Some(dir) = target.parent() {
                let _ = tokio::fs::create_dir_all(dir).await;
            }
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let part = target.with_file_name(format!("{name}.airhand-part"));
            let mut file = offer.open(path, size, mtime);
            let mut out = match tokio::fs::File::create(&part).await {
                Ok(f) => f,
                Err(e) => {
                    report(done, total, "failed", Some(e.to_string()));
                    return;
                }
            };
            let mut buf = vec![0u8; 1024 * 1024];
            loop {
                // 暂停：不读了，额度也就不往后推，对面自己会停
                while p.load(Ordering::Relaxed) {
                    if c.load(Ordering::Relaxed) {
                        break;
                    }
                    report(done, total, "paused", None);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                if c.load(Ordering::Relaxed) {
                    let _ = tokio::fs::remove_file(&part).await;
                    report(done, total, "cancelled", None);
                    return;
                }
                match file.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        use tokio::io::AsyncWriteExt;
                        if let Err(e) = out.write_all(&buf[..n]).await {
                            let _ = tokio::fs::remove_file(&part).await;
                            report(done, total, "failed", Some(e.to_string()));
                            return;
                        }
                        done += n as u64;
                        report(done, total, "running", None);
                    }
                    Err(e) => {
                        let _ = tokio::fs::remove_file(&part).await;
                        report(done, total, "failed", Some(err(&e)));
                        return;
                    }
                }
            }
            use tokio::io::AsyncWriteExt;
            let _ = out.flush().await;
            drop(out);
            if let Err(e) = tokio::fs::rename(&part, &target).await {
                report(done, total, "failed", Some(e.to_string()));
                return;
            }
        }
        report(done, total, "done", None);
    });
    Handle { id, paused, cancel }
}
