//! 单屏设置不是开屏请求。显式布局则独占设备，不能被旧控制端的单屏设置覆盖。只读会话、
//! 普通桌面和扩展屏之间不能互相改设置。断线等待期间沿用本轮桌面的选择。

use std::collections::HashSet;
use std::time::Instant;

use airhand_proto::session::{
    VirtualDisplaySettings as Settings, VirtualDisplayState as State,
    VirtualDisplayStatus as Status, VirtualLayoutStatus, VirtualMonitor, valid_virtual_layout,
};

use super::{Extension, HUB, Lease, Wanted, displays_changed};

#[derive(Default)]
pub(super) struct Controls {
    pub desktops: HashSet<u64>,
    pub desktop: Settings,
    pub extension_scale: u16,
    // 管理线程读回的实际值。扩展屏和补屏可能先后使用同一个设备。
    pub result: Option<(bool, Status)>,
    pub supports_layout: bool,
    /// None 自动补屏。Some 保留请求直到显式撤销或本轮桌面结束，包括延期或失败的请求。
    pub layout: Option<VirtualLayoutStatus>,
}

impl Controls {
    pub fn reset_desktop(&mut self) {
        self.desktop = Settings::default();
        self.layout = None;
    }

    /// 用户也可能直接在 Windows 设置中调整。只更新读数，不强制切回请求值。
    pub fn observe(&mut self, actual: (u32, u32, u16)) -> bool {
        let Some((_, last)) = &mut self.result else {
            return false;
        };
        if last.state == State::Applying || (last.width, last.height, last.scale) == actual {
            return false;
        }
        (last.width, last.height, last.scale) = actual;
        true
    }

    pub fn settings(&self, extension: bool) -> Settings {
        if extension {
            Settings {
                scale: self.extension_scale,
                ..Settings::default()
            }
        } else {
            self.desktop
        }
    }
}

impl Wanted {
    fn can_configure(&self, id: u64, extension: bool) -> bool {
        self.running
            && self.usable
            && !self.stopping
            && !self.wants_saver(Instant::now())
            && self.sessions.contains(&id)
            && self.extending() == extension
            && if extension {
                matches!(self.extensions.get(&id), Some(Extension::On))
            } else {
                self.controls.desktops.contains(&id)
            }
    }

    fn layout_status(&self, id: u64) -> Option<VirtualLayoutStatus> {
        if !self.controls.supports_layout || !self.can_configure(id, false) {
            return None;
        }
        let mut status = self
            .controls
            .layout
            .clone()
            .unwrap_or_else(|| VirtualLayoutStatus {
                monitors: vec![],
                state: State::Prepared,
                actual: vec![],
            });
        if self.controls.desktops.len() > 1 {
            status.state = State::Shared;
        }
        Some(status)
    }

    fn configure_layout(&mut self, id: u64, monitors: Vec<VirtualMonitor>) -> bool {
        if !valid_virtual_layout(&monitors)
            || !self.controls.supports_layout
            || !self.can_configure(id, false)
            || self.controls.desktops.len() != 1
        {
            return false;
        }
        self.controls.result = None;
        self.controls.layout = if monitors.is_empty() {
            // 恢复自动模式不能在隔离期间停用驱动，否则 Windows 会点亮本机屏。
            (self.controls.layout.is_some() && self.privacy(Instant::now())).then_some(
                VirtualLayoutStatus {
                    monitors,
                    state: State::Deferred,
                    actual: vec![],
                },
            )
        } else {
            Some(VirtualLayoutStatus {
                monitors,
                state: State::Applying,
                actual: vec![],
            })
        };
        self.report = None;
        true
    }

    fn status(&self, id: u64, extension: bool) -> Option<Status> {
        if !self.can_configure(id, extension) || self.controls.layout.is_some() {
            return None;
        }
        let shared = if extension {
            self.extension_shared(id)
        } else {
            self.controls.desktops.len() > 1
        };
        let settings = self.controls.settings(extension);
        let mut status = match self.controls.result {
            Some((ext, result)) if ext == extension && result.settings == settings => result,
            _ => Status {
                settings,
                state: if extension
                    || self.controls.result.is_some()
                    || self.privacy(Instant::now())
                {
                    State::Applying
                } else {
                    State::Prepared
                },
                width: 0,
                height: 0,
                scale: 0,
            },
        };
        if shared {
            status.state = State::Shared;
        }
        Some(status)
    }

    fn configure(&mut self, id: u64, extension: bool, settings: Settings) -> bool {
        let Some(status) = self.status(id, extension) else {
            return false;
        };
        if !settings.valid() || status.state == State::Shared {
            return false;
        }
        if extension {
            // 独立扩展屏的分辨率由握手和 OrientExtension 管理。
            if settings.width != 0 {
                return false;
            }
            self.controls.extension_scale = settings.scale;
        } else {
            self.controls.desktop = settings;
        }
        if let Some((ext, last)) = &mut self.controls.result
            && *ext == extension
        {
            last.settings = settings;
            last.state = State::Applying;
        }
        true
    }
}

impl Lease {
    pub fn display_status(&self, extension: bool) -> (Option<VirtualLayoutStatus>, Option<Status>) {
        let w = HUB.wants.lock().unwrap();
        (
            w.layout_status(self.session_id),
            w.status(self.session_id, extension),
        )
    }

