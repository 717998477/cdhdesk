//! 补屏（macOS）：有会话时，合上笔记本的盖子、没接显示器也有显示器可看——一块虚拟显示器（CoreGraphics 没有公开的
//! `CGVirtualDisplay`，见 `mac.m`）。
//!
//! 合上盖子（没接外接显示器）时系统关掉内建的显示器，ScreenCaptureKit 没有东西可以采集，声音采集也没有显示器可挂；
//! 叫醒它也只是在盖子后面亮 10 秒又关掉（见 `power::wake_display`），画面每 10 秒断一次。
//!
//! **要在合上盖子之前就建好**：合上的那一刻 WindowServer 收到 `clamshell state:2`，这时还有别的显示器，就是系统
//! 自己的合盖模式——内建的显示器下去，那块显示器当主显示器，屏幕不睡；一块也没有，屏幕马上睡（`Did Sleep`），
//! 之后再建的虚拟显示器即使叫醒了屏幕（`DesktopMode grace`、`Did Wake`）也不往上画东西，控制端一直黑屏
//! （实测：合盖之后建的，叫醒以后一帧都采不到；合盖之前建好的，合上之后马上换到它上面，画面照常）。所以：
//!
//! * **预备**：开着盖子的笔记本，接着电源（用电池时合上盖子照样睡眠，备着也没用），没接别的显示器（接着的话合上
//!   盖子就是系统本来的合盖模式）时，有会话就建好虚拟显示器；开着“不自动睡眠”（被控端在运行，见 [`super::set_ready`]，
//!   接着电源时合上盖子也不睡）时没有会话也建好，合上盖子之后连上来才有画面。**镜像**内建的显示器：本机看不出来（只在开始时闪一下），
//!   显示器列表里也没有它（镜像的显示器不算，见 `macos::displays`），控制端照样只看到一个显示器。合上盖子时系统
//!   自己把它拿出镜像、当主显示器，窗口都在它上面；打开盖子又自己放回镜像。没放回去的（例如是合着盖子时才建的）
//!   这里放回去；
//! * **熄屏后合盖**（#102、#339）：没有会话时，内建屏熄灭后直接合盖，WindowServer 切换主屏时可能卡死。
//!   熄屏期间不重设镜像，保留已确认的预备镜像的 [`lid`] 监听，在合盖时请求唤醒一次。模式检查等控制端连入再做；
//! * **补屏**：一个能用的显示器都没有（没接显示器的 Mac mini；没来得及预备就合上了盖子）时也建一块，独立的。
//!   合盖之后才建的照上面说的采集不到画面，至少声音采集有显示器可挂；
//! * 能用的显示器：接着的（[`macos::online_display_ids`]，睡着的也算：叫醒就行），合着盖子时内建的不算；
//! * 虚拟显示器和最近看到的本机主显示器一样大、一样的缩放（HiDPI）和物理尺寸：镜像时内建的显示器分辨率不变，
//!   合上盖子之后控制端看到的画面大小、窗口和文字的大小也不变。一直是同一个身份（厂商、型号、序列号），
//!   macOS 记得窗口放在它上面的位置。样子直接读显示器的显示模式（[`shape_of`]：熄着屏的也读得到，`macos::displays`
//!   只列亮着的），记在进程里（[`SEEN`]，管理线程退出了也记着）；什么都没见过（合着盖子时才启动）就读合着的
//!   内建显示器的，还读不到才用 1080p。预备的读不到内建显示器的样子（没见过，兜底）也照样这么建：有画面（大小
//!   不对）总比合上盖子之后黑屏强；
//! * 建好之后不再改它：本机改了分辨率，它还是原来的大小（合上盖子之后控制端看到的也是），下次建的时候才照着新的。
//!   不撤掉重建：实测撤掉的那一刻系统把内建的显示器换回"只有它自己"时记着的分辨率（macOS 按接着哪些显示器分别记
//!   分辨率，镜像着它时本机改的只记在那一套里），本机刚改的分辨率就被改回去，开着"不自动睡眠"时等于改不了。也不
//!   原地换模式（`applySettings`）：在镜像里换过，内建的显示器会一直撕裂（实测）。同样的原因，撤掉它的时候
//!   （会话结束、用着电池、退出）镜像着它时本机改的分辨率会被系统换回去，和以前一样；
//! * **自己在（合上了盖子、补着屏）的时候看着它的模式**（issue #40）：系统按“接着哪几块显示器”记着每块显示器用的
//!   模式，它的身份一直不变，合上盖子时系统换上的是记着的，不是建它时说的；系统还给它加了别的模式：同样点数的 1x
//!   （HiDPI 的“低分辨率”版）和一串更小的 1x。记着的不对，合上盖子之后画面就糊了：
//!   - 记着的是 1x（例如以前照 1080p 非 HiDPI 建过）：大小没变，只有一半的清晰度（实测：把它设成 1x 之后撤掉重建，
//!     照 HiDPI 建的照样是 1x）；
//!   - 记着的“退出镜像时用的模式”（`UnmirrorInfo`）是坏的 1x1：系统退回它的第一个模式（反馈者的 macOS 15.6 上是
//!     800x520 1x），自己却记着已经是建它时的那个，直接换过去被当成没变、跳过（见 `mac.m` 的 `ah_vd_set_mode`）。
//!
//!   所以有会话且它自己在的时候查它的模式（[`ModeWatch`]，子进程做，见下面）：自己在了 [`MODE_FIRST`] 先查一次（系统拿出
//!   镜像、换上记着的模式是一起做的），之后每 [`SETTLE`] 再查，直到自己在了 [`SETTLE`] 以上查到的就是建它时的模式
//!   （系统换完了，换过去的也没被换回来），最多 [`MODE_CHECKS`] 次。不是建它时的就换回去，系统也记住（下次合上盖子
//!   直接就是它）；系统跳过不换的话先绕一下同样点数的另一个模式（窗口不动）；又放回了镜像（刚打开盖子）就不换。
//!   模式变过的话，之前打开的采集重开（[`mode_generation`]：已经打开的 ScreenCaptureKit 流停在旧的缩放比例上，
//!   换回 HiDPI 也照样糊），会话重新列出显示器；换不回去的话显示器列表里照它现在的像素大小（照实际的采集，不放大）。
//!   合着盖子时在系统设置里给它换的分辨率，下次合上盖子也换回去；
//! * 合上、打开盖子，主显示器换了：马上告诉会话，重新列出显示器；
//! * 有虚拟显示器的时候要着 `PreventSystemSleep`（[`power::keep_running`]）：接着外接电源时合着盖子也不睡眠
//!   （有会话期间本来就要着，见 `power`；这个管最后一个会话结束后等重连的那一会儿）；
//! * 最后一个会话结束后再留一会儿（等断线重连，见 `super::SESSION_LINGER`），之后撤掉（开着“不自动睡眠”时
//!   接着预备），没事可做时线程退出。进程退出时系统自己撤掉它，不用恢复什么。
//!
//! 本进程建的虚拟显示器在本进程里读不到、也设不了显示模式（实测只有进程里建的第一块读得到，之后建的
//! `CGDisplayCopyDisplayMode`、`CGDisplayCopyAllDisplayModes` 都是空的，私有的 `CGSGetCurrentDisplayMode` 也一样；
//! 别的进程读得到、设得了）：显示器列表里的像素大小用 [`pixels`]，看、换它的模式由本程序的子进程做（[`cli`]）。
//!
//! 防窥模式（[`super::curtain`]）也由这里的管理线程打开、关掉：它不用虚拟显示器，但状态、什么时候开着
//! 和 Windows 一样由 `super` 管。

