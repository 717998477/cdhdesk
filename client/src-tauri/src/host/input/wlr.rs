//! 只使用当前 wlr 会话创建的虚拟设备。鼠标覆盖整个逻辑桌面；虚拟键盘必须先发
//! XKB 键盘映射，修饰键状态也由客户端维护。断开时沿用注入线程的释放和取消逻辑。

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Seek, Write};
use std::os::fd::AsFd;

use airhand_proto::session::{DisplayInfo, InputEvent};
use anyhow::{Context, Result};
use rustix::fs::{MemfdFlags, memfd_create};
use rustix::time::{ClockId, clock_gettime};
use wayland_client::Connection;
use wayland_client::protocol::{
    wl_keyboard::KeymapFormat,
    wl_pointer::{Axis, AxisSource, ButtonState},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use xkbcommon::xkb;

use super::{evdev, thread::Inject};
use crate::host::wayland::wlr::{Desktop, Devices};

fn now() -> u32 {
    let t = clock_gettime(ClockId::Monotonic);
    (t.tv_sec * 1000 + t.tv_nsec / 1_000_000) as u32
}

/// 全桌面的左上角才是 (0,0)。负坐标和分数缩放都按 xdg-output 的逻辑布局换算。
fn absolute(
    layout: &[DisplayInfo],
    display: &DisplayInfo,
    x: f32,
    y: f32,
) -> Option<(u32, u32, u32, u32)> {
    if !x.is_finite() || !y.is_finite() || layout.get(display.index as usize) != Some(display) {
        return None;
    }
    let axis = |value: f32, dim: fn(&DisplayInfo) -> (i32, u32)| {
        let min = layout.iter().map(dim).map(|(p, _)| i64::from(p)).min()?;
        let max = layout
            .iter()
            .map(dim)
            .map(|(p, s)| i64::from(p) + i64::from(s))
            .max()?;
        let (p, size) = dim(display);
        let offset = (f64::from(value.clamp(0.0, 1.0)) * f64::from(size.checked_sub(1)?)).round();
        Some((
            u32::try_from(i64::from(p) - min + offset as i64).ok()?,
            u32::try_from(max - min).ok()?,
        ))
    };
    let (x, w) = axis(x, |d| (d.x, d.width))?;
    let (y, h) = axis(y, |d| (d.y, d.height))?;
    Some((x, y, w, h))
}

fn keymap(keyboard: &ZwpVirtualKeyboardV1, map: &str) -> Result<()> {
    let mut file = File::from(memfd_create("airhand-keymap", MemfdFlags::CLOEXEC)?);
    file.write_all(map.as_bytes())?;
    file.write_all(&[0])?;
    file.rewind()?;
    keyboard.keymap(
        KeymapFormat::XkbV1 as u32,
        file.as_fd(),
        (map.len() + 1) as u32,
    );
    Ok(())
}

struct Keyboard {
    device: ZwpVirtualKeyboardV1,
    map: String,
    state: xkb::State,
    held: HashSet<u32>,
}

impl Keyboard {
    fn new(device: ZwpVirtualKeyboardV1) -> Result<Self> {
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map =
            xkb::Keymap::new_from_names(&ctx, "", "", "", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS)
                .context("cannot load the XKB keymap")?;
        let state = xkb::State::new(&map);
        let map = map.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        keymap(&device, &map)?;
        Ok(Self {
            device,
            map,
            state,
            held: HashSet::new(),
        })
    }

    fn modifiers(&self) {
        self.device.modifiers(
            self.state.serialize_mods(xkb::STATE_MODS_DEPRESSED),
            self.state.serialize_mods(xkb::STATE_MODS_LATCHED),
            self.state.serialize_mods(xkb::STATE_MODS_LOCKED),
            self.state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE),
        );
    }

    fn key(&mut self, code: u32, down: bool) {
        let changed = if down {
            self.held.insert(code)
        } else {
            self.held.remove(&code)
        };
        if changed {
            self.device.key(now(), code, u32::from(down));
            let direction = if down {
                xkb::KeyDirection::Down
            } else {
                xkb::KeyDirection::Up
            };
            if self
                .state
                .update_key(xkb::Keycode::new(code + 8), direction)
                != 0
            {
                self.modifiers();
            }
        }
    }

    fn release(&mut self) {
        while let Some(&code) = self.held.iter().next() {
            self.key(code, false);
        }
    }

    fn text(&mut self, text: &str) -> Result<()> {
        let symbols: Vec<_> = text.chars().filter_map(evdev::keysym).collect();
        if symbols.is_empty() {
            return Ok(());
        }
        // 不能带着按下的键换映射。文本不依赖物理键盘的布局或 Caps Lock。
        self.release();
        let result = symbols.chunks(200).try_for_each(|chunk| -> Result<()> {
            keymap(&self.device, &text_map(chunk))?;
            self.device.modifiers(0, 0, 0, 0);
            for i in 0..chunk.len() as u32 {
                self.device.key(now(), i + 1, 1);
                self.device.key(now(), i + 1, 0);
            }
            Ok(())
        });
        keymap(&self.device, &self.map)?;
        self.modifiers();
        result
    }
}

