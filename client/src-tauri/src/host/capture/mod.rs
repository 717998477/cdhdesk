//! 屏幕采集：每个显示器一个采集线程，多个会话共享（引用计数，最后一个订阅者离开时停止）。
//!
//! # 画面放在哪里
//!
//! * **GPU 上**（[`GpuFrame`]）：Windows 的桌面复制把画面复制进自己的纹理，macOS 的 ScreenCaptureKit 直接按编码尺寸
//!   输出 NV12。硬件编码器直接用（见 `encoder` 的"GPU 零拷贝"），画面不离开显卡；
//! * **内存里**：Linux 的 BGRA，以及 GPU 上的画面第一次要用像素时读回来的（CPU 缩放、软件编码，
//!   见 [`Frame::pixels`]）。读回的结果留在这一帧里，几个会话共用。
//!
//! # 带光标的画面
//!
//! 采集到的画面里没有光标（控制端用本地光标显示它，见 `airhand_proto::session` 的"鼠标"）。控制端在游戏模式时要
//! 被控端把光标画进画面里（`QualitySettings::draw_cursor`），所以一路采集出两种画面（[`FrameSlot`] 里各存最新的一帧）：
//!
//! * 原始的：一直有；
//! * 带光标的：有订阅者要（[`subscribe`] 的 `draw`）才有，光标单独移动、换了形状也出新的一帧（只是把光标重新画在
//!   最新的原始画面上）。光标隐藏着、不在这块显示器上时和原始的是同一帧。
//!
//! Windows、X11 自己画（[`overlay`]）。macOS 由系统画（ScreenCaptureKit 的 `showsCursor`），一路采集只能有一种：
//! 要不要光标也算进"同一种画面"里，各开一路。Wayland 由合成器画，两种订阅读同一帧。

#[cfg(windows)]
mod dxgi;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
pub(crate) mod window;
// macOS 由系统画光标，用不到；Linux 只用彩色的（黑白、带掩码的是 Windows 的格式）
#[cfg_attr(not(windows), allow(dead_code))]
mod overlay;
#[cfg(target_os = "macos")]
mod sck;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod wlr;
#[cfg(target_os = "linux")]
mod x11;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use airhand_proto::session::{CursorShape, CursorVisibility, DisplayInfo};
use anyhow::{Result, anyhow};
use tracing::{info, warn};

use super::pace::Pacer;

#[cfg(windows)]
pub use dxgi::{D3dSource, GpuFrame, ignore_gpu_preference};
#[cfg(windows)]
pub(crate) use dxgi::{Rotation, adapter_luid, create_device, hardware_adapters};
#[cfg(target_os = "macos")]
pub use sck::GpuFrame;

/// 这个平台的画面不放在 GPU 上
#[cfg(not(any(windows, target_os = "macos")))]
#[derive(Clone)]
pub enum GpuFrame {}

#[cfg(not(any(windows, target_os = "macos")))]
impl GpuFrame {
    pub fn source(&self) -> u64 {
        match *self {}
    }

    fn read_pixels(&self, _: &mut [u8]) -> Result<()> {
        match *self {}
    }
}

/// 独立采集源的编号（0 留给普通显示器）。GPU 画面用它区分设备（[`GpuFrame::source`]），
/// Wayland 用它区分不同的门户授权。
#[cfg_attr(
    not(any(windows, target_os = "macos", target_os = "linux")),
    allow(dead_code)
)]
pub(crate) fn next_source() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// 一帧画面，宽高是用户看到的方向（见 [`GpuFrame`] 和模块说明）。
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub captured: Instant,
    /// GPU 上的画面；`None` 时画面在 `pixels` 里
    pub gpu: Option<GpuFrame>,
    /// 紧密排列的 BGRA（stride = width * 4）
    pixels: OnceLock<Vec<u8>>,
    /// 读回用的缓冲（帧缓冲池复用上一次的），读回期间一直锁着：同一帧只读回一次
    spare: Mutex<Vec<u8>>,
}

impl Frame {
    /// 内存里的画面（`data`：紧密排列的 BGRA）
    pub fn from_pixels(width: u32, height: u32, data: Vec<u8>, captured: Instant) -> Self {
        assert_eq!(data.len(), width as usize * height as usize * 4);
        Self {
            width,
            height,
            captured,
            gpu: None,
            pixels: OnceLock::from(data),
            spare: Mutex::default(),
        }
    }

    fn empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            captured: Instant::now(),
            gpu: None,
            pixels: OnceLock::new(),
            spare: Mutex::default(),
        }
    }

    fn len(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// 同一幅画面、但没有读回过（基准测试用：每帧都是新画面时的读回开销）
    #[doc(hidden)]
    pub fn uncached(&self) -> Self {
        let mut f = Self::empty(self.width, self.height);
        f.captured = self.captured;
        f.gpu = self.gpu.clone();
        if f.gpu.is_none()
            && let Some(p) = self.pixels.get()
        {
            let _ = f.pixels.set(p.clone());
        }
        f
    }

    /// 紧密排列的 BGRA。GPU 上的画面第一次调用时读回来（Windows 要等显卡复制完，4K 约几毫秒），之后直接用
    pub fn pixels(&self) -> Result<&[u8]> {
        if let Some(p) = self.pixels.get() {
            return Ok(p);
        }
        let gpu = self
            .gpu
            .as_ref()
            .ok_or_else(|| anyhow!("the frame has no pixels"))?;
        let mut spare = self.spare.lock().unwrap();
        // 别的会话可能刚读回过
        if let Some(p) = self.pixels.get() {
            return Ok(p);
        }
        let mut buf = std::mem::take(&mut *spare);
        buf.resize(self.len(), 0);
        if let Err(e) = gpu.read_pixels(&mut buf) {
            *spare = buf;
            return Err(e.context("reading the frame back from the GPU"));
        }
        Ok(self.pixels.get_or_init(|| buf))
    }

    /// 填写内存里的画面（采集器刚从帧缓冲池取出这一帧时用）
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        let len = self.len();
        if self.pixels.get().is_none() {
            let buf = std::mem::take(self.spare.get_mut().unwrap());
            let _ = self.pixels.set(buf);
        }
        let p = self.pixels.get_mut().expect("just set");
        p.resize(len, 0);
        p
    }
}

/// WGC 在画面静止时也可能按显示刷新率反复给同一幅图。保留上一帧并做精确像素比较：
/// 重复帧不发布给编码管线，但仍由 `CaptureUpdate::activity` 告诉看门狗采集器是活的。
/// 软件编码本来就要读回这些像素，这里同时填充了 `Frame` 的缓存，不会多读回一次。
#[derive(Default)]
pub struct FrameDedup {
    previous: Option<Arc<Frame>>,
}

impl FrameDedup {
    pub fn filter(&mut self, frame: Option<Arc<Frame>>) -> Result<Option<Arc<Frame>>> {
        let Some(frame) = frame else {
            return Ok(None);
        };
        if let Some(previous) = &self.previous
            && (previous.width, previous.height) == (frame.width, frame.height)
            && previous.pixels()? == frame.pixels()?
        {
            return Ok(None);
        }
        self.previous = Some(frame.clone());
        Ok(Some(frame))
    }
}

