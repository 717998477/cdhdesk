//! 问题定位用的流水日志（默认开，设了 `AIRHAND_TRACE=0` 才关）。
//!
//! 只给"传完文件画面就卡"这类说不清的现象用：把码率、排队、丢包报告、通道开关记下来，
//! 两边各写一份，放一起就能看出是谁先变的。
//!
//! 文件：Windows 在 `%ProgramData%\Airhand\stream.log`，别的系统在 `/tmp/airhand-stream.log`。
//! 单文件超过 2 MB 就滚一份，最多留两份备份（`stream.log.1` / `.2`），总大小封顶约 6 MB；
//! 高频的统计行抽样到 5 秒一行，长时间挂着也不会一直变大。

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader};
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicBool = AtomicBool::new(false);
static INIT: AtomicBool = AtomicBool::new(false);
static LOCK: Mutex<()> = Mutex::new(());
static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
/// 每类高频日志上一次写出的时刻
static LAST: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const BACKUPS: usize = 2;
/// recv.log / disk.log 这类辅助日志的上限
pub const SMALL_LOG_BYTES: u64 = 512 * 1024;
pub const SMALL_LOG_BACKUPS: usize = 1;

fn path() -> Option<PathBuf> {
    if cfg!(windows) {
        let base = std::env::var("ProgramData").ok()?;
        Some(PathBuf::from(base).join("Airhand").join("stream.log"))
    } else {
        Some(PathBuf::from("/tmp/airhand-stream.log"))
    }
}

fn enabled() -> bool {
    if !SEEN.swap(true, Ordering::Relaxed) {
        // 默认打开（这一版就是抓问题的）：不想要就设 AIRHAND_TRACE=0
        let on = !std::env::var("AIRHAND_TRACE").is_ok_and(|v| v == "0");
        ON.store(on, Ordering::Relaxed);
    }
    ON.load(Ordering::Relaxed)
}

fn backup_path(p: &Path, i: usize) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(format!(".{i}"));
    PathBuf::from(s)
}

/// 把 `p` 滚成 `.1`，旧的 `.1` 变成 `.2`，依此类推。调用方需持有 [`LOCK`]。
fn rotate(p: &Path, backups: usize) {
    if backups == 0 {
        let _ = std::fs::remove_file(p);
        return;
    }
    let _ = std::fs::remove_file(backup_path(p, backups));
    for i in (1..backups).rev() {
        let from = backup_path(p, i);
        let to = backup_path(p, i + 1);
        if from.exists() {
            let _ = std::fs::rename(&from, &to);
        }
    }
    if p.exists() {
        let _ = std::fs::rename(p, backup_path(p, 1));
    }
}

/// 写一行到带大小上限的日志文件（recv.log / disk.log 等辅助日志用），超过上限自动轮转。
pub fn append_log(path: &Path, row: &str, max_bytes: u64, backups: usize) {
    let _g = LOCK.lock().unwrap();
    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() >= max_bytes
    {
        rotate(path, backups);
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(row.as_bytes());
    }
}

/// 高频统计行多久写一条（其余行原样写）
fn sample_every(kind: &str) -> Option<Duration> {
    match kind {
        "loss" | "hold" | "ctlw" | "report" | "sys" => Some(Duration::from_secs(5)),
        _ => None,
    }
}

/// 已有日志不是当前版本/当前进程写的：该滚走重开一份，避免进程重启后时间戳归零混在旧文件里
fn stale(p: &Path, version: &str, pid: u32) -> bool {
    let Ok(f) = std::fs::File::open(p) else {
        return false;
    };
    let mut first = String::new();
    let _ = BufReader::new(f).read_line(&mut first);
    let want = format!("# airhand {version} {} pid {pid} ", std::env::consts::OS);
    !first.starts_with(&want)
}

/// 记一行。`kind` 用来区分是哪一侧、哪一块（`video` / `rate` / `loss` / `lane` …）
pub fn line(kind: &str, msg: impl AsRef<str>) {
    if !enabled() {
        return;
    }
    let Some(p) = path() else {
        return;
    };
    let zero = START.get_or_init(std::time::Instant::now);
    let ms = zero.elapsed().as_millis();
    let row = format!("[{ms}ms] {kind}: {}\n", msg.as_ref());
    let _g = LOCK.lock();
    if let Some(every) = sample_every(kind) {
        let now = Instant::now();
        let mut last = LAST.lock().unwrap();
        if last.get(kind).is_some_and(|t| now.duration_since(*t) < every) {
            return;
        }
        last.insert(kind.to_owned(), now);
    }
    let version = env!("CARGO_PKG_VERSION");
    let pid = std::process::id();
    if !INIT.swap(true, Ordering::Relaxed) && stale(&p, version, pid) {
        // 换版本/进程重启以后旧日志滚成 .1，新日志从新的日志头开始，免得以为还在跑旧版或旧进程
        rotate(&p, BACKUPS);
    }
    if let Ok(meta) = std::fs::metadata(&p)
        && meta.len() > MAX_BYTES
    {
        rotate(&p, BACKUPS);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        if f.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
            let head = format!(
                "# airhand {version} {} pid {pid} —— 左右两台各一份，看时间对齐\n",
                std::env::consts::OS,
            );
            let _ = f.write_all(head.as_bytes());
        }
        let _ = f.write_all(row.as_bytes());
    }
}
