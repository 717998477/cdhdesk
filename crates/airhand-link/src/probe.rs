//! 输入链路逐跳计数（0.6.23 定位"发完文件之后输入事件半路消失"用）。
//!
//! 控制端（`ctlw:` 行）记：命令队列排进/取走/丢弃了多少、写任务等队列多久、往 QUIC 写一帧用多久。
//! 被控端（`input:` 行尾部）记：合并层从 QUIC 读到多少帧、交给会话多少帧、还压着多少帧，
//! 以及会话请求信箱还剩几个槽位（`0` 说明会话主循环堵住了没在取）。
//!
//! 全部是 `Relaxed` 的计数器：只用来在日志里读数，不参与任何逻辑。

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// 排进控制端命令队列的消息数
pub static CTL_QUEUED: AtomicU64 = AtomicU64::new(0);
/// 排进之后控制端命令队列里一共排着多少条（最后一次排入时的快照）
pub static CTL_QUEUE_LEN: AtomicU64 = AtomicU64::new(0);
/// 控制端命令队列里丢掉的输入消息数（过时、队列满）
pub static CTL_DROPPED: AtomicU64 = AtomicU64::new(0);
/// 丢掉的那些消息里一共有多少个输入事件
pub static CTL_DROPPED_EVENTS: AtomicU64 = AtomicU64::new(0);
/// 控制端写任务从队列取走的帧数、字节数
pub static CTL_TAKEN: AtomicU64 = AtomicU64::new(0);
pub static CTL_TAKEN_BYTES: AtomicU64 = AtomicU64::new(0);
/// 控制端写任务等下一帧等了多久（毫秒）
pub static CTL_WAIT_MS: AtomicU64 = AtomicU64::new(0);
/// 控制端界面相邻两次「给输入」之间最长的间隔（毫秒）：区分"每分钟都有、零零散散"还是"一成串挤在一起"
pub static CTL_SEND_GAP_MAX: AtomicU64 = AtomicU64::new(0);
/// 控制端界面最近一次「给输入」的时刻（`now_ms`）
pub static CTL_LAST_SEND_MS: AtomicU64 = AtomicU64::new(0);
/// 写任务取走时，这一帧（连同和它合并的那批）已经在队列里排了多久（毫秒，取最大值）
pub static CTL_OLDEST_MAX: AtomicU64 = AtomicU64::new(0);
/// 输入命令自从控制台主线程发出（`at`），到进了控制端命令队列，最久隔了多久（毫秒）
pub static CTL_MAIN_AGE_MAX: AtomicU64 = AtomicU64::new(0);
/// 输入命令自从控制台 Worker 交给 WebSocket（`wat`），到进了控制端命令队列，最久隔了多久（毫秒）
pub static CTL_WORKER_AGE_MAX: AtomicU64 = AtomicU64::new(0);
/// 0.6.25 发现：拖动时 30 条 pointermove 在同一瞬间成批到达（每条到控制端只要 1 ms）——
/// 界面主线程 / 浏览器派发被卡住了。下面这些是界面主线程（JS）自己量的数，随输入命令捎上来：
/// 相邻两次 requestAnimationFrame 回调的最长间隔（毫秒）
pub static CTL_UI_RAF_MAX: AtomicU64 = AtomicU64::new(0);
/// 主线程 100 ms 定时器最长迟到多久（毫秒）
pub static CTL_UI_TLAG_MAX: AtomicU64 = AtomicU64::new(0);
/// PerformanceObserver longtask 里最长的一个任务（毫秒）
pub static CTL_UI_LONG_MAX: AtomicU64 = AtomicU64::new(0);
/// JS 这边相邻两次 pointermove 处理之间最长的间隔（毫秒）
pub static CTL_PTR_GAP_MAX: AtomicU64 = AtomicU64::new(0);
/// 页面处于 hidden 状态的次数（visibilitychange 变隐藏 / 当时就是隐藏）
pub static CTL_UI_HIDDEN: AtomicU64 = AtomicU64::new(0);
/// 界面线程（Tauri/WebView2 的消息循环线程，Rust 这边）被堵住的时间：每 100 ms 丢一个闭包过去，
/// 从丢出到真正执行的间隔（毫秒，取最大值）
pub static CTL_UI_LAG_MAX: AtomicU64 = AtomicU64::new(0);

/// 控制台界面主线程随输入命令捎上来的几个数（见 [`CTL_UI_RAF_MAX`] 等）
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub struct UiProbe {
    #[serde(default)]
    pub raf: u64,
    #[serde(default)]
    pub tlag: u64,
    #[serde(default)]
    pub long: u64,
    #[serde(default)]
    pub pgap: u64,
    #[serde(default)]
    pub hid: u64,
}

/// 记下界面主线程捎上来的数（都是"自上次报告以来"的最大值 / 次数）
pub fn note_ui_probe(p: Option<UiProbe>) {
    let Some(p) = p else { return };
    if p.raf < 600_000 {
        CTL_UI_RAF_MAX.fetch_max(p.raf, Relaxed);
    }
    if p.tlag < 600_000 {
        CTL_UI_TLAG_MAX.fetch_max(p.tlag, Relaxed);
    }
    if p.long < 600_000 {
        CTL_UI_LONG_MAX.fetch_max(p.long, Relaxed);
    }
    if p.pgap < 600_000 {
        CTL_PTR_GAP_MAX.fetch_max(p.pgap, Relaxed);
    }
    if p.hid > 0 {
        CTL_UI_HIDDEN.fetch_add(p.hid, Relaxed);
    }
}

