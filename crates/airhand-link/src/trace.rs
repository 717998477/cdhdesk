//! 问题定位用的流水日志（默认关掉，设了 `AIRHAND_TRACE=1` 才写）。
//!
//! 只给"传完文件画面就卡"这类说不清的现象用：把码率、排队、丢包报告、通道开关每秒记一行，
//! 两边各写一份，放一起就能看出是谁先变的。
//!
//! 文件：Windows 在 `%ProgramData%\Airhand\stream.log`，别的系统在 `/tmp/airhand-stream.log`，
//! 超过 8MB 就滚一份成 `.1`，不会无限长。

use std::io::Write;
use std::path::PathBuf;
use std::io::{BufRead, BufReader};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicBool = AtomicBool::new(false);
static INIT: AtomicBool = AtomicBool::new(false);
static LOCK: Mutex<()> = Mutex::new(());
static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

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

/// 已有日志的版本和当前进程不一样（或者没有版本头）：该滚走重开一份
fn stale(p: &PathBuf, version: &str) -> bool {
    let Ok(f) = std::fs::File::open(p) else {
        return false;
    };
    let mut first = String::new();
    let _ = BufReader::new(f).read_line(&mut first);
    let want = format!("# airhand {version} ");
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
    let version = env!("CARGO_PKG_VERSION");
    if !INIT.swap(true, Ordering::Relaxed) && stale(&p, version) {
        // 换版本以后旧日志滚成 .1，新日志从新版本的日志头开始，免得以为还在跑旧版
        let _ = std::fs::remove_file(p.with_extension("log.1"));
        let _ = std::fs::rename(&p, p.with_extension("log.1"));
    }
    if let Ok(meta) = std::fs::metadata(&p)
        && meta.len() > 8 * 1024 * 1024
    {
        let _ = std::fs::remove_file(p.with_extension("log.1"));
        let _ = std::fs::rename(&p, p.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        if f.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
            let head = format!(
                "# airhand {version} {} pid {} —— 左右两台各一份，看时间对齐\n",
                std::env::consts::OS,
                std::process::id()
            );
            let _ = f.write_all(head.as_bytes());
        }
        let _ = f.write_all(row.as_bytes());
    }
}