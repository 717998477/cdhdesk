//! 只使用同一门户会话里实际获准的设备。绝对坐标是相对于所选流的逻辑坐标，
//! 既不加显示器原点也不乘输出缩放。物理按键用 evdev 码，不像 X11 要加 8。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use airhand_proto::session::{DisplayInfo, InputEvent, MouseButton};
use anyhow::Result;
use glib::{ToVariant, Variant};

use super::evdev::{self, WHEEL_STEP};
use super::thread::Inject;
use crate::host::wayland::{KEYBOARD, POINTER, Session};

pub struct WaylandInjector {
    session: Arc<Session>,
    keys: HashSet<i32>,
    buttons: HashSet<i32>,
    wheel: [i32; 2],
}

impl WaylandInjector {
    pub fn new(session: Arc<Session>) -> Self {
        Self {
            session,
            keys: HashSet::new(),
            buttons: HashSet::new(),
            wheel: [0; 2],
        }
    }

    fn apply(&mut self, ev: &InputEvent, display: &DisplayInfo) -> Result<()> {
        let s = &self.session;
        let pointer = s.devices & POINTER != 0;
        let keyboard = s.devices & KEYBOARD != 0;
        let opts = HashMap::<String, Variant>::new();
        match ev {
            InputEvent::MouseMove { x, y, .. } if pointer && x.is_finite() && y.is_finite() => {
                if let Some(stream) = s.streams.get(display.index as usize)
                    && let Some((w, h)) = stream.size()
                {
                    let (x, y) = (coordinate(*x, w), coordinate(*y, h));
                    s.notify(
                        "NotifyPointerMotionAbsolute",
                        (&s.handle, opts, stream.node, x, y).to_variant(),
                    )?;
                }
            }
            InputEvent::MouseDelta { dx, dy } if pointer => {
                s.notify(
                    "NotifyPointerMotion",
                    (&s.handle, opts, *dx as f64, *dy as f64).to_variant(),
                )?;
            }
            InputEvent::MouseButton { button, down } if pointer => {
                let code = match button {
                    MouseButton::Left => 0x110,
                    MouseButton::Right => 0x111,
                    MouseButton::Middle => 0x112,
                    MouseButton::Back => 0x113,
                    MouseButton::Forward => 0x114,
                    MouseButton::Unknown(_) => return Ok(()),
                };
                change(s, "NotifyPointerButton", &mut self.buttons, code, *down)?;
            }
            InputEvent::Wheel { dx, dy } if pointer => {
                // 门户的垂直滚动向下为正；协议向上为正。水平都是向右为正。
                for (axis, delta) in [-(*dy as i32), *dx as i32].into_iter().enumerate() {
                    let steps = scroll(&mut self.wheel[axis], delta);
                    if steps != 0 {
                        s.notify(
                            "NotifyPointerAxisDiscrete",
                            (&s.handle, &opts, axis as u32, steps).to_variant(),
                        )?;
                    }
                }
            }
            InputEvent::Key { code, down } if keyboard => {
                if let Some(k) = evdev::lookup(code) {
                    change(s, "NotifyKeyboardKeycode", &mut self.keys, k as i32, *down)?;
                }
            }
            InputEvent::Text { text } if keyboard => {
                for sym in text.chars().filter_map(evdev::keysym) {
                    for state in [1u32, 0] {
                        s.notify(
                            "NotifyKeyboardKeysym",
                            (&s.handle, &opts, sym as i32, state).to_variant(),
                        )?;
                    }
                }
            }
            InputEvent::ReleaseAll => self.release_all(),
            _ => {}
        }
        Ok(())
    }
}

impl Inject for WaylandInjector {
    fn handle(&mut self, events: &[InputEvent], display: &DisplayInfo) {
        for ev in events {
            if let Err(e) = self.apply(ev, display) {
                tracing::warn!("Wayland input failed: {e:#}");
                break;
            }
        }
    }

    fn release_all(&mut self) {
        let s = &self.session;
        let opts = HashMap::<String, Variant>::new();
        for (method, held) in [
            ("NotifyKeyboardKeycode", &mut self.keys),
            ("NotifyPointerButton", &mut self.buttons),
        ] {
            for code in held.drain() {
                let _ = s.notify(method, (&s.handle, &opts, code, 0u32).to_variant());
            }
        }
        self.wheel = [0; 2];
    }
}

fn change(s: &Session, method: &str, held: &mut HashSet<i32>, code: i32, down: bool) -> Result<()> {
    // 重复交给合成器，不发没按下过的键的抬起。
    if held.contains(&code) != down {
        let opts = HashMap::<String, Variant>::new();
        s.notify(
            method,
            (&s.handle, opts, code, u32::from(down)).to_variant(),
        )?;
        if down {
            held.insert(code);
        } else {
            held.remove(&code);
        }
    }
    Ok(())
}

fn coordinate(value: f32, size: u32) -> f64 {
    value.clamp(0.0, 1.0) as f64 * size.saturating_sub(1) as f64
}

fn scroll(rest: &mut i32, delta: i32) -> i32 {
    let sum = evdev::accumulate(*rest, delta);
    *rest = sum % WHEEL_STEP;
    sum / WHEEL_STEP
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_coordinates_and_wheel() {
        assert_eq!(coordinate(0.5, 1280), 639.5);
        assert_eq!(coordinate(1.5, 720), 719.0);
        assert_eq!(coordinate(-0.1, 720), 0.0);
        let mut rest = 0;
        assert_eq!(scroll(&mut rest, -60), 0);
        assert_eq!(scroll(&mut rest, -190), -2);
        assert_eq!(rest, -10);
        assert_eq!(scroll(&mut rest, 120), 1);
    }
}
