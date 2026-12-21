//! 编码管线（每个会话的每一路画面一个线程，见 `airhand_proto::session` 的"多屏"）：取最新帧 → 节流 → 在途控制 → 编码 → 发送。
//!
//! 低延迟的关键：
//! * 永远只编码**最新**的一帧，旧帧直接丢弃，不排队；
//! * 帧率按画面的时间戳节流（见 [`super::pace`]），处理花的时间不会累积成延迟；
//! * 在途（已发送未确认）字节受限，网络变慢时编码器等待而不是把数据堆进缓冲区；
//! * 码率按网络上的排队和带宽估计每帧调整（见 [`airhand_link::flow`]）；
//! * 每一帧参考哪一帧写进画面包头；控制端等不到帧时，编码器支持长期参考帧就从控制端有的那一帧恢复（参考帧失效），
//!   不支持就编关键帧（见 [`airhand_link::refs`]）。
//!
//! 画面停下来之后补画质：画面大面积变化（切换窗口、滚动）时，码率控制只能给这一帧分到大约一帧的码率，
//! 文字是糊的；采集只在画面变化时才有新帧，不补的话控制端就一直停在这一帧上。把最后一帧再编几次，
//! 编码器只需要补残差，几帧之内就接近原画（实测 VideoToolbox H.264、4 Mbps、2880×1800 缩到 1080p 的文字：
//! 42 dB → 58 dB，补的几帧一共约 40 KB）。编码器偶尔丢掉的帧（返回空）也靠这一步补发。

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use airhand_link::flow::Flow;
use airhand_link::host::{Outbox, SendError};
use airhand_link::refs::Plan;
use airhand_proto::media::{self, VideoHeader};
use airhand_proto::session::{Codec, HostMsg, Notice, QualitySettings};
use bytes::Bytes;
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::capture::{self, Frame};
use super::cursor::{Reported, SharedCursor};
use super::encoder::{Encoder, LtrControl};
use super::pace::Pacer;

/// 画面停下来之后，同一帧最多再编这么多次
const REFINE_FRAMES: u8 = 8;
/// 画面静止这么久之后才开始补：画面还在连续变化（打字、播放）时不和新画面抢编码器
const REFINE_AFTER: Duration = Duration::from_millis(200);
/// 补的这一帧不到这么大，说明已经没什么可补的了
const REFINE_DONE_BYTES: usize = 512;

pub struct Pipeline {
    ctrl: Arc<Ctrl>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Ctrl {
    settings: Mutex<QualitySettings>,
    settings_ver: AtomicU64,
    force_key: AtomicBool,
    /// 最近发出去的关键帧的序号（0：还没有）：控制端要的关键帧已经在路上了就不再编（见 [`Pipeline::request_keyframe`]）
    last_key: AtomicU32,
    stop: AtomicBool,
    flow: Arc<Flow>,
    /// 会话的光标（整个会话一份，几路画面谁报的算数见 [`SharedCursor`]）
    cursor: Arc<Mutex<SharedCursor>>,
}

/// 一路画面的编码管线要的东西
pub struct Config {
    /// 第几路画面（写进画面包头和编码器信息）
    pub stream: u8,
    /// 看哪个显示器
    pub display: capture::Source,
    /// 这一路的画质（短边上限已经和这一路按显示的大小要的取了较严的）
    pub settings: QualitySettings,
    /// 这一路画面的发送队列
    pub video: mpsc::Sender<Bytes>,
    /// 控制消息（编码器、采集失败和光标状态走控制通道，光标图像走大块通道：形状图像有几十 KB，不能挡控制消息）
    pub out: Outbox,
    /// 这一路的在途控制和码率（会话一开始就建好，换显示器时接着用）
    pub flow: Arc<Flow>,
    pub cursor: Arc<Mutex<SharedCursor>>,
}

impl Pipeline {
    pub fn start(config: Config) -> Self {
        debug_assert!(!config.settings.video_paused);
        let Config {
            stream,
            display,
            settings,
            video,
            out,
            flow,
            cursor,
        } = config;
        let ctrl = Arc::new(Ctrl {
            settings: Mutex::new(settings),
            settings_ver: AtomicU64::new(0),
            force_key: AtomicBool::new(true),
            last_key: AtomicU32::new(0),
            stop: AtomicBool::new(false),
            flow,
            cursor,
        });
        let c = ctrl.clone();
        let thread = std::thread::Builder::new()
            .name(format!("airhand-encoder-{stream}"))
            .spawn(move || run(c, stream, display, video, out))
            .expect("spawn encoder");
        Self {
            ctrl,
            thread: Some(thread),
        }
    }

