//! macOS 被控端的公共部分：系统权限、显示器枚举、笔记本的盖子、锁屏状态、CoreMedia 时间换算、线程优先级。
//!
//! macOS 上采集屏幕 / 系统声音需要"屏幕与系统录音"权限，注入键鼠需要"辅助功能"权限，
//! 都只能由本机用户在"系统设置 → 隐私与安全性"里授予。启动时先申请录屏，获准后再申请辅助功能；
//! 没有授权时托盘菜单里会一直提示，并且可以直接打开对应的设置页面。

use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;
use std::time::Instant;

use airhand_proto::session::DisplayInfo;
use anyhow::{Result, anyhow};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayIsMain,
    CGDisplayMirrorsDisplay, CGDisplayMode, CGError, CGGetActiveDisplayList,
    CGGetOnlineDisplayList, CGSessionCopyCurrentDictionary,
};
use objc2_core_media::{CMClock, CMTime, CMTimeFlags};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

/// `io_object_t`
type IoObject = u32;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    /// 返回的字典交给 `IOServiceGetMatchingService`（它负责释放）
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> IoObject;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> Option<NonNull<CFType>>;
}

/// 被控端需要的系统权限是否已经授予。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    /// 屏幕与系统录音（采集画面和声音）
    pub screen: bool,
    /// 辅助功能（注入键盘和鼠标）
    pub input: bool,
}

pub fn permissions() -> Permissions {
    Permissions {
        screen: screen_allowed(),
        input: input_allowed(),
    }
}

/// 能否采集屏幕和系统声音
pub fn screen_allowed() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// 能否注入键盘和鼠标事件
pub fn input_allowed() -> bool {
    unsafe { AXIsProcessTrusted() != 0 || CGPreflightPostEventAccess() }
}

/// 等 AppKit 处理完启动事件再请求。部分系统上只调 CGRequestScreenCaptureAccess
/// 并不会把 App 列在“屏幕与系统录音”里，未获授权时再用实际采集所用的 ScreenCaptureKit 请求。
/// `next` 只表示请求已经发出（包括被拒绝或超时），不表示用户已经处理了系统提示。
pub fn request_screen_then(next: impl FnOnce() + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        if screen_allowed() || unsafe { CGRequestScreenCaptureAccess() } {
            next();
        } else {
            super::sck::request_access(next);
        }
    });
}

/// 录屏请求可能立刻返回拒绝，系统提示却还在等人操作。启动时只在第一次确认
/// 录屏已授权后决定是否提示辅助功能；之后用户撤销权限时不再自动弹窗。
#[derive(Default)]
pub struct StartupPrompt {
    screen_seen: bool,
}

impl StartupPrompt {
    pub fn should_request_input(&mut self, granted: Permissions) -> bool {
        if !granted.screen || self.screen_seen {
            return false;
        }
        self.screen_seen = true;
        !granted.input
    }
}

/// 在主线程上请求辅助功能。用户也可以不等录屏授权，主动点这一项的“打开设置”。
pub fn request_input_if_needed() {
    if crate::EXITING.load(std::sync::atomic::Ordering::Acquire) || input_allowed() {
        return;
    }
    unsafe {
        let key = &*(kAXTrustedCheckOptionPrompt as *const CFString);
        let options =
            CFDictionary::<CFString, CFBoolean>::from_slices(&[key], &[CFBoolean::new(true)]);
        AXIsProcessTrustedWithOptions(CFRetained::as_ptr(&options).as_ptr().cast());
    }
}

/// 系统设置里的隐私页面
#[derive(Debug, Clone, Copy)]
pub enum PrivacyPane {
    ScreenRecording,
    Accessibility,
}

/// 打开"系统设置 → 隐私与安全性"里对应的页面。
pub fn open_privacy_settings(pane: PrivacyPane) {
    match pane {
        // 用户主动点了“打开设置”：如果启动时没登记上，先重试再让系统设置加载列表。
        PrivacyPane::ScreenRecording => request_screen_then(|| open_pane("Privacy_ScreenCapture")),
        PrivacyPane::Accessibility => dispatch2::DispatchQueue::main().exec_async(|| {
            request_input_if_needed();
            open_pane("Privacy_Accessibility");
        }),
    }
}

