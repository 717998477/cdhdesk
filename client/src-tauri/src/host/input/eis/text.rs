//! 新合成器可以直接收 ei_text。只有 ei_keyboard 时，按该设备提供的 XKB
//! 映射、当前布局和锁定状态反查按键；不修改系统键盘映射、剪贴板或输入法。

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;

use reis::ei::{self, keyboard::KeyState};
use reis::event::{Device, KeyboardModifiers, Keymap};
use xkbcommon::xkb;

use super::{evdev, frame};

#[derive(Default)]
pub(super) struct Keyboard {
    device: Option<Device>,
    group: u32,
    locked: u32,
    modified: bool,
    strokes: Option<HashMap<char, Stroke>>,
}

impl Keyboard {
    pub fn remove(&mut self, device: &Device) {
        if self.device.as_ref() == Some(device) {
            *self = Self::default();
        }
    }

    pub fn modifiers(&mut self, event: KeyboardModifiers) {
        if self.device.as_ref() != Some(&event.device)
            || self.group != event.group
            || self.locked != event.locked
        {
            self.strokes = None;
        }
        self.device = Some(event.device);
        self.group = event.group;
        self.locked = event.locked;
        self.modified = event.depressed | event.latched != 0;
    }

    pub fn type_text(&mut self, device: &Device, serial: u32, text: &str) {
        if let Some(input) = device.interface::<ei::Text>() {
            for part in parts(text) {
                if let Some(c) = part.chars().next().filter(|c| c.is_control()) {
                    if let Some(sym) = evdev::keysym(c) {
                        for state in [KeyState::Press, KeyState::Released] {
                            input.keysym(sym, state);
                            frame(device, serial);
                        }
                    }
                } else {
                    input.utf8(part);
                    frame(device, serial);
                }
            }
            return;
        }
        let Some(input) = device.interface::<ei::Keyboard>() else {
            return;
        };
        if self.device.as_ref() != Some(device) {
            *self = Self {
                device: Some(device.clone()),
                ..Self::default()
            };
        }
        // 不让按着的 Ctrl 等把文本变成快捷键，也不输入无法完整转换的片段。
        if self.modified {
            tracing::warn!("cannot type EIS text with active modifiers");
            return;
        }
        let map = self.strokes.get_or_insert_with(|| {
            device
                .keymap()
                .and_then(load)
                .map(|map| strokes(&map, self.group, self.locked))
                .unwrap_or_default()
        });
        let chars = text.chars().filter(|&c| evdev::keysym(c).is_some());
        if !chars.clone().all(|c| map.contains_key(&c)) {
            tracing::warn!("EIS keymap cannot type this text; use clipboard sharing");
            return;
        }
        let key = |code, state| {
            input.key(code, state);
            frame(device, serial);
        };
        for c in chars {
            let stroke = &map[&c];
            for code in stroke.modifiers.iter().flatten() {
                key(*code, KeyState::Press);
            }
            key(stroke.code, KeyState::Press);
            key(stroke.code, KeyState::Released);
            for code in stroke.modifiers.iter().rev().flatten() {
                key(*code, KeyState::Released);
            }
        }
    }
}

/// ei_text.utf8 每帧最多 254 字节，不能包含 NUL。回车等单独发 keysym。
fn parts(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let first = text.chars().next()?;
        let end = if first.is_control() {
            first.len_utf8()
        } else {
            let max = text.floor_char_boundary(254);
            text[..max].find(char::is_control).unwrap_or(max)
        };
        let (part, rest) = text.split_at(end);
        text = rest;
        Some(part)
    })
}

fn load(map: &Keymap) -> Option<xkb::Keymap> {
    if !(1..=4 * 1024 * 1024).contains(&map.size) {
        return None;
    }
    let mut bytes = vec![0; map.size as usize];
    File::from(map.fd.try_clone().ok()?)
        .read_exact_at(&mut bytes, 0)
        .ok()?;
    if bytes.last() == Some(&0) {
        bytes.pop();
    }
    xkb::Keymap::new_from_string(
        &xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
        String::from_utf8(bytes).ok()?,
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
}

struct Stroke {
    code: u32,
    modifiers: [Option<u32>; 2],
}

fn strokes(map: &xkb::Keymap, group: u32, locked: u32) -> HashMap<char, Stroke> {
    let mut state = xkb::State::new(map);
    state.update_mask(0, 0, locked, 0, 0, group);
    let modifier = |name: &str, sym| {
        let key = map.key_by_name(name)?;
        (state.key_get_one_sym(key) == sym).then_some(key.raw().checked_sub(8)?)
    };
    let shift = modifier("LFSH", xkb::Keysym::Shift_L);
    let altgr = modifier("RALT", xkb::Keysym::ISO_Level3_Shift);
    let mut result = HashMap::new();
    for modifiers in [[None, None], [shift, None], [None, altgr], [shift, altgr]] {
        // 同一个右 Alt 在不同布局下可能是 Alt，也可能是 AltGr。
        let mut state = xkb::State::new(map);
        state.update_mask(0, 0, locked, 0, 0, group);
        for code in modifiers.iter().flatten() {
            state.update_key(xkb::Keycode::new(code + 8), xkb::KeyDirection::Down);
        }
        map.key_for_each(|_, key| {
            let Some(code) = key.raw().checked_sub(8) else {
                return;
            };
            let c = match state.key_get_one_sym(key) {
                xkb::Keysym::Return => '\n',
                xkb::Keysym::Tab => '\t',
                xkb::Keysym::BackSpace => '\x08',
                _ => match char::from_u32(state.key_get_utf32(key)) {
                    Some(c) if !c.is_control() => c,
                    _ => return,
                },
            };
            result.entry(c).or_insert(Stroke { code, modifiers });
            if c == '\n' {
                result.entry('\r').or_insert(Stroke { code, modifiers });
            }
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_frames_respect_byte_limit_and_controls() {
        let s = format!("{}😀中\0\n\tend", "a".repeat(253));
        let pieces: Vec<_> = parts(&s).collect();
        assert_eq!(pieces[0].len(), 253);
        assert_eq!(pieces[1..], ["😀中", "\0", "\n", "\t", "end"]);
        assert_eq!(pieces.concat(), s);
        assert_eq!(parts("").count(), 0);
    }

    #[test]
    fn keymap_honors_group_and_caps_lock() {
        let map = xkb::Keymap::new_from_names(&xkb::Context::new(0), "", "", "us,de", "", None, 0)
            .unwrap();
        let us = strokes(&map, 0, 0);
        assert_eq!(us[&'Y'].code, 21);
        assert_eq!(us[&'Y'].modifiers, [Some(42), None]);
        assert_eq!(us[&'\n'].code, 28);
        assert!(!us.contains_key(&'你'));
        let de = strokes(&map, 1, 1 << map.mod_get_index("Lock"));
        assert_eq!(de[&'Y'].code, 44);
        assert_eq!(de[&'Y'].modifiers, [None, None]);
        assert_eq!(de[&'y'].modifiers, [Some(42), None]);
        assert_eq!(de[&'@'].modifiers, [None, Some(100)]);
    }
}