    pub fn update_settings(&self, s: QualitySettings) {
        debug_assert!(!s.video_paused);
        *self.ctrl.settings.lock().unwrap() = s;
        self.ctrl.settings_ver.fetch_add(1, Ordering::Release);
    }

    /// 要一个关键帧。`after`：控制端收到的最后一帧：在那之后已经发过关键帧（还在路上）就不再编。
    /// 解码出错、换路缺了帧、界面切回来各自会要，一个往返里的几次请求只编一个；`None`：一定要编
    pub fn request_keyframe(&self, after: Option<u32>) {
        let sent = self.ctrl.last_key.load(Ordering::Acquire);
        if let Some(after) = after
            && sent != 0
            && sent.wrapping_sub(after) as i32 > 0
        {
            return;
        }
        self.ctrl.force_key.store(true, Ordering::Release);
    }

    /// Join off the async worker before replacing a pipeline: old encoded frames
    /// must not interleave with the new encoder's keyframe.
    pub async fn stop(mut self) {
        self.ctrl.stop.store(true, Ordering::Release);
        self.ctrl.flow.wake();
        if let Some(thread) = self.thread.take() {
            let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        }
    }

    /// 暂停或不再看这一路：先等编码线程退出（释放采集订阅），再清在途帧，
    /// 否则最后一帧可能在清空后才记账，触发确认超时。保留序号，恢复时新管线从关键帧开始。
    pub async fn suspend(slot: &mut Option<Self>) {
        if let Some(p) = slot.take() {
            let flow = p.ctrl.flow.clone();
            p.stop().await;
            flow.stopped();
        }
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.ctrl.stop.store(true, Ordering::Release);
        self.ctrl.flow.wake();
    }
}

// ───────────────────────────── 编码线程 ─────────────────────────────

fn send_cancellable(out: &mpsc::Sender<Bytes>, stop: &AtomicBool, mut bytes: Bytes) -> bool {
    loop {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        match out.try_send(bytes) {
            Ok(()) => return true,
            Err(mpsc::error::TrySendError::Closed(_)) => return false,
            Err(mpsc::error::TrySendError::Full(b)) => {
                bytes = b;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// 发一条控制消息；控制通道排满了（网络跟不上）就等着，直到管线被停下
fn send_msg_cancellable(out: &Outbox, stop: &AtomicBool, msg: &HostMsg) -> bool {
    let msg = Outbox::encode(msg);
    loop {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        match out.send_encoded(msg.clone()) {
            Ok(()) => return true,
            Err(SendError::Closed | SendError::TooLarge) => return false,
            Err(SendError::Full) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// 关掉编码器。卡住了的硬件编码器关掉时可能要等一会儿（这期间这一路画面停着）：太久的记一笔
fn drop_encoder(enc: &mut Option<Encoder>) {
    let started = Instant::now();
    *enc = None;
    let took = started.elapsed();
    if took > Duration::from_millis(500) {
        warn!(
            took_ms = took.as_millis() as u64,
            "closing the encoder took long"
        );
    }
}

/// 每秒一行的产出统计，专门抓"传完文件画面就卡"。
/// 一行里几个数按顺序看就知道帧卡在哪一段：`变化` 是采集那边给了新画面（=0 就是采集没出帧），
/// `编码` 是编码器真出了数据（=0 就是编码器在跳过），`等窗口/等字节` 是编码线程在等发送预算（被流控挡了）。
struct Stats {
    at: Instant,
    changed: u32,
    fresh: u32,
    encoded: u32,
    empty: u32,
    errors: u32,
    recover: u32,
    keys: u32,
    hold_window: u32,
    hold_room: u32,
    bytes: u64,
    busy_us: u64,
}

impl Stats {
    fn new() -> Self {
        Self {
            at: Instant::now(),
            changed: 0,
            fresh: 0,
            encoded: 0,
            empty: 0,
            errors: 0,
            recover: 0,
            keys: 0,
            hold_window: 0,
            hold_room: 0,
            bytes: 0,
            busy_us: 0,
        }
    }

    fn log(&mut self, stream: u8) {
        if self.at.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.at = Instant::now();
        airhand_link::trace::line(
            "pipe",
            format!(
                "第 {stream} 路｜采集给画面 {} 取到新帧 {} 编码出帧 {} 空帧 {} 错 {} 恢复 {} 关键 {}｜等窗口 {} 等字节 {}｜出 {} B 编码耗时 {} ms",
                self.changed,
                self.fresh,
                self.encoded,
                self.empty,
                self.errors,
                self.recover,
                self.keys,
                self.hold_window,
                self.hold_room,
                self.bytes,
                self.busy_us / 1000
            ),
        );
        self.changed = 0;
        self.fresh = 0;
        self.encoded = 0;
        self.empty = 0;
        self.errors = 0;
        self.recover = 0;
        self.keys = 0;
        self.hold_window = 0;
        self.hold_room = 0;
        self.bytes = 0;
        self.busy_us = 0;
    }
}

#[derive(Default)]
struct EncoderFailures {
    hardware: u32,
    gpu: u32,
    // NVENC 直接调用失败不代表系统硬件编码器不可用。仅停用这一路采集的 RIV GPU。
    riv_source: Option<u64>,
}

impl EncoderFailures {
    fn allow_gpu(&self, codec: Codec, source: Option<u64>) -> bool {
        self.gpu < 2 && !(codec == Codec::Riv && source.is_some() && source == self.riv_source)
    }

    /// 只调整本次重建使用的设置。RIV 的 GPU 失败后尝试内存路径，
    /// 视频软编也失败时用无损会话，不能强行切换到未声明的普通 H.264。
    fn failed(
        &mut self,
        settings: &mut QualitySettings,
        codec: Codec,
        hardware: bool,
        gpu_source: Option<u64>,
    ) {
        if let Some(source) = gpu_source {
            if codec == Codec::Riv {
                self.riv_source = Some(source);
            } else {
                self.gpu += 1;
            }
        } else if hardware {
            self.hardware += 1;
        } else if codec == Codec::Riv {
            settings.riv_video_mask = 0;
        } else if codec == Codec::AV1High {
            settings.codec = Codec::H264;
        }
    }
}

fn run(
    ctrl: Arc<Ctrl>,
    stream: u8,
    screen: capture::Source,
    video: mpsc::Sender<Bytes>,
    out: Outbox,
) {
    capture::raise_priority();
    // 先读版本，避免恢复时紧跟着的画质更新落在读设置和读版本之间而被漏掉。
    let mut ver = ctrl.settings_ver.load(Ordering::Acquire);
    let mut settings = *ctrl.settings.lock().unwrap();
    // 控制端的游戏模式要光标画进画面：读带光标的那一路（见 capture 的"带光标的画面"）
    let mut draw = settings.draw_cursor;
    let mut sub = screen.subscribe(settings.fps, settings.max_short, draw);
    let mut enc: Option<Encoder> = None;
    // 硬件编码器连续失败时改用软件编码；GPU 零拷贝连续失败时硬件编码器改用内存里的画面
    let mut failures = EncoderFailures::default();
    let (mut frame_seq, mut cursor_seq, mut shape_seq) = (0u64, 0u64, 0u64);
    // 光标有变化还没发出去（大块通道的队列满了）：下一轮再发最新的
    let mut cursor_pending = false;
    let mut last_frame: Option<Arc<Frame>> = None;
    let mut pacer = Pacer::new(settings.fps);
    // 码率估计属于会话（换显示器重建管线时接着用），画质设置里的码率是上限
    ctrl.flow
        .set_target(settings.bitrate_kbps, settings.adaptive);
    let mut reported_error: Option<String> = None;
    let mut stats = Stats::new();
    // 软件编码（OpenH264）线程数：配置里是全局设置（config.toml 的 software_threads，0 自动），
    // 在控制台里改了以后最多一秒生效；改了只重建软件编码器
    let mut sw_threads = crate::config::settings_now().software_threads;
    let mut sw_checked = Instant::now();
    // 补画质：还要补几次、最早什么时候补
    let mut refine_left = 0u8;
    let mut refine_due = Instant::now();
    info!(
        stream,
        screen = sub.index(),
        ?settings,
        "encoding pipeline started"
    );

    // 控制通道的队列满了（网络跟不上）就等着，直到管线被停下
    let send = |msg: &HostMsg| send_msg_cancellable(&out, &ctrl.stop, msg);
    let notice = |n: Notice| send(&HostMsg::Notice(Some(n)));

    while !ctrl.stop.load(Ordering::Acquire) {
        if sw_checked.elapsed() >= Duration::from_secs(1) {
            sw_checked = Instant::now();
            let t = crate::config::settings_now().software_threads;
            if t != sw_threads {
                sw_threads = t;
                if let Some(f) = &last_frame
                    && enc.as_ref().is_some_and(|e| !e.compatible(f, &settings, sw_threads))
                {
                    ctrl.force_key.store(true, Ordering::Release);
                }
            }
        }
        let v = ctrl.settings_ver.load(Ordering::Acquire);
        if v != ver {
            ver = v;
            let prev_short = settings.max_short;
            settings = *ctrl.settings.lock().unwrap();
            if settings.codec != Codec::Riv {
                failures.riv_source = None;
            }
            // 只有 macOS 在采集时缩放，其余平台改分辨率不用换采集
            let resized = cfg!(target_os = "macos") && settings.max_short != prev_short;
            if resized || settings.draw_cursor != draw {
                // 换一路采集：旧的画面不再用，等新的一路的第一帧（采集一开始就会给）；光标状态重新发。
                // 只是要不要光标变了：画面只差一个光标，接着编增量帧，不用关键帧
                info!(
                    max_short = settings.max_short,
                    draw = settings.draw_cursor,
                    "switching the capture"
                );
                if resized {
                    ctrl.force_key.store(true, Ordering::Release);
                }
                draw = settings.draw_cursor;
                sub = screen.subscribe(settings.fps, settings.max_short, draw);
                (frame_seq, cursor_seq, shape_seq) = (0, 0, 0);
                last_frame = None;
                refine_left = 0;
            }
            sub.set_fps(settings.fps);
            pacer.set_fps(settings.fps);
            ctrl.flow
                .set_target(settings.bitrate_kbps, settings.adaptive);
            if let Some(e) = &mut enc {
                e.set_bitrate(ctrl.flow.bitrate_kbps());
                // 需要重建编码器（例如换了编码格式）：用上一帧马上重建，画面静止时也立即生效，
                // 控制端也能马上收到新的 HostMsg::Encoder（界面上显示的是实际在用的格式）
                if let Some(f) = &last_frame
                    && !e.compatible(f, &settings, sw_threads)
                {
                    ctrl.force_key.store(true, Ordering::Release);
                }
            }
            info!(?settings, "quality settings updated");
        }

        let wait = if refine_left > 0 {
            refine_due
                .saturating_duration_since(Instant::now())
                .clamp(Duration::from_millis(1), Duration::from_millis(40))
        } else {
            Duration::from_millis(40)
        };
        let slot = sub.slot();
        let (fs, cs) = slot.wait_change(frame_seq, cursor_seq, wait, draw);
        // 在这里记上一秒的产出（下面有 continue 的分支，放在循环末尾会漏掉静止的时候）
        stats.log(stream);
        if fs > frame_seq {
            stats.changed += 1;
        }

        // 光标变化：可见性和形状引用走控制通道（只留最新值）；控制端还没有的形状（动画光标第一次转到的帧）
        // 先把图像排进大块通道，和剪贴板共用：队列满了不等，下一轮再发最新形状（见 CursorCache）。
        // 同时看好几个显示器时只听光标所在的那一路（见 SharedCursor）
        if cs > cursor_seq {
            cursor_seq = cs;
            cursor_pending = true;
        }
        if cursor_pending {
            let c = slot.cursor();
            let shape = match &c.shape {
                Some(s) if c.shape_seq > shape_seq => Some(s.as_ref()),
                _ => None,
            };
            let reported =
                ctrl.cursor
                    .lock()
                    .unwrap()
                    .report(stream, c.here, &out, c.visibility, shape);
            match reported {
                Ok(Reported::Sent) => {
                    shape_seq = c.shape_seq;
                    cursor_pending = false;
                }
                // 不归这一路管：之后归它管的时候形状要重发一遍（别的一路可能换过形状）
                Ok(Reported::Ignored) => {
                    shape_seq = 0;
                    cursor_pending = false;
                }
                Err(e) => {
                    // 没发出去的图像由 CursorCache 忘掉；可见性已经独立发送。
                    if matches!(e, SendError::Closed | SendError::TooLarge) {
                        break;
                    }
                }
            }
        }

        let force = ctrl.force_key.load(Ordering::Acquire);
        if fs <= frame_seq {
            if let Some(err) = slot.error()
                && reported_error.as_ref() != Some(&err)
            {
                if !notice(Notice::CaptureFailed {
                    detail: err.clone(),
                }) {
                    break;
                }
                reported_error = Some(err);
            }
            // 画面静止但控制端需要关键帧（例如解码器重置）、等不到帧了要恢复，或者该补画质了：重新编码上一帧
            let refine = refine_left > 0 && Instant::now() >= refine_due;
            let recover = ctrl.flow.recovering();
            if recover {
                stats.recover += 1;
            }
            if !((force || refine || recover) && last_frame.is_some()) {
                continue;
            }
        } else if reported_error.take().is_some() {
            // 报告过采集失败，现在又有新画面了：让控制端撤下提示
            if !notice(Notice::CaptureRecovered) {
                break;
            }
        }

        // 帧率节流：按画面的时间戳排时间线（见 pace），不按上一帧编完的时刻
        let wait = pacer.wait(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        // 在途控制：网络跟不上时在这里等待（期间新的画面会覆盖旧画面，不会排队）
        while !ctrl
            .flow
            .wait_window(settings.fps, &ctrl.stop, Duration::from_millis(50))
        {
            if ctrl.stop.load(Ordering::Acquire) {
                return;
            }
            stats.hold_window += 1;
        }
        // 取等待期间到达的最新一帧；没有的话重新编码上一帧（关键帧、补画质）
        let (frame, fresh) = match slot.try_newer(frame_seq, draw) {
            Some((s, f)) => {
                frame_seq = s;
                stats.fresh += 1;
                (f, true)
            }
            None => match &last_frame {
                Some(f) => (f.clone(), false),
                None => continue,
            },
        };
        let started = Instant::now();
        pacer.done(if fresh { frame.captured } else { started });

        let mut force = ctrl.force_key.swap(false, Ordering::AcqRel);
        if !enc
            .as_ref()
            .is_some_and(|e| e.compatible(&frame, &settings, sw_threads))
        {
            // 重建编码器必然带来一帧关键帧，控制端要重排解码器——短促的"闪一下"常来自这里。
            // 把每次重建的原因写清楚，才能和闪屏时刻对上。
            let (nw, nh) = crate::host::encoder::target_size(
                frame.width,
                frame.height,
                settings.max_short,
            );
            let why = match enc.as_ref() {
                Some(e) => e.rebuild_reason(&frame, &settings, sw_threads),
                None => "首次创建".to_string(),
            };
            airhand_link::trace::line(
                "enc",
                format!("重建编码器：{why}｜新编码 {nw}x{nh} {}fps", settings.fps),
            );
            drop_encoder(&mut enc);
            match Encoder::new(
                &frame,
                &settings,
                ctrl.flow.bitrate_kbps(),
                failures.hardware < 3,
                failures.allow_gpu(settings.codec, frame.gpu.as_ref().map(|g| g.source())),
                sw_threads,
            ) {
                Ok(e) => {
                    let mut info = e.info().clone();
                    info.stream = stream;
                    if !send(&HostMsg::Encoder(info)) {
                        break;
                    }
                    enc = Some(e);
                    force = true;
                }
                Err(e) => {
                    warn!("can't create the encoder: {e:#}");
                    ctrl.force_key.store(true, Ordering::Release);
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
        }
        let e = enc.as_mut().unwrap();
        // 不自适应时就是画质设置里的码率；编码器自己会跳过没变的
        e.set_bitrate(ctrl.flow.bitrate_kbps());
        // 参考帧：控制端等不到帧时从它有的长期参考帧恢复（做不到就编关键帧），平时隔一阵标一个长期参考帧
        let plan = ctrl.flow.plan(e.ltr_slots());
        force |= plan.key;
        let plan = if force {
            Plan {
                key: true,
                ..Plan::default()
            }
        } else {
            if plan.mark.is_some() || plan.recover.is_some() {
                e.set_ltr(LtrControl {
                    mark: plan.mark,
                    recover: plan.recover,
                });
            }
            plan
        };

        // 新画面、关键帧之后从头开始补；补的帧本身只减次数
        if fresh || force {
            // RIV 只试一次无损回填，失败时保留视频，不反复提交相同的画面。
            refine_left = if e.info().codec == Codec::Riv {
                1
            } else {
                REFINE_FRAMES
            };
            refine_due = started + REFINE_AFTER;
        } else {
            refine_left = refine_left.saturating_sub(1);
            if !e.request_refinement() {
                refine_left = 0;
                continue;
            }
        }
        if force {
            stats.keys += 1;
        }
        let t0 = Instant::now();
        let encoded = e.encode(&frame, force);
        stats.busy_us += t0.elapsed().as_micros() as u64;
        match encoded {
            Ok(Some(ef)) => {
                stats.encoded += 1;
                if ctrl.stop.load(Ordering::Acquire) {
                    break;
                }
                let size = media::HEADER_LEN + ef.data.len();
                if size > media::MAX_VIDEO_PACKET {
                    notice(Notice::CaptureFailed {
                        detail: "encoded frame exceeds the video budget".into(),
                    });
                    break;
                }
                while !ctrl
                    .flow
                    .wait_room(size, &ctrl.stop, Duration::from_millis(50))
                {
                    if ctrl.stop.load(Ordering::Acquire) {
                        return;
                    }
                    stats.hold_room += 1;
                }
                stats.bytes += size as u64;
                let (seq, reference) = ctrl.flow.sent_frame(size, ef.key, plan, ef.ltr);
                if ef.key {
                    ctrl.last_key.store(seq, Ordering::Release);
                }
                let info = e.info();
                let len = ef.data.len();
                if !fresh && !force && len < REFINE_DONE_BYTES {
                    refine_left = 0;
                }
                let header = VideoHeader {
                    seq,
                    stream,
                    key: ef.key,
                    codec: info.codec,
                    width: info.width as u16,
                    height: info.height as u16,
                    // 重新编码的上一帧就是现在的画面（画面一直没变），采集时间记为现在：
                    // 控制端按采集时间做音画同步，用旧的时间会以为这一帧严重滞后，让声音跟着多等
                    capture_us: super::clock::us(if fresh { frame.captured } else { started }),
                    reference,
                };
                let packet = Bytes::from(media::frame(&header.encode(), &[&ef.data]));
                if !send_cancellable(&video, &ctrl.stop, packet) {
                    ctrl.flow.discard(seq);
                    break;
                }
            }
            Ok(None) => {
                stats.empty += 1;
                if force {
                    ctrl.force_key.store(true, Ordering::Release);
                }
            }
            Err(err) => {
                stats.errors += 1;
                warn!(
                    gpu = e.uses_gpu(),
                    "encoding failed, recreating the encoder: {err:#}"
                );
                failures.failed(
                    &mut settings,
                    e.info().codec,
                    e.info().hardware,
                    frame
                        .gpu
                        .as_ref()
                        .filter(|_| e.uses_gpu())
                        .map(|g| g.source()),
                );
                drop_encoder(&mut enc);
                ctrl.force_key.store(true, Ordering::Release);
            }
        }
        last_frame = Some(frame);
    }
    info!(stream, screen = sub.index(), "encoding pipeline stopped");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riv_gpu_failure_only_disables_the_failed_source() {
        let mut failures = EncoderFailures::default();
        let mut settings = QualitySettings {
            codec: Codec::Riv,
            riv_video_mask: riv_hybrid::VideoSet::ALL.bits(),
            ..Default::default()
        };
        failures.failed(&mut settings, Codec::Riv, true, Some(12));
        assert_eq!(settings.riv_video_mask, riv_hybrid::VideoSet::ALL.bits());
        assert!(!failures.allow_gpu(Codec::Riv, Some(12)));
        assert!(failures.allow_gpu(Codec::Riv, Some(13)));
        assert!(failures.allow_gpu(Codec::AV1, Some(12)));
        failures.failed(&mut settings, Codec::Riv, false, None);
        assert_eq!((settings.codec, settings.riv_video_mask), (Codec::Riv, 0));
        assert_eq!((failures.hardware, failures.gpu), (0, 0));
    }

    #[test]
    fn stopping_encoder_interrupts_a_full_output_queue() {
        let (tx, _rx) = mpsc::channel(1);
        tx.try_send(Bytes::from_static(b"old")).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread =
            std::thread::spawn(move || send_cancellable(&tx, &flag, Bytes::from_static(b"new")));
        stop.store(true, Ordering::Release);
        assert!(!thread.join().unwrap());
    }

    /// 控制通道排满了：编码线程等着，直到有空位或者管线被停下；写任务不在了就不等了
    #[test]
    fn control_messages_wait_for_room_or_stop() {
        use airhand_link::host::queue;
        use airhand_proto::session::Notice;
        let (out, mut control, _bulk) = queue::channel();
        let n = HostMsg::Notice(Some(Notice::NoDisplays));
        while out.send(&n).is_ok() {}
        let stop = Arc::new(AtomicBool::new(false));
        let (o, s) = (out.clone(), stop.clone());
        let waiting = std::thread::spawn(move || send_msg_cancellable(&o, &s, &n));
        std::thread::sleep(Duration::from_millis(30));
        assert!(!waiting.is_finished());
        // 写任务发走了一条：放进去了
        assert!(control.try_recv().is_some());
        assert!(waiting.join().unwrap());

        let n = HostMsg::Notice(Some(Notice::NoDisplays));
        let (o, s) = (out.clone(), stop.clone());
        let waiting = std::thread::spawn(move || send_msg_cancellable(&o, &s, &n));
        std::thread::sleep(Duration::from_millis(30));
        stop.store(true, Ordering::Release);
        assert!(!waiting.join().unwrap());

        drop(control);
        stop.store(false, Ordering::Release);
        assert!(!send_msg_cancellable(&out, &stop, &HostMsg::Notice(None)));
    }
}