fn open_pane(anchor: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
    // 在后台等 open 退出（不等的话会留下僵尸进程），不阻塞菜单事件
    std::thread::spawn(move || {
        if let Err(e) = std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
        {
            tracing::warn!("can't open System Settings: {e}");
        }
    });
}

/// 没有"屏幕与系统录音"权限，无法采集画面和声音。
///
/// 会话已经用 [`Notice::MissingPermissions`](airhand_proto::session::Notice::MissingPermissions)
/// 告诉控制端了，所以采集线程认出这个错误后不再把它当作采集失败发过去（见 [`super::missing_permission`]）。
#[derive(Debug)]
pub struct PermissionDenied;

impl std::fmt::Display for PermissionDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "the Screen & System Audio Recording permission isn't granted (System Settings → Privacy & Security)",
        )
    }
}

impl std::error::Error for PermissionDenied {}

pub fn check_screen_permission() -> Result<()> {
    if !screen_allowed() {
        return Err(PermissionDenied.into());
    }
    Ok(())
}

// ───────────────────────────── 显示器 ─────────────────────────────

/// 一个显示器。macOS 的全局坐标以"点"为单位（Retina 屏 1 点 = 2 像素），采集按物理像素。
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    pub id: CGDirectDisplayID,
    /// 在全局坐标系中的位置和大小（点，原点是主显示器左上角，y 向下）
    pub x: f64,
    pub y: f64,
    pub points_w: f64,
    pub points_h: f64,
    /// 物理像素
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

impl Display {
    /// 每点多少像素
    pub fn scale(&self) -> f64 {
        if self.points_w > 0.0 {
            self.width as f64 / self.points_w
        } else {
            1.0
        }
    }
}

/// 接着的显示器（亮着的、睡着的、镜像的都算）的编号。睡着的显示器可能不在 [`displays`] 里，但在这里
pub fn online_display_ids() -> Vec<CGDirectDisplayID> {
    let mut ids = [0 as CGDirectDisplayID; 32];
    let mut n = 0u32;
    if unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) }
        != CGError::Success
    {
        return Vec::new();
    }
    ids[..(n as usize).min(ids.len())].to_vec()
}