mod lid;

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fmt;
use std::process::{Command, Stdio};
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayIsActive,
    CGDisplayIsAsleep, CGDisplayIsBuiltin, CGDisplayIsInMirrorSet, CGDisplayIsMain,
    CGDisplayMirrorsDisplay, CGDisplayMode, CGDisplayScreenSize, CGMainDisplayID,
};
use tracing::{info, warn};

use super::curtain::{self, Curtain};
use super::layout::Bounds;
use super::{ExtensionLayout, HUB, displays_changed as bump};
use crate::host::{macos, power};

/// 有会话的时候多久看一次盖子、显示器、电源
const WATCH: Duration = Duration::from_millis(500);
/// 没有会话、只是预备着（开着"不自动睡眠"）时多久看一次。熄屏后合盖的唤醒由 `lid` 单独监听
const WATCH_READY: Duration = Duration::from_secs(2);
/// 本机的显示器回来了这么久才撤掉虚拟显示器、打开盖子之后这么久还没回到镜像才自己放回去（开盖、合盖的过程中
/// 显示器会来回变）
const SETTLE: Duration = Duration::from_secs(2);
/// 虚拟显示器自己在了这么久之后第一次查它的模式（见 [`ModeWatch`]）：系统拿出镜像、换上记着的模式是一起做的，
/// 不用等它；查早了也没事，之后还会再查
const MODE_FIRST: Duration = Duration::from_millis(500);
/// 虚拟显示器每次自己在的时候最多查这么多次模式（见 [`ModeWatch`]）：一次 0.4 秒左右，换不过去的话每次还要闪一下
const MODE_CHECKS: u32 = 4;
/// 多久看一次用的是不是外接电源
const AC_CHECK: Duration = Duration::from_secs(5);
/// 建不出来的话过这么久再试
const RETRY: Duration = Duration::from_secs(10);
/// 打开防窥之后、盖上黑窗口之前多久看一次（盖上了才算开着）
const STARTING: Duration = Duration::from_millis(100);
/// 打开防窥之后这么久黑窗口还没盖上（主线程没处理），就算没能打开
const COVER_WAIT: Duration = Duration::from_secs(5);
/// 刷新率：私有接口最高 60
const HZ: f64 = 60.0;
/// 虚拟显示器的身份（"AH"、"vd"）：一直一样，macOS 按它记住排列和窗口的位置
const VENDOR: u32 = 0x4148;
const PRODUCT: u32 = 0x7664;
/// 测试建的用另一个序列号：同一个身份只能有一块（本机的 Airhand 正预备着时会被拒绝），也不动
/// macOS 给真的那块记着的排列
const SERIAL: u32 = if cfg!(test) { 0x7e57 } else { 1 };
/// 看、换虚拟显示器的模式的子进程最多等这么久（实测 0.4 秒左右）
const HELPER_WAIT: Duration = Duration::from_secs(5);
/// 子进程的命令行参数（见 [`cli`]）
const MODE_ARG: &str = "--virtual-display-mode";
/// 子进程报告模式的那一行的开头（见 [`report`]）
const REPORT: &str = "airhand-virtual-display-mode";

unsafe extern "C" {
    fn ah_vd_supported() -> c_int;
    fn ah_vd_create(
        width: u32,
        height: u32,
        hidpi: c_int,
        hz: f64,
        mm_w: f64,
        mm_h: f64,
        vendor: u32,
        product: u32,
        serial: u32,
        name: *const c_char,
        display: *mut u32,
        error: *mut c_char,
        len: usize,
    ) -> *mut c_void;
    fn ah_vd_destroy(display: *mut c_void);
    fn ah_vd_mirror(display: u32, of: u32) -> i32;
    fn ah_vd_position(display: u32, x: i32, y: i32) -> i32;
    fn ah_vd_mode(display: u32, out: *mut u32) -> c_int;
    fn ah_vd_set_mode(
        display: u32,
        width: u32,
        height: u32,
        pixel_width: u32,
        pixel_height: u32,
    ) -> i32;
}

/// 让 `id` 镜像 `of`（`of` 为 0：拿出镜像）。注意：tracing 的宏里 `display` 是它自己的函数名，参数不叫这个
fn mirror(id: CGDirectDisplayID, of: CGDirectDisplayID) {
    let r = unsafe { ah_vd_mirror(id, of) };
    if r == 0 {
        info!(id, of, "virtual display mirroring");
    } else {
        warn!(id, of, "can't mirror the virtual display: CGError {r}");
    }
}

/// CoreGraphics 的桌面坐标用点。等扩展屏退出镜像并切到请求的 1x 模式后才移动。
fn position_extension(
    id: CGDirectDisplayID,
    local: &[CGDirectDisplayID],
    layout: ExtensionLayout,
) -> bool {
    if !CGDisplayIsActive(id) || CGDisplayIsInMirrorSet(id) || CGDisplayIsMain(id) {
        return false;
    }
    let current = CGDisplayBounds(id);
    if (current.size.width as u32, current.size.height as u32)
        != (layout.size.width, layout.size.height)
    {
        return false;
    }
    let screens = local
        .iter()
        .copied()
        .filter(|&other| CGDisplayIsActive(other) && CGDisplayMirrorsDisplay(other) == 0)
        .map(|other| {
            let b = CGDisplayBounds(other);
            Bounds {
                x: b.origin.x as i32,
                y: b.origin.y as i32,
                width: b.size.width as u32,
                height: b.size.height as u32,
            }
        });
    let Some((x, y)) = layout.origin(screens) else {
        return false;
    };
    if (current.origin.x as i32, current.origin.y as i32) == (x, y) {
        return true;
    }
    let r = unsafe { ah_vd_position(id, x, y) };
    if r != 0 {
        warn!(id, x, y, "can't position the extended display: CGError {r}");
        return false;
    }
    let applied = CGDisplayBounds(id).origin;
    (applied.x as i32, applied.y as i32) == (x, y)
}

/// 这个 macOS 上能建虚拟显示器
pub(super) fn usable() -> bool {
    unsafe { ah_vd_supported() != 0 }
}

/// 现在的虚拟显示器：编号、像素大小
static CURRENT: Mutex<Option<(CGDirectDisplayID, u32, u32)>> = Mutex::new(None);

/// 最近看到的本机主显示器的样子（见模块说明）：管理线程退出了也记着，合着盖子时再启动也照着它建
static SEEN: Mutex<Option<Shape>> = Mutex::new(None);

/// 虚拟显示器的模式变过（子进程换过，或者两次查到的不一样）就加一，见 [`mode_generation`]
static MODE_GEN: AtomicU64 = AtomicU64::new(0);

/// 虚拟显示器的模式变过就加一：在这之前打开的、采集它的 ScreenCaptureKit 流停在旧的缩放比例上（例如换回了 HiDPI，
/// 流还是 1x 的糊画面），要重新打开（见 `capture::sck`）。本进程读不到它的模式（见模块说明），只有管理线程知道
pub(super) fn mode_generation() -> u64 {
    MODE_GEN.load(Ordering::Relaxed)
}