    pub fn configure_layout(&self, monitors: Vec<VirtualMonitor>) {
        let mut w = HUB.wants.lock().unwrap();
        if w.configure_layout(self.session_id, monitors) {
            w.poke();
            displays_changed();
        }
    }

    pub fn configure_virtual_display(&self, extension: bool, settings: Settings) {
        let mut w = HUB.wants.lock().unwrap();
        if w.configure(self.session_id, extension, settings) {
            w.poke();
            displays_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_requires_exclusive_desktop_control_and_never_opens_privacy() {
        let mut w = Wanted {
            running: true,
            usable: true,
            ..Default::default()
        };
        let monitors = vec![
            VirtualMonitor {
                settings: Settings {
                    width: 1080,
                    height: 1920,
                    ..Default::default()
                },
                position: Default::default(),
            };
            2
        ];
        w.sessions.extend([1, 2]);
        w.controls.desktops.insert(1);
        assert!(!w.configure_layout(1, monitors.clone()), "legacy driver");
        w.controls.supports_layout = true;
        assert!(!w.configure_layout(2, monitors.clone()), "not confirmed");
        assert_eq!(w.layout_status(1).unwrap().state, State::Prepared);
        w.controls.desktops.insert(2);
        assert!(!w.configure_layout(1, monitors.clone()));
        assert_eq!(w.layout_status(2).unwrap().state, State::Shared);
        w.controls.desktops.remove(&2);
        w.extensions.insert(2, Extension::On);
        assert!(!w.configure_layout(1, monitors.clone()));
        w.extensions.clear();
        assert!(!w.configure_layout(1, monitors.repeat(3)));
        assert!(w.configure_layout(1, monitors.clone()));
        assert_eq!(w.layout_status(1).unwrap().monitors, monitors);
        assert!(!w.privacy(Instant::now()));
        assert!(
            !w.configure(1, false, Settings::default()),
            "no single-screen override"
        );
        w.set_extension(2, true, None, Instant::now());
        assert!(!w.extending());
        w.holders.insert(1);
        w.active_saver = true;
        assert!(w.layout_status(1).is_none());
        assert!(!w.configure_layout(1, vec![]));
        w.active_saver = false;
        assert!(w.configure_layout(1, vec![]));
        assert_eq!(w.layout_status(1).unwrap().state, State::Deferred);
        assert!(w.privacy(Instant::now()));
        w.holders.clear();
        assert!(w.configure_layout(1, vec![]));
        assert!(w.controls.layout.is_none());
        assert!(w.configure(1, false, Settings::default()));
    }

    #[test]
    fn reads_back_manual_changes_without_losing_the_request_or_restarting_privacy() {
        let mut w = Wanted {
            usable: true,
            running: true,
            ..Default::default()
        };
        w.sessions.insert(1);
        w.controls.desktops.insert(1);
        let settings = Settings {
            width: 1920,
            height: 1080,
            scale: 125,
            follow: false,
        };
        assert!(w.configure(1, false, settings));
        assert!(!w.privacy(Instant::now()));
        w.holders.insert(1);
        assert_eq!(w.status(1, false).unwrap().state, State::Applying);
        w.controls.result = Some((
            false,
            Status {
                settings,
                state: State::Ready,
                width: 1920,
                height: 1080,
                scale: 125,
            },
        ));
        assert!(!w.controls.observe((1920, 1080, 125)));
        assert!(w.controls.observe((1600, 900, 100)));
        let status = w.status(1, false).unwrap();
        assert_eq!(status.settings, settings);
        assert_eq!(
            (status.width, status.height, status.scale),
            (1600, 900, 100)
        );
        assert!(w.configure(1, false, settings));
        assert_eq!(w.status(1, false).unwrap().state, State::Applying);
        assert!(!w.controls.observe((1920, 1080, 125)));
        assert!(w.privacy(Instant::now()));
    }

    #[test]
    fn only_one_confirmed_controller_of_the_right_kind_can_configure() {
        let mut w = Wanted {
            usable: true,
            running: true,
            ..Default::default()
        };
        w.sessions.extend([1, 2]);
        let custom = Settings {
            width: 1600,
            height: 2560,
            scale: 150,
            follow: true,
        };
        assert!(!w.configure(1, false, custom));
        w.controls.desktops.insert(1);
        assert!(w.configure(1, false, custom));
        assert_eq!(w.status(1, false).unwrap().state, State::Prepared);
        assert!(!w.configure(2, false, custom));
        w.controls.desktops.insert(2);
        assert!(!w.configure(1, false, Settings::default()));
        w.controls.desktops.remove(&2);
        w.extensions.insert(2, Extension::On);
        assert!(!w.configure(1, false, custom));
        assert!(!w.configure(2, true, custom));
        assert!(w.configure(
            2,
            true,
            Settings {
                scale: 125,
                ..Settings::default()
            }
        ));
        assert_eq!(w.controls.desktop, custom);
        w.extensions.clear();
        w.holders.insert(1);
        w.active_saver = true;
        assert!(!w.configure(1, false, custom));
    }
}