/// NV12（BT.709 有限范围）→ 紧密排列的 BGRA（`out`）。`y`、`uv` 是两个平面，每行分别 `y_stride`、`uv_stride` 字节；
/// `scratch` 暂存每行有填充的 UV 平面（yuvutils 0.8 的 NV12 转换只接受紧密排列的 UV，见 `encoder/vt.rs`）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn nv12_to_bgra(
    (w, h): (u32, u32),
    (y, y_stride): (&[u8], usize),
    (uv, uv_stride): (&[u8], usize),
    scratch: &mut Vec<u8>,
    out: &mut [u8],
) -> Result<()> {
    use yuvutils_rs::{YuvBiPlanarImage, YuvConversionMode, YuvRange, YuvStandardMatrix};
    let (uv_row, uv_h) = ((w as usize).div_ceil(2) * 2, (h as usize).div_ceil(2));
    if w == 0
        || h == 0
        || y_stride < w as usize
        || y.len() < y_stride * (h as usize - 1) + w as usize
        || uv_stride < uv_row
        || uv.len() < uv_stride * (uv_h - 1) + uv_row
    {
        anyhow::bail!("unexpected NV12 layout");
    }
    let uv = if uv_stride == uv_row {
        &uv[..uv_row * uv_h]
    } else {
        scratch.clear();
        for row in uv.chunks(uv_stride).take(uv_h) {
            scratch.extend_from_slice(&row[..uv_row]);
        }
        scratch.as_slice()
    };
    let img = YuvBiPlanarImage {
        y_plane: y,
        y_stride: y_stride as u32,
        uv_plane: uv,
        uv_stride: uv_row as u32,
        width: w,
        height: h,
    };
    yuvutils_rs::yuv_nv12_to_bgra(
        &img,
        out,
        w * 4,
        YuvRange::Limited,
        YuvStandardMatrix::Bt709,
        YuvConversionMode::Balanced,
    )
    .map_err(|e| anyhow!("color conversion failed: {e:?}"))
}

/// 帧缓冲池：避免每帧分配/清零数 MB 内存，GPU 上的纹理也一样复用。
#[derive(Default)]
pub struct FramePool {
    frames: Vec<Arc<Frame>>,
}

impl FramePool {
    const MAX: usize = 6;

    /// 取出一个当前没有被任何人引用的帧（返回的 Arc 是唯一引用，可 `get_mut`），里面没有画面。
    /// 能接着用的 GPU 资源（`reuse` 返回 true 的）留着，优先挑这样的；其余的释放掉。
    pub fn checkout_with(
        &mut self,
        width: u32,
        height: u32,
        reuse: impl Fn(&GpuFrame) -> bool,
    ) -> Arc<Frame> {
        let free = |f: &Arc<Frame>| Arc::strong_count(f) == 1 && Arc::weak_count(f) == 0;
        // 取到唯一的 Frame 后还要复查纹理租约：RIV 的参考图不一定持有外层 Arc<Frame>。
        #[cfg(all(windows, target_arch = "x86_64"))]
        let reuse = |g: &GpuFrame| !g.leased() && reuse(g);
        let reusable = |f: &Arc<Frame>| f.gpu.as_ref().is_some_and(&reuse);
        let found = self
            .frames
            .iter()
            .position(|f| free(f) && reusable(f))
            .or_else(|| self.frames.iter().position(free));
        let Some(i) = found else {
            return Arc::new(Frame::empty(width, height));
        };
        let mut f = self.frames.swap_remove(i);
        let m = Arc::get_mut(&mut f).expect("unique");
        m.width = width;
        m.height = height;
        m.captured = Instant::now();
        if m.gpu.as_ref().is_some_and(|g| !reuse(g)) {
            m.gpu = None;
        }
        if let Some(p) = m.pixels.take() {
            *m.spare.get_mut().unwrap() = p;
        }
        f
    }

    /// 取出一个内存里的帧（画面用 [`Frame::pixels_mut`] 填写）
    pub fn checkout(&mut self, width: u32, height: u32) -> Arc<Frame> {
        self.checkout_with(width, height, |_| false)
    }

    pub fn keep(&mut self, f: &Arc<Frame>) {
        if self.frames.len() < Self::MAX {
            self.frames.push(f.clone());
        }
    }
}

/// 采集器一次产出的更新。
#[derive(Default)]
pub struct CaptureUpdate {
    /// 采集器确实交出了一帧（内容可能和上一帧相同而被去重）：只给采集看门狗用，不触发编码
    pub activity: bool,
    /// 新的原始画面
    pub frame: Option<Arc<Frame>>,
    /// 新的带光标的画面（见模块说明）：只在要的时候有
    pub drawn: Option<Arc<Frame>>,
    /// 光标可见性（变没变都可以给，没变不算变化）
    pub cursor_visibility: Option<CursorVisibility>,
    /// 光标在不在这块显示器上（见 [`CursorSnapshot::here`]；不给就是没变）
    pub cursor_here: Option<bool>,
    /// 光标形状变化
    pub cursor_shape: Option<CursorShape>,
}

/// 光标的最新状态（带版本号，编码线程据此判断是否需要通知控制端）。
#[derive(Clone)]
pub struct CursorSnapshot {
    /// 任意变化都会递增
    pub seq: u64,
    /// 形状变化时递增
    pub shape_seq: u64,
    pub visibility: CursorVisibility,
    /// 光标在这块显示器上（或者看不出来在哪里：隐藏了、这个平台只有一个全局的光标状态）。在别的显示器上时
    /// 这块显示器报的可见性、形状不算数：同时看好几个显示器时只听光标所在的那一块（见 `super::cursor`）
    pub here: bool,
    pub shape: Option<Arc<CursorShape>>,
}

/// 最新帧槽位：采集线程写入，编码线程按需等待"比某序号更新"的帧。
pub struct FrameSlot {
    state: Mutex<SlotState>,
    cv: Condvar,
}

struct SlotState {
    seq: u64,
    frame: Option<Arc<Frame>>,
    /// 带光标的画面（见模块说明）：各自的序号
    drawn_seq: u64,
    drawn: Option<Arc<Frame>>,
    error: Option<String>,
    cursor: CursorSnapshot,
}

impl FrameSlot {
    fn new() -> Self {
        Self {
            state: Mutex::new(SlotState {
                seq: 0,
                frame: None,
                drawn_seq: 0,
                drawn: None,
                error: None,
                cursor: CursorSnapshot {
                    seq: 0,
                    shape_seq: 0,
                    visibility: CursorVisibility::Hidden,
                    here: true,
                    shape: None,
                },
            }),
            cv: Condvar::new(),
        }
    }