/// 本进程现在的虚拟显示器（防窥时不调黑、不盖它，见 [`super::curtain`]）
pub(super) fn current() -> Option<CGDirectDisplayID> {
    CURRENT.lock().unwrap().map(|c| c.0)
}

/// 本进程建的虚拟显示器的像素大小（见模块说明）；不是它时为 `None`
pub fn pixels(id: CGDirectDisplayID) -> Option<(u32, u32)> {
    CURRENT
        .lock()
        .unwrap()
        .filter(|c| c.0 == id)
        .map(|c| (c.1, c.2))
}

/// 虚拟显示器 `id` 现在的像素大小是 `(w, h)`（子进程看到的，见 [`follow_mode`]）；变了的话返回 `true`
fn set_pixels(id: CGDirectDisplayID, (w, h): (u32, u32)) -> bool {
    let mut c = CURRENT.lock().unwrap();
    match c.as_mut() {
        Some(c) if c.0 == id && (c.1, c.2) != (w, h) => {
            (c.1, c.2) = (w, h);
            true
        }
        _ => false,
    }
}

/// 一个显示模式：多大（点），帧缓冲多大（像素）。HiDPI 的像素是点数的两倍，1x 的一样大
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mode {
    points: (u32, u32),
    pixels: (u32, u32),
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (p, px) = (self.points, self.pixels);
        write!(f, "{}x{} ({}x{} px)", p.0, p.1, px.0, px.1)
    }
}

/// 虚拟显示器的样子
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    /// HiDPI 时是点（帧缓冲是它的两倍），否则是像素
    width: u32,
    height: u32,
    hidpi: bool,
    /// 物理尺寸（毫米）：决定东西显示得多大
    mm: (f64, f64),
}

impl Default for Shape {
    /// 没见过本机的显示器（例如合着盖子启动、没接显示器的 Mac mini）：24 英寸的 1080p
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            hidpi: false,
            mm: (527.0, 296.0),
        }
    }
}

impl Shape {
    /// 扩展屏传来的是像素而不是 Retina 点数，竖屏和奇数尺寸也不取整。
    fn extension(size: airhand_proto::handshake::ExtensionResolution) -> Self {
        let per_mm = 110.0 / 25.4;
        Self {
            width: size.width,
            height: size.height,
            hidpi: false,
            mm: (size.width as f64 / per_mm, size.height as f64 / per_mm),
        }
    }

    /// 和一块显示器一样：`points` 是它的大小（点），`pixels` 是像素，`mm` 是物理尺寸
    fn of(points: (f64, f64), pixels: (u32, u32), mm: (f64, f64)) -> Self {
        let even = |v: f64| ((v.round() as u32) & !1).max(2);
        let hidpi = points.0 > 0.0 && pixels.0 as f64 / points.0 >= 1.5;
        let (width, height) = if hidpi {
            (even(points.0), even(points.1))
        } else {
            (pixels.0 & !1, pixels.1 & !1)
        };
        // 读不出物理尺寸时按每英寸 110 像素（点）估
        let mm = if mm.0 > 10.0 && mm.1 > 10.0 {
            mm
        } else {
            let per_mm = 110.0 / 25.4;
            (width as f64 / per_mm, height as f64 / per_mm)
        };
        Self {
            width,
            height,
            hidpi,
            mm,
        }
    }

    /// 帧缓冲的像素大小
    fn pixels(&self) -> (u32, u32) {
        let k = if self.hidpi { 2 } else { 1 };
        (self.width * k, self.height * k)
    }

    /// 照它建的虚拟显示器该用的模式（HiDPI 的不是同样点数的 1x 那个）
    fn mode(&self) -> Mode {
        Mode {
            points: (self.width, self.height),
            pixels: self.pixels(),
        }
    }
}

/// 本机的显示器 `id` 现在的样子。直接读它的显示模式：熄着屏（睡着）的也读得到，[`macos::displays`] 只列亮着的。
/// 本进程的虚拟显示器读不到（见模块说明）
fn shape_of(id: CGDirectDisplayID) -> Option<Shape> {
    let mode = CGDisplayCopyDisplayMode(id)?;
    let points = (
        CGDisplayMode::width(Some(&mode)) as f64,
        CGDisplayMode::height(Some(&mode)) as f64,
    );
    let pixels = (
        CGDisplayMode::pixel_width(Some(&mode)) as u32,
        CGDisplayMode::pixel_height(Some(&mode)) as u32,
    );
    if points.0 < 1.0 || points.1 < 1.0 || pixels.0 < 2 || pixels.1 < 2 {
        return None;
    }
    // 显示模式是没转过的：竖着放的显示器照它在桌面上的样子转过来
    let b = CGDisplayBounds(id).size;
    let portrait = if b.width > 0.0 && b.height > 0.0 {
        b.height > b.width
    } else {
        points.1 > points.0
    };
    let mm = CGDisplayScreenSize(id);
    Some(Shape::of(
        orient(points, portrait),
        orient(pixels, portrait),
        orient((mm.width, mm.height), portrait),
    ))
}

/// 横着、竖着和 `portrait` 一致
fn orient<T: PartialOrd>((w, h): (T, T), portrait: bool) -> (T, T) {
    if (h > w) != portrait { (h, w) } else { (w, h) }
}

/// 一块虚拟显示器，丢掉时系统撤掉它
struct VirtualDisplay {
    handle: NonNull<c_void>,
    id: CGDirectDisplayID,
    /// 照什么样子建的
    shape: Shape,
}

// 只是一个 Objective-C 对象的引用，在哪个线程上释放都行
unsafe impl Send for VirtualDisplay {}

impl VirtualDisplay {
    fn create(shape: Shape) -> Result<Self> {
        let mut id = 0;
        let mut error = [0 as c_char; 256];
        let handle = unsafe {
            ah_vd_create(
                shape.width,
                shape.height,
                shape.hidpi as c_int,
                HZ,
                shape.mm.0,
                shape.mm.1,
                VENDOR,
                PRODUCT,
                SERIAL,
                c"Airhand".as_ptr(),
                &mut id,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        let Some(handle) = NonNull::new(handle) else {
            let msg = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
            bail!("can't create the virtual display: {msg}");
        };
        let (pw, ph) = shape.pixels();
        *CURRENT.lock().unwrap() = Some((id, pw, ph));
        Ok(Self { handle, id, shape })
    }
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        // 先不认它了，显示器列表里它的大小就照系统说的（它马上就没了）
        {
            let mut c = CURRENT.lock().unwrap();
            if c.is_some_and(|c| c.0 == self.id) {
                *c = None;
            }
        }
        unsafe { ah_vd_destroy(self.handle.as_ptr()) };
    }
}

/// `airhand --virtual-display-mode <显示器编号> <点数宽> <高> <像素宽> <高>`：被控端起的子进程（见 [`check_mode`]、
/// 模块说明），看这块显示器现在的模式，不是这个就换成它、让系统记住，报告之前、之后的模式（[`report`]）。不是这个
/// 命令行时为 `None`，否则是退出码
pub(super) fn cli() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(MODE_ARG) {
        return None;
    }
    Some(helper(&args.collect::<Vec<_>>()))
}