/// 列出所有显示器：主显示器排第一，其余按坐标从左到右。镜像显示器只算一个。
pub fn displays() -> Vec<Display> {
    let mut ids = [0 as CGDirectDisplayID; 32];
    let mut n = 0u32;
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) }
        != CGError::Success
    {
        return Vec::new();
    }
    let mut list: Vec<Display> = ids[..(n as usize).min(ids.len())]
        .iter()
        .filter(|&&id| CGDisplayMirrorsDisplay(id) == 0)
        .map(|&id| {
            let b = CGDisplayBounds(id);
            // 本进程建的虚拟显示器在本进程里读不到显示模式（别的进程读得到）：用管理线程给的大小（建它时定的，或者
            // 子进程看到的，见 virtual_display::mac）
            let (pw, ph) = super::virtual_display::pixels(id)
                .map(|(w, h)| (w as usize, h as usize))
                .or_else(|| {
                    let mode = CGDisplayCopyDisplayMode(id)?;
                    Some((
                        CGDisplayMode::pixel_width(Some(&mode)),
                        CGDisplayMode::pixel_height(Some(&mode)),
                    ))
                })
                .filter(|&(w, h)| w > 0 && h > 0)
                .unwrap_or((b.size.width as usize, b.size.height as usize));
            Display {
                id,
                x: b.origin.x,
                y: b.origin.y,
                points_w: b.size.width,
                points_h: b.size.height,
                width: pw as u32,
                height: ph as u32,
                primary: CGDisplayIsMain(id),
            }
        })
        .filter(|d| d.width > 0 && d.height > 0)
        .collect();
    list.sort_by(|a, b| {
        (!a.primary, a.x, a.y)
            .partial_cmp(&(!b.primary, b.x, b.y))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if !list.iter().any(|d| d.primary)
        && let Some(first) = list.first_mut()
    {
        first.primary = true;
    }
    list
}

/// 第 `index` 个显示器（与 [`displays`] 的顺序一致）。
pub fn display(index: u8) -> Result<Display> {
    displays()
        .into_iter()
        .nth(index as usize)
        .ok_or_else(|| anyhow!("display {index} doesn't exist"))
}

/// 发给控制端的显示器列表：位置是全局坐标（点），宽高是采集的物理像素。
pub fn display_infos() -> Vec<DisplayInfo> {
    displays()
        .into_iter()
        .enumerate()
        .map(|(i, d)| DisplayInfo {
            index: i as u8,
            name: if d.primary {
                "Main".into()
            } else {
                format!("Display {}", d.id)
            },
            x: d.x.round() as i32,
            y: d.y.round() as i32,
            width: d.width,
            height: d.height,
            primary: d.primary,
        })
        .collect()
}

// ───────────────────────────── 盖子 ─────────────────────────────

/// 读盖子状态、订阅合盖通知共用。电源管理的根节点一直都在，取一次就够了（不释放）。
pub(super) fn power_root() -> IoObject {
    static ROOT: OnceLock<IoObject> = OnceLock::new();
    *ROOT.get_or_init(|| unsafe {
        IOServiceGetMatchingService(0, IOServiceMatching(c"IOPMrootDomain".as_ptr()))
    })
}

/// 笔记本的盖子合着没有：`IOPMrootDomain` 的 `AppleClamshellState`。没有盖子（台式机）、读不出来时是 `None`。
///
/// 合着盖子时内建的显示器用不了：系统把它关掉，叫醒它也只是在盖子后面亮 10 秒又关掉（采集跟着断一次，
/// 见 `power::wake_display`）；补屏的虚拟显示器顶上（见 `virtual_display`）
pub fn lid_state() -> Option<bool> {
    let root = power_root();
    if root == 0 {
        return None;
    }
    let key = CFString::from_static_str("AppleClamshellState");
    let value = unsafe { IORegistryEntryCreateCFProperty(root, &key, std::ptr::null(), 0) }?;
    let value = unsafe { CFRetained::from_raw(value) };
    value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
}

/// 笔记本的盖子合着（见 [`lid_state`]）
pub fn lid_closed() -> bool {
    lid_state() == Some(true)
}

// ───────────────────────────── 锁屏 ─────────────────────────────

/// 当前图形会话的信息里"屏幕锁着"的那一项。没有公开文档，但一直这样用：锁着时是 true，没锁时通常根本没有这一项
const SCREEN_IS_LOCKED: &str = "CGSSessionScreenIsLocked";

/// 屏幕锁着没有（锁屏界面、屏幕保护要了密码）。不在图形会话里（例如 SSH 里运行）时是 `None`。
/// 采集线程据此在锁屏、解锁时重新打开采集（见 `capture::sck`）
pub fn screen_locked() -> Option<bool> {
    let session = CGSessionCopyCurrentDictionary()?;
    // 键都是字符串，值是各种 CF 类型
    let session: CFRetained<CFDictionary<CFString, CFType>> =
        unsafe { CFRetained::cast_unchecked(session) };
    Some(is_locked(&session))
}

/// 会话信息里说屏幕锁着（没有这一项、不是布尔值都算没锁）
fn is_locked(session: &CFDictionary<CFString, CFType>) -> bool {
    session
        .get(&CFString::from_static_str(SCREEN_IS_LOCKED))
        .and_then(|v| v.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
        .unwrap_or(false)
}

// ───────────────────────────── 时间 ─────────────────────────────

/// CoreMedia 时间戳（ScreenCaptureKit 的画面帧和声音包都用主机时钟）对应的时刻。
pub fn instant_from_host_time(t: CMTime) -> Option<Instant> {
    if !t.flags.contains(CMTimeFlags::Valid) || t.timescale <= 0 {
        return None;
    }
    let now = unsafe { CMClock::host_time_clock().time() };
    let age = unsafe { now.seconds() - t.seconds() };
    crate::host::clock::ago(age)
}

/// 采集、编码、声音线程提到"用户交互"级别：Apple 芯片上不会被放到能效核上，延迟更稳定。
pub fn raise_thread_qos() {
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_input_prompt_waits_for_screen_and_only_runs_once() {
        let mut startup = StartupPrompt::default();
        let mut check = |screen, input| startup.should_request_input(Permissions { screen, input });
        assert!(!check(false, false)); // 录屏请求已返回，但还未授权
        assert!(!check(false, true));
        assert!(!check(false, false));
        assert!(check(true, false));
        assert!(!check(true, false));
        assert!(!check(false, false));
        assert!(!check(true, false));

        let mut startup = StartupPrompt::default();
        let mut check = |screen, input| startup.should_request_input(Permissions { screen, input });
        assert!(!check(true, true));
        assert!(!check(true, false)); // 已有权限，后来手动关闭
    }

    #[test]
    fn lists_displays() {
        let list = displays();
        println!("{list:#?}");
        // 在没有显示器的机器上（例如 CI）列表可以为空，但有的话主显示器一定排第一
        if let Some(first) = list.first() {
            assert!(first.primary);
            assert!(first.scale() >= 1.0);
            assert_eq!(display(0).unwrap(), *first);
        }
        assert!(display(200).is_err());
    }

    /// 盖子：笔记本上读得出来（跑测试的时候一般开着），台式机上没有
    #[test]
    fn lid() {
        let state = lid_state();
        println!("lid closed: {state:?}");
        assert_eq!(lid_closed(), state == Some(true));
        // 亮着的显示器都接着
        let online = online_display_ids();
        for d in displays() {
            assert!(online.contains(&d.id), "{d:?}");
        }
    }

    /// 会话信息里的锁屏标记：没有这一项、不是布尔值都算没锁
    #[test]
    fn lock_flag() {
        let key = CFString::from_static_str(SCREEN_IS_LOCKED);
        let other = CFString::from_static_str("kCGSessionOnConsoleKey");
        let yes: &CFType = CFBoolean::new(true);
        let no: &CFType = CFBoolean::new(false);
        let text = CFString::from_static_str("1");
        let dict = |k: &CFString, v: &CFType| CFDictionary::from_slices(&[k], &[v]);
        assert!(is_locked(&dict(&key, yes)));
        assert!(!is_locked(&dict(&key, no)));
        assert!(!is_locked(&dict(&other, yes)));
        assert!(!is_locked(&dict(&key, &text)));
        // 跑测试的电脑一般没锁着；没有图形会话时是 None
        println!("screen locked: {:?}", screen_locked());
    }

    /// "缺少权限"包在别的错误说明里也要认得出来（采集线程据此不把它当作采集失败）
    #[test]
    fn permission_error_is_recognized() {
        let e = anyhow::Error::from(PermissionDenied).context("opening the capture");
        assert!(crate::host::missing_permission(&e));
        assert!(!crate::host::missing_permission(&anyhow!(
            "SCStreamErrorDomain -3801"
        )));
    }

    #[test]
    fn host_time_conversion() {
        let now = unsafe { CMClock::host_time_clock().time() };
        // 100 ms 之前
        let earlier = unsafe { CMTime::new(now.value - now.timescale as i64 / 10, now.timescale) };
        let t = instant_from_host_time(earlier).unwrap();
        let ago = t.elapsed().as_secs_f64();
        assert!((0.099..0.11).contains(&ago), "{ago}");
        let invalid = CMTime {
            flags: CMTimeFlags(0),
            ..now
        };
        assert!(instant_from_host_time(invalid).is_none());
    }
}