    fn publish(&self, u: CaptureUpdate) {
        let mut st = self.state.lock().unwrap();
        if let Some(f) = u.frame {
            st.seq += 1;
            st.frame = Some(f);
            st.error = None;
        }
        if let Some(f) = u.drawn {
            st.drawn_seq += 1;
            st.drawn = Some(f);
            st.error = None;
        }
        let mut cursor_changed = false;
        if let Some(v) = u.cursor_visibility
            && v != st.cursor.visibility
        {
            st.cursor.visibility = v;
            cursor_changed = true;
        }
        if let Some(here) = u.cursor_here
            && here != st.cursor.here
        {
            st.cursor.here = here;
            cursor_changed = true;
        }
        if let Some(shape) = u.cursor_shape
            && st.cursor.shape.as_deref() != Some(&shape)
        {
            st.cursor.shape = Some(Arc::new(shape));
            st.cursor.shape_seq += 1;
            cursor_changed = true;
        }
        if cursor_changed {
            st.cursor.seq += 1;
        }
        self.cv.notify_all();
    }

    /// 当前光标状态。
    pub fn cursor(&self) -> CursorSnapshot {
        self.state.lock().unwrap().cursor.clone()
    }

    /// 等待新帧或光标变化，返回 (帧序号, 光标序号)。超时也会返回。`drawn`：看带光标的那一路画面（见模块说明），
    /// 帧序号也是那一路的
    pub fn wait_change(
        &self,
        frame_after: u64,
        cursor_after: u64,
        timeout: Duration,
        drawn: bool,
    ) -> (u64, u64) {
        let st = self.state.lock().unwrap();
        let (st, _) = self
            .cv
            .wait_timeout_while(st, timeout, |s| {
                s.seq_of(drawn) <= frame_after && s.cursor.seq <= cursor_after
            })
            .unwrap();
        (st.seq_of(drawn), st.cursor.seq)
    }

    /// 没有订阅者要带光标的画面了：最后一帧不留着，之后再要时不会先拿到过时的画面
    fn clear_drawn(&self) {
        self.state.lock().unwrap().drawn = None;
    }

    fn set_error(&self, e: Option<String>) {
        self.state.lock().unwrap().error = e;
    }

    /// 最近一次打开采集失败的原因（见 [`wire_detail`]），成功打开后清空。
    pub fn error(&self) -> Option<String> {
        self.state.lock().unwrap().error.clone()
    }

    /// 非阻塞地取最新帧（如果比 `after` 新）。`drawn`：带光标的那一路（见 [`FrameSlot::wait_change`]）
    pub fn try_newer(&self, after: u64, drawn: bool) -> Option<(u64, Arc<Frame>)> {
        let st = self.state.lock().unwrap();
        let seq = st.seq_of(drawn);
        if seq > after {
            let f = if drawn { &st.drawn } else { &st.frame };
            f.clone().map(|f| (seq, f))
        } else {
            None
        }
    }
}

impl SlotState {
    /// 这一路最新的一帧的序号。带光标的那一路没人要了被清掉（见 [`FrameSlot::clear_drawn`]）之后是 0：
    /// 再要的时候等新的一帧，不会以为有新帧却拿不到
    fn seq_of(&self, drawn: bool) -> u64 {
        match drawn {
            true if self.drawn.is_some() => self.drawn_seq,
            true => 0,
            false => self.seq,
        }
    }
}

trait Capturer {
    /// 获取下一次更新；超时（画面无变化）时返回空更新。出错时调用方会重建采集器。
    ///
    /// `draw`：有订阅者要带光标的画面（见模块说明）。要的时候除了原始画面，还要在光标移动、换形状、原始画面变了的时候
    /// 给出新的带光标的画面；刚开始要（之前不要）时马上用最新的原始画面给一帧，不等画面变化。
    /// 不要了以后再要，也要马上给一帧
    fn next(
        &mut self,
        timeout: Duration,
        pool: &mut FramePool,
        draw: bool,
    ) -> anyhow::Result<CaptureUpdate>;

    /// 订阅者期望的最高帧率变化。由系统按帧率推送画面的采集器（macOS）据此调整，其余忽略。
    fn set_fps(&mut self, _fps: u8) {}

    /// 实际是否由 WGC 交付画面。WGC 打开失败后 `open` 会退回 DXGI，调用方不能只看 prefer_wgc。
    #[cfg(windows)]
    fn is_wgc(&self) -> bool {
        false
    }
}

/// 系统显示器，或这次门户授权选中的屏幕。不能在不同授权之间复用采集或缓存的最后一帧。
#[derive(Clone)]
pub(super) enum Source {
    Display(u8),
    #[cfg(windows)]
    Window(Arc<window::Target>),
    #[cfg(target_os = "linux")]
    Wayland(super::wayland::Share, u8),
}

/// 哪个显示器、采集时的短边上限、系统画不画光标（后两项只影响 macOS）、门户会话编号。
type Key = (u8, u16, bool, u64);

/// 一个订阅者要什么
#[derive(Clone, Copy)]
struct Want {
    fps: u8,
    /// 要带光标的画面
    draw: bool,
}

struct CaptureShared {
    key: Key,
    slot: FrameSlot,
    stop: AtomicBool,
    subs: Mutex<HashMap<u64, Want>>,
}

impl CaptureShared {
    fn max_fps(&self) -> u8 {
        self.subs
            .lock()
            .unwrap()
            .values()
            .map(|w| w.fps)
            .max()
            .unwrap_or(30)
            .max(1)
    }

    /// 有订阅者要带光标的画面
    fn wants_drawn(&self) -> bool {
        self.subs.lock().unwrap().values().any(|w| w.draw)
    }
}

/// 对某个显示器采集的订阅，Drop 时自动退订。
pub struct Subscription {
    shared: Arc<CaptureShared>,
    id: u64,
}

impl Subscription {
    pub(super) fn index(&self) -> u8 {
        self.shared.key.0
    }

    pub fn slot(&self) -> &FrameSlot {
        &self.shared.slot
    }

    pub fn set_fps(&self, fps: u8) {
        if let Some(w) = self.shared.subs.lock().unwrap().get_mut(&self.id) {
            w.fps = fps;
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // 先拿 hub 锁，保证与 subscribe 的"复用判断"互斥
        let mut hub = HUB.lock().unwrap();
        let mut subs = self.shared.subs.lock().unwrap();
        subs.remove(&self.id);
        if subs.is_empty() {
            self.shared.stop.store(true, Ordering::Release);
            hub.remove(&self.shared.key);
        }
    }
}

type Hub = HashMap<Key, Weak<CaptureShared>>;
static HUB: LazyLock<Mutex<Hub>> = LazyLock::new(Default::default);
static NEXT_SUB: AtomicU64 = AtomicU64::new(1);

/// 订阅显示器画面。若该显示器已在按同样的方式采集则直接复用。
/// `max_short`：macOS 让系统按这个短边上限直接交付 NV12；其余平台由编码器缩放。
/// `draw`：要带光标的画面（见模块说明，读的时候给 [`FrameSlot::wait_change`] 和 [`FrameSlot::try_newer`] 也带上它）
pub fn subscribe(index: u8, fps: u8, max_short: u16, draw: bool) -> Subscription {
    Source::Display(index).subscribe(fps, max_short, draw)
}

impl Source {
    fn key(&self, max_short: u16, draw: bool) -> Key {
        match self {
            Self::Display(i) if cfg!(target_os = "macos") => (*i, max_short, draw, 0),
            Self::Display(i) => (*i, 0, false, 0),
            #[cfg(windows)]
            Self::Window(target) => (0, 0, false, target.source),
            #[cfg(target_os = "linux")]
            Self::Wayland(super::wayland::Share::Portal(s), i) => (*i, 0, false, s.id),
            #[cfg(target_os = "linux")]
            Self::Wayland(super::wayland::Share::Wlr(s), i) => (*i, 0, false, s.id),
        }
    }