/// 子进程做的（见 [`cli`]）。退出码：0 是现在就是要的模式，1 是没换过去，2 是读不到它的模式、参数不对
fn helper(args: &[String]) -> i32 {
    let numbers: Option<Vec<u32>> = args.iter().map(|a| a.parse().ok()).collect();
    let Some(&[id, w, h, pw, ph]) = numbers.as_deref() else {
        eprintln!("usage: {MODE_ARG} <display> <width> <height> <pixel width> <pixel height>");
        return 2;
    };
    let want = Mode {
        points: (w, h),
        pixels: (pw, ph),
    };
    let Some(before) = read_mode(id) else {
        eprintln!("can't read the mode of display {id}");
        return 2;
    };
    // 又放回了镜像（刚打开了盖子）：不换，在镜像里换模式内建的显示器会一直撕裂（见模块说明）
    if before != want && CGDisplayMirrorsDisplay(id) != 0 {
        eprintln!("display {id} is in a mirror set: not switching it");
    } else if before != want {
        let r = unsafe { ah_vd_set_mode(id, w, h, pw, ph) };
        if r != 0 {
            eprintln!("can't switch display {id} to {want}: CGError {r}");
        }
    }
    let after = read_mode(id).unwrap_or(before);
    println!("{}", report(before, after));
    if after == want { 0 } else { 1 }
}

/// 显示器 `id` 现在的模式（本进程建的虚拟显示器读不到，见模块说明）
fn read_mode(id: CGDirectDisplayID) -> Option<Mode> {
    let mut m = [0u32; 4];
    (unsafe { ah_vd_mode(id, m.as_mut_ptr()) } != 0).then_some(Mode {
        points: (m[0], m[1]),
        pixels: (m[2], m[3]),
    })
}

/// 子进程报告之前、之后的模式的那一行
fn report(before: Mode, after: Mode) -> String {
    let n = |m: Mode| {
        format!(
            "{} {} {} {}",
            m.points.0, m.points.1, m.pixels.0, m.pixels.1
        )
    };
    format!("{REPORT} {} {}", n(before), n(after))
}

/// 从子进程的输出里找出 [`report`] 的那一行（测试时前后还有测试框架的输出）
fn parse_report(out: &str) -> Option<(Mode, Mode)> {
    out.lines().find_map(|line| {
        let numbers: Vec<u32> = line
            .strip_prefix(REPORT)?
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let &[a, b, c, d, e, f, g, h] = numbers.as_slice() else {
            return None;
        };
        Some((
            Mode {
                points: (a, b),
                pixels: (c, d),
            },
            Mode {
                points: (e, f),
                pixels: (g, h),
            },
        ))
    })
}

/// 跑 [`helper`] 的子进程：本程序加上 [`MODE_ARG`]
#[cfg(not(test))]
fn helper_command(args: &[String]) -> Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.arg(MODE_ARG).args(args);
    Ok(c)
}

/// 测试时：本测试程序只跑 `tests::mode_helper`，参数在环境变量里
#[cfg(test)]
fn helper_command(args: &[String]) -> Result<Command> {
    let mut c = Command::new(std::env::current_exe()?);
    c.args([
        "--exact",
        "host::virtual_display::mac::tests::mode_helper",
        "--ignored",
        "--nocapture",
    ])
    .env(tests::HELPER_ARGS, args.join(" "));
    Ok(c)
}