/// Unix 毫秒时间戳（跨线程 / 跨 Rust 任务量延迟用）
pub fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
/// `write_lane` 往 QUIC 写帧：帧数、字节数、总毫秒、单帧最长毫秒
pub static WR_FRAMES: AtomicU64 = AtomicU64::new(0);
pub static WR_BYTES: AtomicU64 = AtomicU64::new(0);
pub static WR_MS: AtomicU64 = AtomicU64::new(0);
pub static WR_MAX_MS: AtomicU64 = AtomicU64::new(0);
/// 被控端合并层：从 QUIC 读到的帧数（其中直连来的）、交给会话的帧数、还压着等着前面的帧的
pub static RX_READ: AtomicU64 = AtomicU64::new(0);
pub static RX_READ_DIRECT: AtomicU64 = AtomicU64::new(0);
pub static RX_DELIVERED: AtomicU64 = AtomicU64::new(0);
pub static RX_HELD: AtomicU64 = AtomicU64::new(0);

fn take(a: &AtomicU64) -> u64 {
    a.swap(0, Relaxed)
}

/// 界面发来的时刻（Unix 毫秒）到现在的间隔：两条各记一个最大值（见 [`CtlTick`]）
pub fn note_input_times(at: Option<u64>, wat: Option<u64>) {
    let now = unix_ms();
    if let Some(at) = at
        && now >= at
        && now - at < 60_000
    {
        CTL_MAIN_AGE_MAX.fetch_max(now - at, Relaxed);
    }
    if let Some(wat) = wat
        && now >= wat
        && now - wat < 60_000
    {
        CTL_WORKER_AGE_MAX.fetch_max(now - wat, Relaxed);
    }
}

/// 本进程启动以来的毫秒数（只用来量探针读数）
pub fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// 取出并清零一串计数器（一个 `ctlw:` 行用）
pub struct CtlTick {
    pub queued: u64,
    pub queue_len: u64,
    pub dropped: u64,
    pub dropped_events: u64,
    pub taken: u64,
    pub taken_bytes: u64,
    pub wait_ms: u64,
    pub send_gap_max: u64,
    pub oldest_max: u64,
    pub main_age_max: u64,
    pub worker_age_max: u64,
    pub ui_raf_max: u64,
    pub ui_tlag_max: u64,
    pub ui_long_max: u64,
    pub ptr_gap_max: u64,
    pub ui_hidden: u64,
    pub ui_lag_max: u64,
    pub wr_frames: u64,
    pub wr_bytes: u64,
    pub wr_ms: u64,
    pub wr_max_ms: u64,
}

impl CtlTick {
    pub fn take() -> Self {
        Self {
            queued: take(&CTL_QUEUED),
            queue_len: CTL_QUEUE_LEN.load(Relaxed),
            dropped: take(&CTL_DROPPED),
            dropped_events: take(&CTL_DROPPED_EVENTS),
            taken: take(&CTL_TAKEN),
            taken_bytes: take(&CTL_TAKEN_BYTES),
            wait_ms: take(&CTL_WAIT_MS),
            send_gap_max: take(&CTL_SEND_GAP_MAX),
            oldest_max: take(&CTL_OLDEST_MAX),
            main_age_max: take(&CTL_MAIN_AGE_MAX),
            worker_age_max: take(&CTL_WORKER_AGE_MAX),
            ui_raf_max: take(&CTL_UI_RAF_MAX),
            ui_tlag_max: take(&CTL_UI_TLAG_MAX),
            ui_long_max: take(&CTL_UI_LONG_MAX),
            ptr_gap_max: take(&CTL_PTR_GAP_MAX),
            ui_hidden: take(&CTL_UI_HIDDEN),
            ui_lag_max: take(&CTL_UI_LAG_MAX),
            wr_frames: take(&WR_FRAMES),
            wr_bytes: take(&WR_BYTES),
            wr_ms: take(&WR_MS),
            wr_max_ms: WR_MAX_MS.swap(0, Relaxed),
        }
    }
}

/// 取出并清零被控端合并层的计数器
pub struct RxTick {
    pub read: u64,
    pub read_direct: u64,
    pub delivered: u64,
    pub held: u64,
    pub wr_frames: u64,
    pub wr_bytes: u64,
    pub wr_ms: u64,
    pub wr_max_ms: u64,
}

impl RxTick {
    pub fn take() -> Self {
        Self {
            read: take(&RX_READ),
            read_direct: take(&RX_READ_DIRECT),
            delivered: take(&RX_DELIVERED),
            held: RX_HELD.load(Relaxed),
            wr_frames: take(&WR_FRAMES),
            wr_bytes: take(&WR_BYTES),
            wr_ms: take(&WR_MS),
            wr_max_ms: WR_MAX_MS.swap(0, Relaxed),
        }
    }

    /// 附在被控端 `input:` 行后面的一段
    pub fn suffix(&self) -> String {
        format!(
            "｜合并层读到 {} 帧（直连 {}）交到会话 {} 帧，还压着 {}｜本端控制写出 {} 帧（{} 字节，写用时 {} ms，最长 {} ms）",
            self.read,
            self.read_direct,
            self.delivered,
            self.held,
            self.wr_frames,
            self.wr_bytes,
            self.wr_ms,
            self.wr_max_ms
        )
    }
}