    fn open(
        &self,
        fps: u8,
        max_short: u16,
        draw: bool,
        prefer_gdi: bool,
        prefer_wgc: bool,
        avoid_dxgi: bool,
    ) -> Result<Box<dyn Capturer>> {
        match self {
            Self::Display(i) => open(*i, fps, max_short, draw, prefer_gdi, prefer_wgc, avoid_dxgi),
            #[cfg(windows)]
            Self::Window(target) => window::open(target.clone()),
            #[cfg(target_os = "linux")]
            Self::Wayland(super::wayland::Share::Portal(session), i) => {
                Ok(Box::new(wayland::PipeWireCapturer::open(session, *i)?))
            }
            #[cfg(target_os = "linux")]
            Self::Wayland(super::wayland::Share::Wlr(desktop), i) => {
                Ok(Box::new(wlr::Capture::open(desktop, *i)?))
            }
        }
    }

    pub(super) fn subscribe(&self, fps: u8, max_short: u16, draw: bool) -> Subscription {
        let key = self.key(max_short, draw);
        let index = key.0;
        let want = Want { fps, draw };
        let mut hub = HUB.lock().unwrap();
        let id = NEXT_SUB.fetch_add(1, Ordering::Relaxed);
        if let Some(shared) = hub.get(&key).and_then(Weak::upgrade)
            && !shared.stop.load(Ordering::Acquire)
        {
            shared.subs.lock().unwrap().insert(id, want);
            return Subscription { shared, id };
        }
        let shared = Arc::new(CaptureShared {
            key,
            slot: FrameSlot::new(),
            stop: AtomicBool::new(false),
            subs: Mutex::new(HashMap::from([(id, want)])),
        });
        hub.insert(key, Arc::downgrade(&shared));
        let thread_shared = shared.clone();
        let source = self.clone();
        std::thread::Builder::new()
            .name(format!("airhand-capture-{index}"))
            .spawn(move || capture_loop(thread_shared, source))
            .expect("spawn capture thread");
        Subscription { shared, id }
    }
}

/// 连续打开失败这么多次（每次间隔 250 ms）才算采集失败
const REPORT_AFTER: u32 = 4;

/// 采集失败是不是因为桌面复制被系统/别的程序收回（显示器切换、别的远控抢占了 Desktop Duplication）
#[cfg(windows)]
fn is_access_lost(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<windows::core::Error>()
            .is_some_and(|w| w.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_ACCESS_LOST)
    })
}