/// 在子进程里（见模块说明）看显示器 `id` 现在的模式，不是 `want` 就换成它、让系统记住；返回之前、之后的模式
fn check_mode(id: CGDirectDisplayID, want: Mode) -> Result<(Mode, Mode)> {
    let args = [
        id,
        want.points.0,
        want.points.1,
        want.pixels.0,
        want.pixels.1,
    ]
    .map(|n| n.to_string());
    let mut child = helper_command(&args)?
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("can't start the helper process")?;
    // 输出只有几行，等它退出时不会把管道塞满
    let deadline = Instant::now() + HELPER_WAIT;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the helper process didn't finish in {HELPER_WAIT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output()?;
    match parse_report(&String::from_utf8_lossy(&out.stdout)) {
        Some(modes) => Ok(modes),
        None => bail!(
            "the helper process ({}) said: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ),
    }
}

/// 虚拟显示器自己在（合上了盖子、补着屏）的这一段里什么时候查它的模式（见模块说明）：自己在了 [`MODE_FIRST`]
/// 先查一次，之后每 [`SETTLE`] 再查，直到自己在了 [`SETTLE`] 以上时查到的就是要的模式，最多 [`MODE_CHECKS`] 次
#[derive(Debug)]
struct ModeWatch {
    /// 哪一块
    id: CGDirectDisplayID,
    /// 从什么时候起自己在
    since: Instant,
    /// 下次什么时候查；`None`：这一段不再查了
    next: Option<Instant>,
    /// 查了几次
    checks: u32,
    /// 上次查完时它的模式
    last: Option<Mode>,
}

impl ModeWatch {
    fn new(id: CGDirectDisplayID, now: Instant) -> Self {
        Self {
            id,
            since: now,
            next: Some(now + MODE_FIRST),
            checks: 0,
            last: None,
        }
    }

    /// 熄屏后虚拟屏仍可能报自己醒着（#339）。没有会话就暂停，保留期限和次数，不按过期的期限空转。
    /// 控制端连入时 join 会叫醒管理线程，过期的检查马上补做。
    fn next_check(&self, connected: bool) -> Option<Instant> {
        self.next.filter(|_| connected)
    }

    /// 在 `now` 查完了：`modes` 是子进程看到的之前、之后的模式（查不了为 `None`），`want` 是要的。返回它的模式
    /// 变过没有（子进程换过，或者和上次查完时不一样）：变过的话在这之前打开的采集要重开
    fn checked(&mut self, now: Instant, want: Mode, modes: Option<(Mode, Mode)>) -> bool {
        self.checks += 1;
        let Some((before, after)) = modes else {
            self.next = (self.checks < MODE_CHECKS).then(|| now + SETTLE);
            return false;
        };
        let changed = before != after || self.last.is_some_and(|m| m != before);
        self.last = Some(after);
        // 系统换完了（自己在了一会儿），要的模式也没被换掉：这一段不用再查
        let settled = before == want && now.duration_since(self.since) >= SETTLE;
        self.next = (!settled && self.checks < MODE_CHECKS).then(|| now + SETTLE);
        changed
    }
}

/// 查一次虚拟显示器的模式（见 [`ModeWatch`]、模块说明）：不是建它时的就换回去。显示器列表里照它现在的像素大小；
/// 模式变过的话重开采集它的流、会话重新列出显示器
fn follow_mode(vd: &VirtualDisplay, watch: &mut ModeWatch) {
    let want = vd.shape.mode();
    let modes = check_mode(vd.id, want)
        .inspect_err(|e| warn!(id = vd.id, "can't check the virtual display's mode: {e:#}"))
        .ok();
    let changed = watch.checked(Instant::now(), want, modes);
    let Some((before, after)) = modes else {
        return;
    };
    let check = watch.checks;
    if after == want {
        info!(id = vd.id, %before, mode = %after, check, "virtual display mode");
    } else {
        warn!(
            id = vd.id,
            %before,
            mode = %after,
            wanted = %want,
            check,
            "the virtual display keeps a mode it wasn't created with: capturing it as it is"
        );
    }
    // 查了 MODE_CHECKS 次还不对：这一段照它现在的采集
    if watch.next.is_none() && before != want {
        warn!(id = vd.id, check, "gave up on the virtual display's mode");
    }
    if changed {
        MODE_GEN.fetch_add(1, Ordering::Relaxed);
    }
    if set_pixels(vd.id, after.pixels) || changed {
        bump();
    }
}

/// 内建屏熄灭时，CoreGraphics 可能暂时查不到 WindowServer 仍保留的镜像关系（#339）。
/// 重试和合盖监听要依据同一次采样判断。
struct StandbyMirror {
    builtin: CGDirectDisplayID,
    of: CGDirectDisplayID,
    asleep: bool,
}

impl StandbyMirror {
    fn read(id: CGDirectDisplayID, builtin: CGDirectDisplayID) -> Self {
        Self {
            builtin,
            of: CGDisplayMirrorsDisplay(id),
            asleep: CGDisplayIsAsleep(builtin),
        }
    }

    /// 只有亮着且持续没在镜像里才重试。熄屏期间重设镜像可能卡住十秒，唤醒后重新等系统放回镜像。
    fn retry(&self, since: &mut Option<Instant>, now: Instant) -> bool {
        if self.asleep || self.of != 0 {
            *since = None;
            return false;
        }
        if now.duration_since(*since.get_or_insert(now)) < SETTLE {
            return false;
        }
        *since = None;
        true
    }

    /// 熄屏时的 0 只能延续同一对屏的监听，不能把镜像失败或独立扩展屏当成预备镜像。
    fn confirmed(&self, watched: Option<CGDirectDisplayID>) -> bool {
        self.of == self.builtin || (self.asleep && self.of == 0 && watched == Some(self.builtin))
    }
}

/// 虚拟显示器（预备着，或者补着屏）。撤屏、重建时不能把旧屏的监听和重试时间带给新屏。
struct Filling {
    lid_watch: Option<(CGDirectDisplayID, lid::Watch)>,
    unmirrored_since: Option<Instant>,
    display: VirtualDisplay,
    custom: bool,
    _running: power::Running,
}

impl Filling {
    fn follow_standby(&mut self, standby: Option<CGDirectDisplayID>, ready: bool, now: Instant) {
        let Some(builtin) = standby else {
            self.lid_watch = None;
            self.unmirrored_since = None;
            return;
        };
        let id = self.display.id;
        let mut state = StandbyMirror::read(id, builtin);
        if state.retry(&mut self.unmirrored_since, now) {
            mirror(id, builtin);
            bump();
            state = StandbyMirror::read(id, builtin);
        }
        let watched = self.lid_watch.as_ref().map(|&(b, _)| b);
        if !ready || !state.confirmed(watched) {
            self.lid_watch = None;
        } else if let Some((b, watch)) = &mut self.lid_watch {
            *b = builtin;
            watch.sample(state.asleep);
        } else {
            // 第一次订阅期间可能刚好熄屏，注册好通知后再读一次。
            let watch = lid::Watch::new();
            watch.sample(CGDisplayIsAsleep(builtin));
            self.lid_watch = Some((builtin, watch));
        }
    }
}

pub(super) fn spawn() {
    if let Err(e) = std::thread::Builder::new()
        .name("airhand-virtual-display".into())
        .spawn(run)
    {
        warn!("can't start the virtual display manager: {e}");
        HUB.wants.lock().unwrap().running = false;
    }
}

/// 接着的显示器里能用的（不算虚拟显示器 `ours`；合着盖子时不算内建的）
fn usable_displays(
    online: &[CGDirectDisplayID],
    ours: Option<CGDirectDisplayID>,
    lid: bool,
) -> Vec<CGDirectDisplayID> {
    online
        .iter()
        .copied()
        .filter(|&id| Some(id) != ours && !(lid && CGDisplayIsBuiltin(id)))
        .collect()
}

/// 防窥（见 [`super::curtain`]）：要开着就打开，不要了就关掉（恢复原样）；黑窗口盖上了才算开着
fn follow_privacy(curtain: &mut Option<(Curtain, Instant)>, wanted: bool, now: Instant) {
    if !wanted {
        *curtain = None;
    } else if curtain.is_none() {
        match Curtain::start() {
            Ok(c) => *curtain = Some((c, now)),
            Err(e) => super::fail(crate::host::capture::wire_detail(&e)),
        }
    }
    if let Some((c, since)) = curtain
        && !c.ready()
        && now.duration_since(*since) > COVER_WAIT
    {
        *curtain = None;
        super::fail("the black windows over the local displays didn't show up".into());
    }
    let on = curtain.as_ref().is_some_and(|(c, _)| c.ready());
    let mut w = HUB.wants.lock().unwrap();
    if w.on != on {
        w.on = on;
        if on {
            info!("privacy mode is on");
        }
    }
    super::publish(&w);
}

fn run() {
    info!("virtual display manager started");
    // 这个 macOS 上建不建得了虚拟显示器（建不了的话这个线程只管防窥）
    let can_create = usable();
    let mut curtain: Option<(Curtain, Instant)> = None;
    let mut filling: Option<Filling> = None;
    // 本机能用的显示器从什么时候起一直在
    let mut usable_since: Option<Instant> = None;
    let mut retry_at: Option<Instant> = None;
    // 上一轮的盖子、主显示器：变了就告诉会话
    let mut last_layout: Option<(bool, CGDirectDisplayID)> = None;
    let mut ac = (true, None::<Instant>);
    // 虚拟显示器自己在的时候查它的模式（见 `ModeWatch`）；不是自己在的时候为 `None`
    let mut mode_watch: Option<ModeWatch> = None;
    loop {
        let now = Instant::now();
        let lid_state = macos::lid_state();
        let lid = lid_state == Some(true);
        if lid && filling.as_ref().is_some_and(|f| f.lid_watch.is_some()) {
            lid::closed();
        }
        // 不在合盖回调也要用的锁里问系统。
        let can = curtain::usable();
        let (sessions, connected, ready, stopping, privacy, extend, extension, placement_pending) = {
            let mut w = HUB.wants.lock().unwrap();
            // "辅助功能"权限可能在会话中途给了、收回了
            if w.curtain != can {
                w.curtain = can;
                super::publish(&w);
            }
            let privacy = w.privacy(now) && !w.stopping;
            (
                w.sessions(now),
                !w.sessions.is_empty(),
                w.ready,
                w.stopping,
                privacy,
                w.extending() && !w.stopping && !privacy,
                w.extension_layout,
                w.placement_pending,
            )
        };
        follow_privacy(&mut curtain, privacy, now);
        let ours = filling.as_ref().map(|f| f.display.id);
        // 合上、打开盖子：系统把主显示器换成了虚拟显示器、又换回来了，会话马上重新列出显示器
        let layout = (lid, CGMainDisplayID());
        if last_layout.is_some_and(|l| l != layout) {
            bump();
        }
        last_layout = Some(layout);
        if ac.1.is_none_or(|t| now.duration_since(t) >= AC_CHECK) {
            ac = (power::on_ac(), Some(now));
        }
        let online = macos::online_display_ids();
        // 系统把它撤掉了（例如 WindowServer 重启）：重新建
        if let Some(id) = ours
            && !online.contains(&id)
        {
            warn!(id, "the virtual display went away");
            filling = None;
            bump();
        }
        let ours = filling.as_ref().map(|f| f.display.id);
        let usable = usable_displays(&online, ours, lid);
        let builtin = online
            .iter()
            .copied()
            .find(|&id| Some(id) != ours && CGDisplayIsBuiltin(id));
        let external = online
            .iter()
            .any(|&id| Some(id) != ours && !CGDisplayIsBuiltin(id));
        // 预备（见模块说明）：开着盖子的笔记本、接着电源、没接别的显示器
        let standby = match builtin {
            Some(b) if !extend && lid_state == Some(false) && ac.0 && !external => Some(b),
            _ => None,
        };
        let fill = usable.is_empty();
        // 本机的主显示器（不是主显示器的话随便一块能用的）的样子：虚拟显示器照着它建。都读不到（合着盖子）时照着
        // 最近看到的；什么都没见过的话读合着的内建显示器的，还读不到才是 1080p（见模块说明）
        let main = usable.iter().copied().find(|&id| CGDisplayIsMain(id));
        let seen = main
            .into_iter()
            .chain(usable.iter().copied())
            .find_map(shape_of);
        let shape = {
            let mut last = SEEN.lock().unwrap();
            if seen.is_some() {
                *last = seen;
            }
            last.or_else(|| builtin.and_then(shape_of))
                .unwrap_or_default()
        };
        if fill {
            usable_since = None;
        } else {
            usable_since.get_or_insert(now);
        }
        // 有会话：预备、补屏；只是开着"不自动睡眠"：预备，合上盖子之后留着系统换上去的那块（合盖之后再建的没有画面，
        // 不建）
        let wanted = can_create
            && !stopping
            && (extend
                || (sessions && (fill || standby.is_some()))
                || (ready && (standby.is_some() || (fill && filling.is_some()))));
        // 预备屏可能已镜像着内建屏。不能在镜像组里原地改模式；有本机屏时才可撤掉重建。
        let custom = extension.filter(|_| extend && !fill);
        let shape = custom.map_or(shape, |layout| Shape::extension(layout.size));
        if wanted
            && !fill
            && filling.as_ref().is_some_and(|f| {
                (custom.is_some() || f.custom) && f.display.shape.mode() != shape.mode()
            })
        {
            filling = None;
            mode_watch = None;
            // 旧屏和新屏使用同一个身份，等 WindowServer 处理完撤屏再建。
            retry_at = Some(now + WATCH);
            bump();
        } else if wanted
            && !fill
            && let Some(f) = &mut filling
        {
            // 尺寸恰好相同，直接复用。交回预备策略后不要再跟着本机分辨率重建镜像。
            f.custom = custom.is_some();
        }
        match (&filling, wanted) {
            // 照着现在看到的本机显示器建；读不到的话（没见过这样的，兜底）照着最近看到的，什么都没见过才是 1080p：
            // 有画面总比合上盖子之后黑屏强（见模块说明）
            (None, true) if retry_at.is_none_or(|t| now >= t) => {
                match VirtualDisplay::create(shape) {
                    // 注意：tracing 的宏里 `display` 是它自己的函数名，变量换个名字
                    Ok(vd) => {
                        let (w, h) = shape.pixels();
                        info!(
                            id = vd.id,
                            w,
                            h,
                            hidpi = shape.hidpi,
                            // 照着现在看到的本机显示器（不是的话是最近看到的、1080p）
                            seen = seen.is_some(),
                            lid_closed = lid,
                            standby = standby.is_some(),
                            "virtual display created"
                        );
                        // 预备着：镜像内建的显示器，本机、控制端都看不出来（见模块说明）
                        if let Some(b) = standby
                            && !CGDisplayIsAsleep(b)
                        {
                            mirror(vd.id, b);
                        }
                        filling = Some(Filling {
                            lid_watch: None,
                            unmirrored_since: None,
                            display: vd,
                            custom: custom.is_some(),
                            _running: power::keep_running(),
                        });
                        retry_at = None;
                        bump();
                    }
                    Err(e) => {
                        warn!("{e:#}");
                        if extend {
                            super::fail_extension();
                        }
                        retry_at = Some(now + RETRY);
                    }
                }
            }
            (Some(_), false) => {
                // 本机的显示器回来了（又不用预备，例如用着电池、接上了显示器）：等它稳定了再撤；
                // 会话都结束了（也等过了重连）、要退出了：马上撤
                let settled = usable_since.is_some_and(|t| now.duration_since(t) >= SETTLE);
                if stopping || !(sessions || ready) || settled {
                    info!("removing the virtual display");
                    filling = None;
                    bump();
                }
            }
            // 扩展屏复用预备好的虚拟显示器，拿出镜像才是独立桌面；关闭后恢复下面的预备策略
            (Some(f), true) if extend && CGDisplayMirrorsDisplay(f.display.id) != 0 => {
                mirror(f.display.id, 0);
                bump();
            }
            _ => {}
        }
        if let Some(f) = &mut filling {
            f.follow_standby(standby, ready && !stopping, now);
        }
        // 自己在（合上了盖子、补着屏，不在镜像里）：系统换上的是它记着的模式，查一查（见模块说明）。开着盖子预备着
        // 的时候不查、不换：在镜像里换模式内建的显示器会一直撕裂
        let alone = filling
            .as_ref()
            .filter(|f| standby.is_none() && CGDisplayMirrorsDisplay(f.display.id) == 0);
        let mut mode_next = None;
        match alone {
            None => mode_watch = None,
            Some(f) => {
                if mode_watch.as_ref().is_none_or(|w| w.id != f.display.id) {
                    mode_watch = Some(ModeWatch::new(f.display.id, now));
                }
                if let Some(w) = mode_watch.as_mut()
                    && let Some(at) = w.next_check(connected)
                {
                    if now >= at {
                        follow_mode(&f.display, w);
                    }
                    mode_next = w.next;
                }
                if placement_pending
                    && let Some(layout) = custom
                    && main.is_some()
                    && position_extension(f.display.id, &usable, layout)
                {
                    HUB.wants.lock().unwrap().placed(layout);
                }
            }
        }
        if filling.is_none() && curtain.is_none() {
            // 没事可做了：退出（下一个会话加入、打开"不自动睡眠"时再启动）。台式机上预备不用管。
            // 在锁里看，免得和 join、set_ready、打开防窥错过
            let mut w = HUB.wants.lock().unwrap();
            let laptop = lid_state.is_some() && can_create;
            let now = Instant::now();
            if w.stopping || (!w.sessions(now) && !w.privacy(now) && !(w.ready && laptop)) {
                w.running = false;
                w.on = false;
                super::publish(&w);
                HUB.wake.notify_all();
                break;
            }
        }
        let starting = curtain.as_ref().is_some_and(|(c, _)| !c.ready());
        let period = if starting {
            STARTING
        } else if sessions || curtain.is_some() {
            WATCH
        } else {
            WATCH_READY
        };
        // 到了该查模式的时候就醒，不多等一轮
        let mode_due = mode_next.map(|t| t.saturating_duration_since(Instant::now()));
        wait(mode_due.map_or(period, |d| d.min(period)));
    }
    info!("virtual display manager stopped");
}

/// 等 `period`，有人叫醒（会话加入、离开，要退出了）就提前回来
fn wait(period: Duration) {
    let mut w = HUB.wants.lock().unwrap();
    if !w.poked && !w.stopping {
        w = HUB
            .wake
            .wait_timeout_while(w, period, |w| !w.poked && !w.stopping)
            .unwrap()
            .0;
    }
    w.poked = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 真建虚拟显示器的测试一个一个来：同一个身份同时建两块会失败
    static HARDWARE: Mutex<()> = Mutex::new(());

    /// 测试时子进程（[`helper_command`]）的参数
    pub(super) const HELPER_ARGS: &str = "AIRHAND_TEST_VIRTUAL_DISPLAY_MODE";

    /// 测试时的子进程（见 [`helper_command`]）：没有参数的话什么也不做
    #[test]
    #[ignore = "the helper process of the tests that check modes"]
    fn mode_helper() {
        if let Ok(args) = std::env::var(HELPER_ARGS) {
            let args: Vec<String> = args.split_whitespace().map(String::from).collect();
            helper(&args);
        }
    }

    /// 子进程报告的模式：前后有别的输出（测试框架的）也找得到；不对的不算
    #[test]
    fn parses_the_helper_report() {
        let hidpi = Mode {
            points: (1512, 982),
            pixels: (3024, 1964),
        };
        let low = Mode {
            points: (1512, 982),
            pixels: (1512, 982),
        };
        let out = format!(
            "\nrunning 1 test\n{}\ntest mode_helper ... ok\n",
            report(low, hidpi)
        );
        assert_eq!(parse_report(&out), Some((low, hidpi)));
        assert_eq!(parse_report("running 1 test\n"), None);
        assert_eq!(parse_report(&format!("{REPORT} 1 2 3 4 5 6 7")), None);
        assert_eq!(parse_report(&format!("{REPORT} 1 2 3 4 5 6 7 x")), None);
        assert_eq!(low.to_string(), "1512x982 (1512x982 px)");
    }

    const HIDPI: Mode = Mode {
        points: (1470, 956),
        pixels: (2940, 1912),
    };
    const LOW: Mode = Mode {
        points: (1470, 956),
        pixels: (1470, 956),
    };
    /// issue #40：系统退回的第一个模式
    const FIRST: Mode = Mode {
        points: (800, 520),
        pixels: (800, 520),
    };

    /// 在 `watch.since` 之后 `at` 查完
    fn check(watch: &mut ModeWatch, at: Duration, modes: Option<(Mode, Mode)>) -> bool {
        watch.checked(watch.since + at, HIDPI, modes)
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// #339：熄屏后虚拟屏的镜像目标从 1 变成 0，约 42 秒后合盖。期间不能撤掉合盖监听或重设镜像。
    #[test]
    fn keeps_only_the_confirmed_standby_mirror_while_asleep() {
        let now = Instant::now();
        let mut since = None;
        let mut mirror = StandbyMirror {
            builtin: 1,
            of: 1,
            asleep: false,
        };
        assert!(mirror.confirmed(None));
        assert!(!mirror.retry(&mut since, now));
        mirror.of = 0;
        mirror.asleep = true;
        for i in 1..=21 {
            assert!(mirror.confirmed(Some(1)));
            assert!(!mirror.retry(&mut since, now + WATCH_READY * i));
        }
        assert_eq!(since, None);
        assert!(!mirror.confirmed(None), "从没确认过镜像");
        assert!(!mirror.confirmed(Some(2)), "不是原来的内建屏");
        mirror.of = 2;
        assert!(!mirror.confirmed(Some(1)), "明确镜像着别的屏");
    }

    #[test]
    fn waits_for_a_fresh_settle_interval_after_display_wake() {
        let now = Instant::now();
        let mut since = None;
        let mut mirror = StandbyMirror {
            builtin: 1,
            of: 0,
            asleep: false,
        };
        assert!(!mirror.confirmed(Some(1)));
        assert!(!mirror.retry(&mut since, now));
        mirror.asleep = true;
        assert!(!mirror.retry(&mut since, now + SETTLE));
        assert_eq!(since, None);
        mirror.asleep = false;
        let wake = now + SETTLE * 2;
        assert!(!mirror.retry(&mut since, wake));
        assert!(mirror.retry(&mut since, wake + SETTLE));
        assert_eq!(since, None);
        mirror.of = 1;
        assert!(!mirror.retry(&mut since, wake + SETTLE * 2));
        assert!(mirror.confirmed(None));
    }

    #[test]
    fn suspends_mode_checks_until_a_controller_connects() {
        let since = Instant::now();
        let mut w = ModeWatch::new(7, since);
        assert_eq!(w.next_check(false), None);
        assert_eq!(w.checks, 0);
        assert_eq!(w.next_check(true), Some(since + MODE_FIRST));
        check(&mut w, ms(900), Some((FIRST, HIDPI)));
        assert_eq!(w.next_check(false), None);
        assert_eq!(w.checks, 1);
        assert_eq!(w.next_check(true), Some(since + ms(900) + SETTLE));
        check(&mut w, ms(6000), Some((HIDPI, HIDPI)));
        assert_eq!(w.next_check(true), None);
    }

    /// 合上盖子时系统换上了别的模式：马上换回来、重开采集，过一会儿再看一眼没被换掉就不再查
    #[test]
    fn switches_back_then_confirms() {
        let since = Instant::now();
        let mut w = ModeWatch::new(7, since);
        assert_eq!(w.next_check(true), Some(since + ms(500)));
        assert!(
            check(&mut w, ms(900), Some((FIRST, HIDPI))),
            "换过，要重开采集"
        );
        assert_eq!(w.next, Some(since + ms(900) + SETTLE));
        assert!(!check(&mut w, ms(3300), Some((HIDPI, HIDPI))));
        assert_eq!(w.next, None);
        assert_eq!(w.checks, 2);
    }

    /// 系统换上的就是要的：自己在了一会儿之后再确认一次（第一次可能查早了）
    #[test]
    fn confirms_once_settled() {
        let since = Instant::now();
        let mut w = ModeWatch::new(7, since);
        assert!(!check(&mut w, ms(900), Some((HIDPI, HIDPI))));
        assert!(w.next.is_some(), "还没过 SETTLE：再看一眼");
        // 查早了：系统之后才换上记着的 1x
        assert!(check(&mut w, ms(3300), Some((LOW, HIDPI))));
        assert!(w.next.is_some(), "换过：再看一眼");
        assert!(!check(&mut w, ms(5700), Some((HIDPI, HIDPI))));
        assert_eq!(w.next, None);
    }

    /// 两次之间系统自己换了模式：之前打开的采集也要重开
    #[test]
    fn notices_changes_between_checks() {
        let since = Instant::now();
        let mut w = ModeWatch::new(7, since);
        // 换不过去，照它现在的采集
        assert!(!check(&mut w, ms(900), Some((LOW, LOW))));
        assert!(
            check(&mut w, ms(3300), Some((HIDPI, HIDPI))),
            "系统自己换了"
        );
        assert_eq!(w.next, None);
    }

    /// 一直换不过去、子进程出错：最多查 MODE_CHECKS 次
    #[test]
    fn gives_up_after_a_few_checks() {
        let since = Instant::now();
        let mut w = ModeWatch::new(7, since);
        let mut at = MODE_FIRST;
        for i in 1..=MODE_CHECKS {
            let modes = (i != 2).then_some((LOW, LOW));
            check(&mut w, at, modes);
            assert_eq!(w.next.is_some(), i < MODE_CHECKS, "第 {i} 次");
            at += SETTLE;
        }
    }

    #[test]
    fn extension_uses_the_controllers_pixels_not_retina_points() {
        let shape = Shape::extension(airhand_proto::handshake::ExtensionResolution {
            width: 1179,
            height: 2556,
        });
        assert_eq!(shape.pixels(), (1179, 2556));
        assert_eq!(shape.mode().points, shape.pixels());
    }

    /// 照着本机的显示器：Retina 屏用 HiDPI（点），普通屏用像素；读不出物理尺寸时按 110 PPI 估
    #[test]
    fn shape_follows_the_local_display() {
        let retina = Shape::of((1440.0, 900.0), (2880, 1800), (286.9, 179.3));
        assert_eq!(
            retina,
            Shape {
                width: 1440,
                height: 900,
                hidpi: true,
                mm: (286.9, 179.3)
            }
        );
        assert_eq!(retina.pixels(), (2880, 1800));
        // 要的是 HiDPI 的模式，不是同样点数的 1x 的
        assert_eq!(
            retina.mode(),
            Mode {
                points: (1440, 900),
                pixels: (2880, 1800)
            }
        );
        let plain = Shape::of((1920.0, 1080.0), (1920, 1080), (0.0, 0.0));
        assert!(!plain.hidpi);
        assert_eq!(plain.pixels(), (1920, 1080));
        assert_eq!(plain.mode().points, plain.mode().pixels);
        assert!((plain.mm.0 - 443.3).abs() < 0.1, "{:?}", plain.mm);
        // 缩放过的 Retina 屏（"看起来像" 1470x956）
        let scaled = Shape::of((1470.0, 956.0), (2940, 1912), (300.0, 195.0));
        assert_eq!(
            (scaled.width, scaled.height, scaled.hidpi),
            (1470, 956, true)
        );
        // 竖着放的：显示模式是横着的，照桌面上的样子转过来
        assert_eq!(orient((2560u32, 1440u32), true), (1440, 2560));
        assert_eq!(orient((1440.0, 2560.0), true), (1440.0, 2560.0));
        assert_eq!(orient((286.0, 179.0), false), (286.0, 179.0));
    }

    /// 直接读显示模式（熄着屏的也读得到）：亮着的显示器读出来和显示器列表里的一样
    #[test]
    fn reads_shapes_like_the_display_list() {
        for d in macos::displays() {
            // 本进程的虚拟显示器读不到显示模式；转过的显示器列表里的像素没转
            if pixels(d.id).is_some() || objc2_core_graphics::CGDisplayRotation(d.id) != 0.0 {
                continue;
            }
            let mm = CGDisplayScreenSize(d.id);
            let listed = Shape::of(
                (d.points_w, d.points_h),
                (d.width, d.height),
                (mm.width, mm.height),
            );
            assert_eq!(shape_of(d.id), Some(listed), "{d:?}");
        }
    }

    /// 合着盖子时内建的显示器不算；补屏的虚拟显示器自己也不算
    #[test]
    fn closed_lid_hides_the_built_in_display() {
        let online = macos::online_display_ids();
        let builtin: Vec<_> = online
            .iter()
            .copied()
            .filter(|&id| CGDisplayIsBuiltin(id))
            .collect();
        assert_eq!(usable_displays(&online, None, false), online);
        let closed = usable_displays(&online, None, true);
        assert!(closed.iter().all(|id| !builtin.contains(id)));
        if let Some(&first) = online.first() {
            assert!(!usable_displays(&online, Some(first), false).contains(&first));
        }
    }

    /// 建一块虚拟显示器，看它出现在显示器列表里、大小对；丢掉之后没了。会在本机多出一块显示器（2 秒）。
    /// `cargo test --lib creates_a_virtual_display -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn creates_a_virtual_display() {
        let _one = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(usable(), "这个 macOS 上建不了虚拟显示器");
        let shape = Shape {
            width: 1280,
            height: 800,
            hidpi: true,
            mm: (286.0, 179.0),
        };
        let vd = VirtualDisplay::create(shape).expect("建虚拟显示器");
        let id = vd.id;
        std::thread::sleep(Duration::from_millis(500));
        let listed = macos::displays().into_iter().find(|d| d.id == id);
        println!("{listed:#?}");
        let d = listed.expect("虚拟显示器不在列表里");
        assert_eq!((d.width, d.height), (2560, 1600));
        assert_eq!((d.points_w, d.points_h), (1280.0, 800.0));
        assert!(macos::online_display_ids().contains(&id));
        std::thread::sleep(Duration::from_millis(1500));
        drop(vd);
        std::thread::sleep(Duration::from_millis(500));
        assert!(!macos::online_display_ids().contains(&id), "丢掉之后还在");
        assert_eq!(pixels(id), None);
    }

    /// 预备：照着内建的显示器建一块，镜像它；显示器列表里看不到它，内建的显示器大小不变。本机屏幕会闪一下。
    /// `cargo test --lib mirrors_the_built_in_display -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn mirrors_the_built_in_display() {
        let _one = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(builtin) = macos::online_display_ids()
            .into_iter()
            .find(|&id| CGDisplayIsBuiltin(id))
        else {
            println!("没有内建的显示器");
            return;
        };
        let before = macos::displays();
        let vd = VirtualDisplay::create(shape_of(builtin).expect("内建的显示器的样子"))
            .expect("建虚拟显示器");
        mirror(vd.id, builtin);
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(CGDisplayMirrorsDisplay(vd.id), builtin);
        let during = macos::displays();
        println!("{during:#?}");
        assert_eq!(during, before, "镜像时显示器列表、内建显示器的大小都不该变");
        drop(vd);
        std::thread::sleep(Duration::from_millis(500));
    }

    /// issue #40：系统记着的是 1x 的模式的话，照 HiDPI 建的虚拟显示器自己在的时候（合上盖子之后）也是 1x 的；子进程
    /// 换回来，系统也记住了。合上盖子换成"自己在"：把它拿出镜像（系统可能照它记着的放进了镜像）。会在本机多出一块
    /// 显示器、闪几下（10 秒左右）。
    /// `cargo test --lib fixes_the_mode_macos_remembered -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn fixes_the_mode_macos_remembered() {
        let _one = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(usable(), "这个 macOS 上建不了虚拟显示器");
        let shape = Shape {
            width: 1280,
            height: 800,
            hidpi: true,
            mm: (286.0, 179.0),
        };
        let want = shape.mode();
        let low = Mode {
            points: want.points,
            pixels: want.points,
        };
        let alone = || {
            let vd = VirtualDisplay::create(shape).expect("建虚拟显示器");
            std::thread::sleep(Duration::from_millis(1000));
            if CGDisplayMirrorsDisplay(vd.id) != 0 {
                mirror(vd.id, 0);
                std::thread::sleep(Duration::from_millis(1000));
            }
            assert_eq!(CGDisplayMirrorsDisplay(vd.id), 0, "拿不出镜像");
            vd
        };
        // 弄成用户那边的样子：系统记着 1x 的
        let vd = alone();
        assert_eq!(check_mode(vd.id, low).expect("换成 1x").1, low);
        drop(vd);
        std::thread::sleep(Duration::from_millis(1000));
        // 照 HiDPI 建，系统换上的是记着的 1x；换回来
        let vd = alone();
        let (before, after) = check_mode(vd.id, want).expect("换回 HiDPI");
        println!("{before} -> {after}");
        assert_eq!(before, low, "系统没换上记着的 1x（复现不了）");
        assert_eq!(after, want);
        drop(vd);
        std::thread::sleep(Duration::from_millis(1000));
        // 系统记住了：再建直接是 HiDPI 的
        let vd = alone();
        let (before, _) = check_mode(vd.id, want).expect("看模式");
        assert_eq!(before, want, "系统没记住换回来的");
        drop(vd);
        std::thread::sleep(Duration::from_millis(500));
    }
}