/// XKB 键码 9..208（evdev 1..200）。只写数值，不把对端提供的字符串插入 XKB 语法。
fn text_map(symbols: &[u32]) -> String {
    let mut map = String::from("xkb_keymap { xkb_keycodes \"airhand\" { minimum=8; maximum=255;");
    for i in 0..symbols.len() {
        write!(map, "<T{i}>={};", i + 9).unwrap();
    }
    map.push_str("}; xkb_types \"airhand\" { include \"complete\" }; xkb_compatibility \"airhand\" {}; xkb_symbols \"airhand\" {");
    for (i, sym) in symbols.iter().enumerate() {
        write!(map, "key <T{i}> {{ [ 0x{sym:x} ] }};").unwrap();
    }
    map.push_str("}; };");
    map
}

pub struct Input {
    conn: Connection,
    devices: Devices,
    keyboard: Option<Keyboard>,
    buttons: HashSet<u32>,
    wheel: [i32; 2],
}

impl Input {
    pub fn new(desktop: &Desktop) -> Self {
        let devices = desktop.input.clone();
        let keyboard = devices.keyboard.clone().and_then(|k| {
            Keyboard::new(k)
                .inspect_err(|e| tracing::warn!("wlr keyboard unavailable: {e}"))
                .ok()
        });
        Self {
            conn: desktop.connection.clone(),
            devices,
            keyboard,
            buttons: HashSet::new(),
            wheel: [0; 2],
        }
    }

    fn apply(&mut self, event: &InputEvent, display: &DisplayInfo) -> Result<()> {
        match event {
            InputEvent::ReleaseAll => self.release_all(),
            InputEvent::Key { code, down, .. } => {
                if let Some(k) = &mut self.keyboard
                    && let Some(code) = evdev::lookup(code)
                {
                    k.key(u32::from(code), *down);
                }
            }
            InputEvent::Text { text } => {
                if let Some(k) = &mut self.keyboard {
                    k.text(text)?;
                }
            }
            _ => {
                let Some(p) = &self.devices.pointer else {
                    return Ok(());
                };
                let time = now();
                match *event {
                    InputEvent::MouseMove { x, y, .. } => {
                        if let Some((x, y, w, h)) =
                            absolute(&self.devices.layout.lock().unwrap(), display, x, y)
                        {
                            p.motion_absolute(time, x, y, w, h);
                        }
                    }
                    InputEvent::MouseDelta { dx, dy } => p.motion(time, dx as f64, dy as f64),
                    InputEvent::MouseButton { button, down } => {
                        if let Some(code) = evdev::button(button) {
                            if down && self.buttons.insert(code) {
                                p.button(time, code, ButtonState::Pressed);
                            } else if !down && self.buttons.remove(&code) {
                                p.button(time, code, ButtonState::Released);
                            }
                        }
                    }
                    InputEvent::Wheel { dx, dy } => {
                        for (i, (axis, delta)) in [
                            (Axis::VerticalScroll, -(dy as i32)),
                            (Axis::HorizontalScroll, dx as i32),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let steps = evdev::scroll(&mut self.wheel[i], delta);
                            if steps != 0 {
                                p.axis_source(AxisSource::Wheel);
                                p.axis_discrete(time, axis, steps as f64 * 15.0, steps);
                            }
                        }
                    }
                    _ => return Ok(()),
                }
                p.frame();
            }
        }
        Ok(())
    }
}

impl Inject for Input {
    fn handle(&mut self, events: &[InputEvent], display: &DisplayInfo) {
        for event in events {
            if let Err(e) = self.apply(event, display) {
                tracing::warn!("wlr input failed: {e}");
                break;
            }
        }
        let _ = self.conn.flush();
    }

    fn release_all(&mut self) {
        if let Some(k) = &mut self.keyboard {
            k.release();
        }
        if let Some(p) = &self.devices.pointer {
            for code in self.buttons.drain() {
                p.button(now(), code, ButtonState::Released);
            }
            p.frame();
        }
        self.wheel = [0; 2];
        let _ = self.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wlr_absolute_uses_whole_logical_desktop() {
        let left = DisplayInfo {
            x: -1280,
            width: 1280,
            height: 720,
            ..crate::host::session::fallback_display()
        };
        let right = DisplayInfo {
            x: 0,
            width: 1920,
            height: 1080,
            index: 1,
            ..left.clone()
        };
        let layout = [left, right];
        assert_eq!(
            absolute(&layout, &layout[0], 0., 1.),
            Some((0, 719, 3200, 1080))
        );
        assert_eq!(
            absolute(&layout, &layout[1], 0., 0.),
            Some((1280, 0, 3200, 1080))
        );
        assert_eq!(
            absolute(&layout, &layout[1], 2., 1.),
            Some((3199, 1079, 3200, 1080))
        );
        assert_eq!(absolute(&layout, &layout[0], f32::NAN, 0.), None);
        assert_eq!(absolute(&layout[1..], &layout[0], 0., 0.), None);
    }

    #[test]
    fn wlr_text_map_parses_unicode_and_special_keys() {
        let syms: Vec<_> = "a你😀\n\t".chars().filter_map(evdev::keysym).collect();
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map =
            xkb::Keymap::new_from_string(&ctx, text_map(&syms), xkb::KEYMAP_FORMAT_TEXT_V1, 0)
                .unwrap();
        let state = xkb::State::new(&map);
        for (i, sym) in syms.into_iter().enumerate() {
            assert_eq!(
                state.key_get_one_sym(xkb::Keycode::new(i as u32 + 9)).raw(),
                sym
            );
        }
    }
}