fn capture_loop(shared: Arc<CaptureShared>, source: Source) {
    let (index, max_short, system_cursor, _) = shared.key;
    info!(screen = index, max_short, system_cursor, "capture started");
    raise_priority();
    // 采集线程整体使用物理像素坐标
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut pool = FramePool::default();
    let mut cap: Option<Box<dyn Capturer>> = None;
    let mut failures = 0u32;
    let mut fps = shared.max_fps();
    let mut pacer = Pacer::new(fps);
    // 登录界面/锁屏（安全桌面）用 GDI 截图，登录进去之后再换回桌面复制。桌面一换（登录、注销、锁屏、UAC）
    // 就重新挑一次采集器；桌面复制连着几秒一帧都不给（无头虚拟机、登录界面上没有合成）也退到 GDI
    #[cfg(windows)]
    let mut secure = crate::host::desktop::input_is_secure();
    #[cfg(windows)]
    let mut prefer_gdi = false;
    /// 桌面复制停住时先试 Windows 图形采集（WGC）：它不依赖 DWM 合成队列，无头虚拟机上也能出画面
    #[cfg(windows)]
    let mut prefer_wgc = false;
    /// 这台机器已经尝试过 WGC、但实际只能回退 DXGI：本次采集中不再反复激活 WGC。
    #[cfg(windows)]
    let mut wgc_unavailable = false;
    /// 别的远控工具会定时占用桌面复制（每 5 秒给我们一次 ACCESS_LOST）：连续几次就永久避开 DXGI 桌面复制，
    /// 否则每次重开都要重建编码器、客户端每 5 秒黑/闪一下。
    #[cfg(windows)]
    let mut avoid_dxgi = false;
    /// 最近 30 秒里桌面复制报 ACCESS_LOST 的时刻
    #[cfg(windows)]
    let mut access_lost_at: Vec<Instant> = Vec::new();
    /// 是否软件显示驱动。这个驱动上反复换采集器已经证明无效，只会重开闪屏。
    #[cfg(windows)]
    let mut basic_render = false;
    /// 退回截屏的时刻：截屏只是保底，过一阵要再试一次桌面复制（画面静止几秒就退成截屏的话，
    /// 一直用截屏会一直慢——每 15ms 全屏截一次再逐像素比，帧率和 CPU 都差得多）
    #[cfg(windows)]
    let mut gdi_since: Option<Instant> = None;
    // 每秒一行：采集线程到底给了多少帧、这一秒在用什么方式采（排查"传完文件画面只剩几帧"）
    let mut stat_at = Instant::now();
    let mut stat_new = 0u32;
    let mut stat_none = 0u32;
    #[cfg(windows)]
    let mut stat_active = 0u32;
    /// 连续多少秒一个新画面都没有（用于"合成停滞时重开桌面复制"）
    #[cfg(windows)]
    let mut starved = 0u32;
    /// 刚因为合成停滞重开过：下一次连续停滞时改走 GDI 截图（有帧总比没帧强），
    /// 之后照原来的一分钟重试桌面复制
    #[cfg(windows)]
    let mut restarted = false;
    /// 上一次叫醒显示器的时刻（一整秒没有新画面时定时叫醒：熄屏/显示器关了电源时桌面复制只剩超时，
    /// GDI 复核也是静止的黑屏，上面那段不会叫）
    #[cfg(windows)]
    let mut wake_at: Option<Instant> = None;
    /// 被控机整机 / 本程序 / dwm 的 CPU 占用（每 2 秒一行 `sys:`，见 [`crate::host::vitals`]）
    #[cfg(windows)]
    let mut vitals = crate::host::vitals::Vitals::new();
    while !shared.stop.load(Ordering::Acquire) {
        #[cfg(windows)]
        if index == 0
            && let Some(line) = vitals.every(Duration::from_secs(2))
        {
            airhand_link::trace::line("sys", line);
        }
        if stat_at.elapsed() >= Duration::from_secs(1) {
            // 桌面复制一整秒一个新画面都没给：合成停了。AcquireNextFrame 这时只会一直超时，
            // 不报错，所以原来的"出错才重开"永远轮不到，只能断开重连。这里主动重开一次，
            // 先让线程回到输入桌面（会话被切走时旧句柄绑在旧桌面上），再重建复制句柄。
            #[cfg(windows)]
            {
                // 只有这一秒一个新画面都没有才算停滞。静止桌面上桌面复制等不到变化时本来就会反复超时，
                // 但每秒仍有两三帧新画面（光标/时钟/合成刷新），把超时也算进去会在正常远控桌面时
                // 每两秒误判一次停滞，反复叫醒显示器、重开采集/回退 WGC，导致电脑屏幕连闪好几下。
                let wgc_alive = prefer_wgc && stat_active > 0;
                if !basic_render && !wgc_alive && stat_new == 0 && !prefer_gdi {
                    starved += 1;
                } else {
                    starved = 0;
                }
                if starved == 2 {
                    // 用同一路 GDI 比较相隔 150 ms 的两张截图，避免跨采集器的固定像素差异造成误判。
                    let changed = if index == 0 {
                        match gdi::screen_changing(index) {
                            Ok(changed) => changed,
                            Err(e) => {
                                airhand_link::trace::line(
                                    "cap",
                                    format!("第 {index} 路 停滞复核失败，保持当前采集：{e:#}"),
                                );
                                false
                            }
                        }
                    } else {
                        true
                    };
                    if !changed {
                        starved = 0;
                        restarted = false;
                    } else {
                        // 先当作"显示器被关了/合成进入省电"叫醒一次，再重开句柄；
                        // 不行再退 GDI。复核通过才重开，静止桌面不会闪屏或掉到低速采集。
                        crate::host::power::wake_display();
                        airhand_link::trace::line(
                            "cap",
                            "确认画面有更新但采集没交付：先叫醒显示器",
                        );
                        if restarted && !prefer_wgc && !wgc_unavailable {
                            airhand_link::trace::line(
                                "cap",
                                "重开后仍漏掉画面更新：改用 Windows 图形采集（不依赖合成）",
                            );
                            prefer_wgc = true;
                            restarted = false;
                        } else if restarted {
                            airhand_link::trace::line(
                                "cap",
                                "当前采集方式仍漏掉画面更新：改用 GDI 截图，先保证有画面",
                            );
                            prefer_gdi = true;
                            gdi_since = Some(Instant::now());
                            restarted = false;
                        } else {
                            airhand_link::trace::line(
                                "cap",
                                "桌面复制漏掉画面更新，重开（跟随输入桌面 + 重建句柄）",
                            );
                            restarted = true;
                        }
                        starved = 0;
                        cap = None;
                        pool = FramePool::default();
                    }
                }
                // 息屏（显示器关了电源、显示器被拔掉）时桌面复制只剩取帧超时，GDI 复核也只是静止的黑画面，
                // 上面那段的"画面有更新才叫醒"永远不成立，于是一直黑屏，直到别的远控软件点亮显示器。
                // 连着一整秒一个新画面都没有就定时叫醒显示器：第一次马上叫，之后 30 秒一次（不刷日志）。
                if matches!(source, Source::Display(_)) && stat_new == 0 {
                    let due = wake_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
                    if due {
                        wake_at = Some(Instant::now());
                        crate::host::power::wake_display();
                        airhand_link::trace::line(
                            "cap",
                            format!("第 {index} 路 一整秒没有新画面：叫醒显示器（如已亮着则是桌面静止）"),
                        );
                    }
                } else {
                    wake_at = None;
                }
            }
            #[cfg(windows)]
            let mode = if prefer_gdi {
                "GDI 截图"
            } else if prefer_wgc {
                "图形采集"
            } else {
                "自动"
            };
            #[cfg(not(windows))]
            let mode = "系统采集";
            airhand_link::trace::line(
                "cap",
                format!(
                    "第 {index} 路 采集出帧 {stat_new} 无变化 {stat_none} 帧率上限 {} 方式 {mode}",
                    shared.max_fps()
                ),
            );
            stat_at = Instant::now();
            stat_new = 0;
            stat_none = 0;
            #[cfg(windows)]
            {
                stat_active = 0;
            }
        }
        // 桌面换了：现在这个采集器绑的是旧桌面（安全桌面上的桌面复制出不来帧），丢掉重开
        #[cfg(windows)]
        if let Source::Display(_) = source {
            if prefer_gdi && gdi_since.is_some_and(|t| t.elapsed() > Duration::from_secs(60)) {
                info!(
                    screen = index,
                    "retrying desktop duplication after a minute of GDI capture"
                );
                prefer_gdi = false;
                gdi_since = None;
                cap = None;
            }
            let now_secure = crate::host::desktop::input_is_secure();
            if now_secure != secure {
                info!(
                    screen = index,
                    "the desktop changed (secure: {now_secure}), reopening capture"
                );
                secure = now_secure;
                // 从安全桌面回来：重新试桌面复制
                prefer_gdi = false;
                // 换到另一个会话后可以重新评估 WGC、桌面复制；不可用状态不属于硬件永久属性。
                wgc_unavailable = false;
                avoid_dxgi = false;
                access_lost_at.clear();
                cap = None;
            }
        }
        let c = match cap.as_mut() {
            Some(c) => c,
            None => match source.open(shared.max_fps(), max_short, system_cursor, {
                #[cfg(windows)]
                {
                    prefer_gdi
                }
                #[cfg(not(windows))]
                {
                    false
                }
            }, {
                #[cfg(windows)]
                {
                    prefer_wgc
                }
                #[cfg(not(windows))]
                {
                    false
                }
            }, {
                #[cfg(windows)]
                {
                    avoid_dxgi
                }
                #[cfg(not(windows))]
                {
                    false
                }
            }) {
                Ok(c) => {
                    failures = 0;
                    fps = shared.max_fps();
                    pacer.set_fps(fps);
                    #[cfg(windows)]
                    if let Source::Display(index) = &source {
                        // 软件显示驱动（Microsoft Basic Render Driver）上换采集器无效：
                        // DWM 本身就只能产出个位数的新画面，反复重开只会多几次闪屏。
                        basic_render = dxgi::monitor_info(*index)
                            .map(|m| m.2.contains("Microsoft Basic Render Driver"))
                            .unwrap_or(false);
                        if basic_render {
                            airhand_link::trace::line(
                                "cap",
                                format!("第 {index} 路 使用软件显示驱动：不再尝试切换采集器"),
                            );
                        }
                    }
                    #[cfg(windows)]
                    if let Source::Display(index) = &source
                        && prefer_wgc
                        && !avoid_dxgi
                        && !c.is_wgc()
                    {
                        // open 内部已经退回 DXGI：同步真实状态，不能在下一次停滞时误以为 WGC 也失败了。
                        prefer_wgc = false;
                        wgc_unavailable = true;
                        restarted = true;
                        airhand_link::trace::line(
                            "cap",
                            format!("第 {index} 路 WGC 不可用，本次连接保持桌面复制"),
                        );
                    }
                    cap.insert(c)
                }
                Err(e) => {
                    #[cfg(windows)]
                    if let Source::Window(target) = &source {
                        warn!("can't capture the selected window: {e:#}");
                        target.fail();
                        break;
                    }
                    failures += 1;
                    airhand_link::trace::line(
                        "cap",
                        format!("第 {index} 路 打开采集失败 {failures} 次：{e:#}"),
                    );
                    if failures == 1 || failures.is_multiple_of(20) {
                        warn!(screen = index, "can't open capture: {e:#}");
                    }
                    // 缺少系统权限不算采集失败：会话已经用 Notice::MissingPermissions 告诉控制端了。
                    // 切换桌面（UAC 确认框、锁屏）时可能要重试几次才打得开，持续 1 秒以上才告诉控制端
                    let permission = super::missing_permission(&e);
                    if permission || failures >= REPORT_AFTER {
                        shared
                            .slot
                            .set_error((!permission).then(|| wire_detail(&e)));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
            },
        };
        // 按订阅者中最高的帧率节流（按画面的时间戳，见 pace）；DXGI 会在等待期间累积画面更新
        let max_fps = shared.max_fps();
        if max_fps != fps {
            fps = max_fps;
            c.set_fps(fps);
            pacer.set_fps(fps);
        }
        let wait = pacer.wait(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        let draw = shared.wants_drawn();
        if !draw {
            shared.slot.clear_drawn();
        }
        match c.next(Duration::from_millis(100), &mut pool, draw) {
            Ok(mut u) => {
                // 订阅者要"带光标的那一路画面"（扩展屏），但 WGC/GDI 采集器只产出普通画面，
                // 不会填 drawn。以前这里不兜底，扩展屏回退 WGC 后编码管线一直等 drawn 序号、
                // 一帧都拿不到，手机就一直黑屏，旋转屏幕触发重开回到桌面复制后才恢复。
                // 没提供 drawn 的采集器把普通画面同时作为带光标画面发布，至少保证画面能出来。
                if draw && u.drawn.is_none()
                    && let Some(f) = u.frame.as_ref()
                {
                    u.drawn = Some(f.clone());
                }
                #[cfg(windows)]
                if u.activity {
                    stat_active += 1;
                }
                if u.frame.is_some() {
                    stat_new += 1;
                } else {
                    stat_none += 1;
                }
                // 只有光标动了（带光标的画面）也算一帧：鼠标一动就是每秒几百次更新，也要按帧率来
                if let Some(f) = u.frame.as_ref().or(u.drawn.as_ref()) {
                    pacer.done(f.captured);
                }
                // 不再单独按“几秒没有新帧”重开：静止桌面本来就没有新帧。
                // 是否漏帧统一由上面的每秒统计 + 同一路 GDI 的连续截图复核判断。
                if u.frame.is_some()
                    || u.drawn.is_some()
                    || u.cursor_visibility.is_some()
                    || u.cursor_here.is_some()
                    || u.cursor_shape.is_some()
                {
                    shared.slot.publish(u);
                }
            }
            Err(e) => {
                #[cfg(windows)]
                if let Source::Window(target) = &source {
                    // 不按句柄重新打开：这个窗口可能已经销毁、句柄被另一个窗口复用了。
                    warn!("window capture interrupted: {e:#}");
                    target.fail();
                    break;
                }
                #[cfg(windows)]
                if let Source::Display(_) = &source
                    && is_access_lost(&e)
                    && !avoid_dxgi
                {
                    let now = Instant::now();
                    access_lost_at.retain(|t| now.duration_since(*t) <= Duration::from_secs(30));
                    access_lost_at.push(now);
                    if access_lost_at.len() >= 3 {
                        avoid_dxgi = true;
                        airhand_link::trace::line(
                            "cap",
                            format!(
                                "第 {index} 路 桌面复制 30 秒内反复 ACCESS_LOST {} 次（可能被别的远控/截图软件占用），改用 Windows 图形采集（不可用则 GDI 截图）",
                                access_lost_at.len()
                            ),
                        );
                    }
                }
                // 常见于：分辨率变化、UAC/锁屏导致的桌面切换、显卡驱动重置
                info!(screen = index, "capture interrupted, reopening: {e:#}");
                airhand_link::trace::line("cap", format!("第 {index} 路 采集中断，重开：{e:#}"));
                cap = None;
                // 池里的纹理属于旧的设备，重新打开之后用不上了（会话还拿着的帧不受影响）
                pool = FramePool::default();
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    info!(screen = index, "capture stopped");
}

/// 错误链的文字说明，发给控制端（见 [`Notice::CaptureFailed`]、`Notice::AudioFailed`）。
///
/// 操作系统给出的错误说明是按本机语言写的（Windows 的 FormatMessage，Linux 设置 locale 之后的 strerror
/// 和 libpulse 的错误说明），这里换成与语言无关的错误码，免得控制端看到被控端电脑的语言。日志里照常记录完整说明。
pub(crate) fn wire_detail(e: &anyhow::Error) -> String {
    let part = |c: &(dyn std::error::Error + 'static)| -> String {
        #[cfg(windows)]
        if let Some(w) = c.downcast_ref::<windows::core::Error>() {
            return w.code().to_string();
        }
        #[cfg(target_os = "linux")]
        if let Some(p) = c.downcast_ref::<crate::host::audio::pulse::PulseError>() {
            return format!("PulseAudio error {}", p.code());
        }
        match c.downcast_ref::<std::io::Error>() {
            Some(io) => match io.raw_os_error() {
                Some(code) => format!("{:?} (os error {code})", io.kind()),
                None => io.to_string(),
            },
            None => c.to_string(),
        }
    };
    e.chain().map(part).collect::<Vec<_>>().join(": ")
}

/// `cursor`：让系统把光标画进采集到的画面里（macOS，见模块说明）；别的平台总是 false
#[cfg(windows)]
fn open(
    index: u8,
    _fps: u8,
    _max_short: u16,
    _cursor: bool,
    prefer_gdi: bool,
    prefer_wgc: bool,
    avoid_dxgi: bool,
) -> anyhow::Result<Box<dyn Capturer>> {
    // 登录界面、锁屏、UAC 确认框在安全桌面 `Winlogon` 上：那边没有合成，桌面复制要么打不开、要么一帧都不给
    // （看着就是黑屏、1fps），所以直接截屏。登录进去之后桌面变了，采集循环会重新挑一次（见 capture_loop）
    if prefer_gdi || crate::host::desktop::input_is_secure() {
        crate::host::desktop::follow();
        info!(screen = index, "secure desktop, using GDI capture");
        let c = gdi::GdiCapturer::open(index)?;
        airhand_link::trace::line("cap", format!("第 {index} 路 打开采集：GDI 截图"));
        return Ok(Box::new(c));
    }
    // 无头虚拟机常由 Microsoft Basic Render Driver 输出。实测传文件后它的 DXGI 桌面复制会
    // 持续 AcquireNextFrame 超时，即使启用虚拟显示器也一样；这类输出优先用 WGC。
    // WGC 必须在登录用户的进程里激活，SYSTEM 服务身份不能走这条路。
    let adapter = dxgi::monitor_info(index)
        .map(|(_, _, a)| a)
        .unwrap_or_default();
    if prefer_wgc || avoid_dxgi || adapter.contains("Basic Render") {
        match window::open_display(index) {
            Ok(c) => return Ok(c),
            Err(e) => {
                if avoid_dxgi {
                    airhand_link::trace::line(
                        "wgc",
                        format!("第 {index} 路 Windows 图形采集打不开，改用 GDI 截图：{e:#}"),
                    );
                    warn!(
                        screen = index,
                        "WGC unavailable after avoiding desktop duplication, using GDI capture: {e:#}"
                    );
                    crate::host::desktop::follow();
                    let c = gdi::GdiCapturer::open(index)?;
                    airhand_link::trace::line("cap", format!("第 {index} 路 打开采集：GDI 截图"));
                    return Ok(Box::new(c));
                }
                airhand_link::trace::line(
                    "wgc",
                    format!("第 {index} 路 Windows 图形采集打不开，回退桌面复制：{e:#}"),
                );
                warn!(
                    screen = index,
                    "WGC unavailable, using desktop duplication: {e:#}"
                );
            }
        }
    }
    // 桌面复制要求会话里挂着显示器、桌面在合成：无头虚拟机、断开之后没人接回来的远程桌面会话都不满足。
    // 打不开就退回 GDI 截图，控制端至少能看到画面，不会一直黑屏
    match dxgi::DxgiCapturer::open(index) {
        Ok(c) => {
            airhand_link::trace::line("cap", format!("第 {index} 路 打开采集：桌面复制"));
            Ok(Box::new(c))
        }
        Err(e) => {
            warn!(
                screen = index,
                "desktop duplication unavailable, using GDI capture: {e:#}"
            );
            let c = gdi::GdiCapturer::open(index)?;
            airhand_link::trace::line("cap", format!("第 {index} 路 打开采集：GDI 截图"));
            Ok(Box::new(c))
        }
    }
}

#[cfg(target_os = "linux")]
fn open(
    index: u8,
    _fps: u8,
    _max_short: u16,
    _cursor: bool,
    _prefer_gdi: bool,
    _prefer_wgc: bool,
    _avoid_dxgi: bool,
) -> anyhow::Result<Box<dyn Capturer>> {
    anyhow::ensure!(
        !super::wayland::active(),
        "Wayland capture requires a sharing session"
    );
    Ok(Box::new(x11::X11Capturer::open(index)?))
}

#[cfg(target_os = "macos")]
fn open(
    index: u8,
    fps: u8,
    max_short: u16,
    cursor: bool,
    _prefer_gdi: bool,
    _prefer_wgc: bool,
    _avoid_dxgi: bool,
) -> anyhow::Result<Box<dyn Capturer>> {
    Ok(Box::new(sck::SckCapturer::open(
        index, fps, max_short, cursor,
    )?))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn open(
    _index: u8,
    _fps: u8,
    _max_short: u16,
    _cursor: bool,
    _prefer_gdi: bool,
    _prefer_wgc: bool,
    _avoid_dxgi: bool,
) -> anyhow::Result<Box<dyn Capturer>> {
    anyhow::bail!("screen capture isn't supported on this platform yet")
}

/// 一次显示器枚举的结果，以及其中的显示器是不是 GDI 兜底的「整块桌面」。
///
/// 补屏既要拿到能展示给控制端的列表（没有真实显示器时是 GDI 的 Desktop），又必须知道
/// DXGI 实际上一个输出都没有：虚拟屏被停用后 Windows 仍会留下 WinDisc/Desktop 这样的
/// 伪桌面，如果把它当成「有屏」，补屏逻辑就永远不会重新启用虚拟显示器。
pub(super) struct DisplayScan {
    pub list: Vec<DisplayInfo>,
    /// DXGI 成功枚举，但一个接了桌面的输出也没有；`list` 是 GDI 兜底。
    pub real_empty: bool,
}

/// 列出所有显示器。
pub fn displays() -> Vec<DisplayInfo> {
    scan_displays().map(|scan| scan.list).unwrap_or_default()
}

/// 补屏要区分成功列出的空桌面和枚举失败；后者不能用来决定是否重启设备。
pub(super) fn scan_displays() -> Option<DisplayScan> {
    #[cfg(windows)]
    {
        super::dpi_aware(|| match dxgi::displays() {
            Ok(list) if !list.is_empty() => Some(DisplayScan {
                list,
                real_empty: false,
            }),
            // 一块真实输出都没有（例如虚拟屏正在重建）：GDI 兜底给控制端一块可连的桌面，
            // 同时把「真实输出为空」明确报给补屏逻辑。
            Ok(_) => Some(DisplayScan {
                list: gdi::displays(),
                real_empty: true,
            }),
            Err(e) => {
                warn!("can't enumerate DXGI outputs: {e:#}");
                // 枚举失败不能当成确定的无屏，否则会在显示设置正在切换时误重启设备。
                Some(DisplayScan {
                    list: gdi::displays(),
                    real_empty: false,
                })
            }
        })
    }
    #[cfg(target_os = "linux")]
    {
        if super::wayland::active() {
            // 门户只在授权之后才给这个会话的屏幕列表（见 session::Desktop）。
            return Some(DisplayScan {
                list: Vec::new(),
                real_empty: true,
            });
        }
        super::x11::displays()
            .inspect_err(|e| warn!("can't list displays: {e:#}"))
            .ok()
            .map(|list| {
                let real_empty = list.is_empty();
                DisplayScan { list, real_empty }
            })
    }
    #[cfg(target_os = "macos")]
    {
        let list = super::macos::display_infos();
        let real_empty = list.is_empty();
        Some(DisplayScan { list, real_empty })
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

pub(crate) fn raise_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
    #[cfg(target_os = "macos")]
    super::macos::raise_thread_qos();
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    #[test]
    fn wgc_frame_dedup_keeps_only_real_changes() {
        use super::*;
        let frame = |pixel| Arc::new(Frame::from_pixels(2, 1, vec![pixel; 8], Instant::now()));
        let mut dedup = FrameDedup::default();
        assert!(dedup.filter(None).unwrap().is_none());
        assert!(dedup.filter(Some(frame(0))).unwrap().is_some());
        assert!(dedup.filter(Some(frame(0))).unwrap().is_none());
        assert!(dedup.filter(Some(frame(1))).unwrap().is_some());
        assert!(dedup.filter(Some(frame(1))).unwrap().is_none());
    }

    /// 用合成画面跑真实的编码管线，不打开系统显示器。另一个订阅者一直在看，
    /// 暂停的会话既不能影响它，也不能在恢复后接着发旧编码器的增量帧。
    #[tokio::test]
    async fn suspending_video_releases_capture_and_resumes_with_a_keyframe() {
        use super::super::pipeline::{Config, Pipeline};
        use super::*;
        use airhand_link::{flow::Flow, host::queue};
        use airhand_proto::{media::VideoHeader, session::QualitySettings};
        use tokio::sync::mpsc;

        let settings = QualitySettings::default();
        let source = Source::Display(u8::MAX);
        let key = source.key(settings.max_short, false);
        let shared = Arc::new(CaptureShared {
            key,
            slot: FrameSlot::new(),
            stop: AtomicBool::new(false),
            subs: Mutex::default(),
        });
        HUB.lock().unwrap().insert(key, Arc::downgrade(&shared));
        let _other = source.subscribe(settings.fps, settings.max_short, false);
        let (out, _control, _bulk) = queue::channel();
        let (video, mut rx) = mpsc::channel(4);
        let flow = Arc::new(Flow::default());
        let start = || {
            Pipeline::start(Config {
                stream: 0,
                display: source.clone(),
                settings,
                video: video.clone(),
                out: out.clone(),
                flow: flow.clone(),
                cursor: Arc::default(),
            })
        };
        for color in [0, 255] {
            shared.slot.publish(CaptureUpdate {
                frame: Some(Arc::new(Frame::from_pixels(
                    640,
                    480,
                    vec![color; 640 * 480 * 4],
                    Instant::now(),
                ))),
                ..Default::default()
            });
            assert!(rx.try_recv().is_err());
            let next = flow.next_seq();
            let mut slot = Some(start());
            let packet = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .unwrap()
                .unwrap();
            let header = VideoHeader::decode(&packet[4..]).unwrap();
            assert!(header.key && header.reference.is_none());
            assert_eq!(header.seq, next);
            assert_eq!(shared.subs.lock().unwrap().len(), 2);
            // 不确认最后一帧。暂停仍应退出并清空在途窗口，但不重置帧序号。
            Pipeline::suspend(&mut slot).await;
            assert!(slot.is_none() && flow.next_seq() > next);
            assert!(flow.wait_room(1 << 30, &AtomicBool::new(false), Duration::ZERO));
            assert_eq!(shared.subs.lock().unwrap().len(), 1);
            while rx.try_recv().is_ok() {}
        }
    }

    /// NV12 → BGRA：每行有填充（CoreVideo 按 64 字节对齐）时和紧密排列的结果一样；BT.709 有限范围的红、蓝
    #[test]
    fn nv12_with_padded_rows() {
        let (w, h) = (6u32, 4u32);
        // 左边 4 列红（Y=63 U=102 V=240），右边 2 列蓝（Y=32 U=240 V=118）
        let y_row = [63, 63, 63, 63, 32, 32];
        let uv_row = [102, 240, 102, 240, 240, 118];
        let tight_y = y_row.repeat(h as usize);
        let tight_uv = uv_row.repeat(h as usize / 2);
        let pad = |row: &[u8], stride: usize, n: usize| -> Vec<u8> {
            (0..n)
                .flat_map(|_| {
                    let mut r = row.to_vec();
                    r.resize(stride, 0xEE);
                    r
                })
                .collect()
        };
        let mut scratch = Vec::new();
        let mut want = vec![0u8; (w * h * 4) as usize];
        super::nv12_to_bgra(
            (w, h),
            (&tight_y, 6),
            (&tight_uv, 6),
            &mut scratch,
            &mut want,
        )
        .unwrap();
        let mut got = vec![0u8; want.len()];
        let (py, puv) = (
            pad(&y_row, 64, h as usize),
            pad(&uv_row, 64, h as usize / 2),
        );
        super::nv12_to_bgra((w, h), (&py, 64), (&puv, 64), &mut scratch, &mut got).unwrap();
        assert_eq!(got, want);
        let px = |x: usize| &want[x * 4..x * 4 + 4];
        let near = |p: &[u8], bgr: [u8; 3]| p[..3].iter().zip(bgr).all(|(a, b)| a.abs_diff(b) <= 3);
        assert!(near(px(0), [0, 0, 255]), "red: {:?}", px(0));
        assert!(near(px(5), [255, 0, 0]), "blue: {:?}", px(5));
        // 平面太小：报错，不越界
        assert!(
            super::nv12_to_bgra((w, h), (&py[..100], 64), (&puv, 64), &mut scratch, &mut got)
                .is_err()
        );
    }

    /// 真的采集第 0 个显示器（不会动鼠标）：要带光标的订阅者和不要的共用一路采集，从带光标的那一路拿到画面；
    /// 没人要了之后那一路清空，不会把过时的画面留给之后再要的。
    /// `cargo test --lib drawn_channel -- --ignored --nocapture`
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn drawn_channel() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        let raw = super::subscribe(0, 30, 1080, false);
        let drawn = super::subscribe(0, 30, 720, true);
        assert!(Arc::ptr_eq(&raw.shared, &drawn.shared), "one capture");
        let (seq, _) = drawn
            .slot()
            .wait_change(0, u64::MAX, Duration::from_secs(3), true);
        assert!(seq > 0, "a frame with the cursor");
        let (_, d) = drawn.slot().try_newer(0, true).unwrap();
        let (_, r) = raw.slot().try_newer(0, false).unwrap();
        println!(
            "{}x{}, the cursor is drawn on it: {}",
            d.width,
            d.height,
            !Arc::ptr_eq(&d, &r)
        );
        drop(drawn);
        let started = Instant::now();
        while raw.slot().try_newer(0, true).is_some() {
            assert!(started.elapsed() < Duration::from_secs(2), "not cleared");
            std::thread::sleep(Duration::from_millis(20));
        }
        // 不要带光标的画面了：等它的时候不会马上返回（序号是 0）
        let (seq, _) = raw
            .slot()
            .wait_change(0, u64::MAX, Duration::from_millis(50), true);
        assert_eq!(seq, 0);
    }

    /// 发给控制端的说明只有错误码，没有操作系统按本机语言给出的文字
    #[test]
    fn wire_detail_has_no_os_text() {
        let io = std::io::Error::from_raw_os_error(5);
        let kind = io.kind();
        let e = Err::<(), _>(io).context("DuplicateOutput").unwrap_err();
        assert_eq!(
            super::wire_detail(&e),
            format!("DuplicateOutput: {kind:?} (os error 5)")
        );

        #[cfg(windows)]
        {
            use windows::core::HRESULT;
            let w = windows::core::Error::from_hresult(HRESULT(0x887A0026_u32 as i32));
            let e = Err::<(), _>(w).context("AcquireNextFrame").unwrap_err();
            assert_eq!(super::wire_detail(&e), "AcquireNextFrame: 0x887A0026");
        }
    }
}
