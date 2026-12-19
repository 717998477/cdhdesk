//! 熄屏后合盖（#102）：WindowServer 把睡着的预备镜像切成主屏时可能卡住。趁开盖时记下镜像和
//! 熄屏状态，合盖通知一到就请求唤醒一次。不能等管理线程下一轮，也不能在通知里同步查询 CoreGraphics。

use std::ffi::{c_char, c_void};
use std::ptr::{NonNull, null_mut};

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
};
use objc2_core_graphics::{CGDirectDisplayID, CGDisplayIsAsleep};
use objc2_foundation::{NSNotification, NSNotificationCenter};
use tracing::warn;

use super::{HUB, macos, power};

type Port = NonNull<c_void>;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IONotificationPortCreate(main_port: u32) -> Option<Port>;
    fn IONotificationPortSetDispatchQueue(port: Port, queue: &DispatchQueue);
    fn IONotificationPortDestroy(port: Port);
    fn IOServiceAddInterestNotification(
        port: Port,
        service: u32,
        interest: *const c_char,
        callback: extern "C" fn(*mut c_void, u32, u32, *mut c_void),
        context: *mut c_void,
        notification: *mut u32,
    ) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
}

/// `IOPM.h` 的 kIOPMMessageClamshellStateChange。合盖睡眠策略变化时也会发，只看 kClamshellStateBit。
extern "C" fn interest(_: *mut c_void, _: u32, message: u32, argument: *mut c_void) {
    const CLAMSHELL_CHANGED: u32 = (0x38 << 26) | (13 << 14) | 0x100;
    const CLOSED: usize = 1;
    if message == CLAMSHELL_CHANGED && argument as usize & CLOSED != 0 {
        closed();
    }
}

/// 注册失败、通知丢了时管理线程也走这里。调用 IOKit 前先放开锁。
pub(super) fn closed() {
    let wake = HUB.wants.lock().is_ok_and(|mut w| w.take_standby_wake());
    // 通知排队期间可能又打开了盖子。只读 IOKit，不枚举屏幕。
    if wake && macos::lid_closed() {
        power::wake_standby_display();
    }
}

fn subscribe_lid() -> Option<(Port, u32)> {
    let Some(port) = (unsafe { IONotificationPortCreate(0) }) else {
        warn!("can't create an IOKit notification port for the lid; falling back to polling");
        return None;
    };
    let mut notification = 0;
    // 回调只访问进程级的 HUB，不把 Watch 的地址交给可能已经在途的通知。
    let result = unsafe {
        IOServiceAddInterestNotification(
            port,
            macos::power_root(),
            c"IOGeneralInterest".as_ptr(),
            interest,
            null_mut(),
            &mut notification,
        )
    };
    if result != 0 {
        unsafe { IONotificationPortDestroy(port) };
        warn!("can't subscribe to lid changes: IOReturn {result:#x}; falling back to polling");
        return None;
    }
    // 不排在可能正等着 WindowServer 的主队列上。dispatch source 会持有队列。
    let queue = DispatchQueue::new("app.airhand.lid", None);
    unsafe { IONotificationPortSetDispatchQueue(port, &queue) };
    Some((port, notification))
}

/// 只在开盖预备期间订阅。熄屏后马上合盖也要知道已经熄屏，不能只靠每两秒的采样。
pub(super) struct Watch {
    lid: Option<(Port, u32)>,
    center: Retained<NSNotificationCenter>,
    observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
}

impl Watch {
    pub(super) fn new() -> Self {
        autoreleasepool(|_| Self::subscribe())
    }

    fn subscribe() -> Self {
        let lid = subscribe_lid();
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        let events = unsafe {
            [
                (NSWorkspaceScreensDidSleepNotification, true),
                (NSWorkspaceScreensDidWakeNotification, false),
            ]
        };
        let observers = events.map(|(name, asleep)| {
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                if let Ok(mut w) = HUB.wants.lock()
                    && let Some(state) = &mut w.standby_asleep
                {
                    *state = asleep;
                }
            });
            unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            }
        });
        Self {
            lid,
            center,
            observers,
        }
    }

    /// 也管订阅之前已经熄屏、错过通知的情况。查询期间可能已经收到合盖通知，不能用旧结果重新布防。
    pub(super) fn sample(&self, builtin: CGDirectDisplayID) {
        let asleep = CGDisplayIsAsleep(builtin);
        let mut w = HUB.wants.lock().unwrap();
        if w.ready && (w.standby_asleep.is_some() || macos::lid_state() == Some(false)) {
            w.standby_asleep = Some(asleep);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        HUB.wants.lock().unwrap().standby_asleep = None;
        for observer in &self.observers {
            unsafe { self.center.removeObserver((**observer).as_ref()) };
        }
        if let Some((port, notification)) = self.lid {
            unsafe {
                IOObjectRelease(notification);
                IONotificationPortDestroy(port);
            }
        }
    }
}
