//! VMware Workstation 的控制台可能把 Unicode 包里的 UTF-16 码元当成按键（#340）。
//! 只在控制台有键盘焦点时改发扫描码。不要按进程名切换：VMware 自己的输入框仍然需要 Unicode。

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, HKL, INPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW, ToUnicodeEx, VK_CAPITAL, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VkKeyScanExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_PARENT, GUI_INMENUMODE, GUI_INMOVESIZE, GUI_POPUPMENUMODE, GUI_SYSTEMMENUMODE,
    GUITHREADINFO, GetAncestor, GetClassNameW, GetGUIThreadInfo, GetWindowThreadProcessId,
};

use super::{Control, caps_lock_on, keybd};

/// 只沿前台焦点的父窗口链查找，不枚举后台虚拟机，也不读取窗口标题。
fn console_focus() -> Option<HWND> {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGUIThreadInfo(0, &mut gui) }.ok()?;
    console_in(&gui)
}

fn console_in(gui: &GUITHREADINFO) -> Option<HWND> {
    let busy = GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE;
    if (gui.flags & busy).0 != 0 {
        return None;
    }
    let mut window = gui.hwndFocus;
    let mut name = [0; 64];
    for _ in 0..16 {
        if window.is_invalid() {
            break;
        }
        let n = unsafe { GetClassNameW(window, &mut name) } as usize;
        if name[..n].iter().copied().eq("MKSEmbedded".encode_utf16()) {
            return Some(gui.hwndFocus);
        }
        if window == gui.hwndActive {
            break;
        }
        window = unsafe { GetAncestor(window, GA_PARENT) };
    }
    None
}

fn unicode(text: &str) -> Vec<INPUT> {
    let mut batch = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        batch.push(keybd(0, unit, KEYEVENTF_UNICODE));
        batch.push(keybd(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    batch
}

/// 用焦点线程的布局反查按键。只允许普通键或 Shift + 普通键，不合成 Ctrl、Alt 或 AltGr 快捷键。
fn stroke(unit: u16, layout: HKL, caps: bool) -> Option<(u16, bool)> {
    let [vk, mods] = unsafe { VkKeyScanExW(unit, layout) }.to_le_bytes();
    if mods > 1 {
        return None; // 包括没有对应按键的 -1
    }
    let scan = unsafe { MapVirtualKeyExW(vk.into(), MAPVK_VK_TO_VSC_EX, Some(layout)) };
    if !(1..=0x7f).contains(&scan) {
        return None;
    }
    // VkKeyScanExW 不考虑 Caps Lock。正向核对字符，也排除死键；标志位 2 表示不改变键盘状态。
    let mut state = [0; 256];
    state[VK_CAPITAL.0 as usize] = caps.into();
    for shift in [mods == 1, mods != 1] {
        state[VK_SHIFT.0 as usize] = if shift { 0x80 } else { 0 };
        let mut out = [0; 4];
        let n = unsafe { ToUnicodeEx(vk.into(), scan, &state, &mut out, 4, Some(layout)) };
        if n == 1 && out[0] == unit {
            return Some((scan as u16, shift));
        }
    }
    None
}

/// 先转换整段，再一次性 SendInput。遇到不能表示的文字时不发送前缀，也不能退回到会误触按键的 Unicode。
fn scan_codes(
    text: &str,
    mut lookup: impl FnMut(u16) -> Option<(u16, bool)>,
) -> Option<Vec<INPUT>> {
    const SHIFT: u16 = 0x2a;
    let mut batch = Vec::with_capacity(text.len() * 2);
    for ch in text.chars() {
        if ch.is_control() {
            return None; // 粘贴的换行、Tab 不变成执行命令、切换焦点
        }
        let (scan, shift) = lookup(u16::try_from(ch as u32).ok()?)?;
        if shift {
            batch.push(keybd(0, SHIFT, KEYEVENTF_SCANCODE));
        }
        batch.push(keybd(0, scan, KEYEVENTF_SCANCODE));
        batch.push(keybd(0, scan, KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP));
        if shift {
            batch.push(keybd(0, SHIFT, KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP));
        }
    }
    Some(batch)
}

/// 本批按键都是成对嵌套的。只注入了一部分时，倒序补松开，不重放文字。
fn send_keys(batch: &[INPUT], mut inject: impl FnMut(&[INPUT]) -> usize) {
    let n = inject(batch);
    if n == 0 || n == batch.len() {
        return;
    }
    let mut release = Vec::new();
    for input in &batch[..n] {
        let key = unsafe { input.Anonymous.ki };
        if key.dwFlags.contains(KEYEVENTF_KEYUP) {
            release.pop();
        } else {
            release.push(keybd(0, key.wScan, KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP));
        }
    }
    if !release.is_empty() {
        release.reverse();
        inject(&release);
    }
}

pub(super) fn send<'a>(text: &str, mut held: impl Iterator<Item = &'a Control>) {
    if text.is_empty() {
        return;
    }
    let Some(focus) = console_focus() else {
        super::send(None, &unicode(text));
        return;
    };
    // 不替任何会话松键，也不让本机按住的修饰键把文字变成快捷键。
    if held.any(|control| matches!(control, Control::Key(_))) {
        return;
    }
    let thread = unsafe { GetWindowThreadProcessId(focus, None) };
    if thread == 0 {
        return;
    }
    let layout = unsafe { GetKeyboardLayout(thread) };
    if layout.is_invalid() {
        return;
    }
    let caps = caps_lock_on();
    let Some(batch) = scan_codes(text, |unit| stroke(unit, layout, caps)) else {
        tracing::debug!(
            "VMware console cannot type this text as keystrokes; use clipboard sharing"
        );
        return;
    };
    if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|vk| unsafe { GetAsyncKeyState(vk.0.into()) } < 0)
        || console_focus() != Some(focus)
    {
        return;
    }
    send_keys(&batch, |keys| super::send(None, keys));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::input::windows::INJECTED;
    use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, INPUT_KEYBOARD};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, UnregisterClassW,
        WNDCLASSW, WS_CHILD, WS_POPUP,
    };
    use windows::core::{PCWSTR, w};

    // 隐藏的窗口树，仅把句柄填入模拟的前台信息。不激活窗口，也不往本机注入。
    #[test]
    fn only_the_focused_console_or_its_child_gets_scan_codes() {
        unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, w, l) }
        }
        unsafe {
            let mks = w!("MKSEmbedded");
            let class = WNDCLASSW {
                lpszClassName: mks,
                lpfnWndProc: Some(proc),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let create = |class: PCWSTR, parent: Option<HWND>| {
                CreateWindowExW(
                    Default::default(),
                    class,
                    w!("VMware Workstation"),
                    if parent.is_some() { WS_CHILD } else { WS_POPUP },
                    0,
                    0,
                    10,
                    10,
                    parent,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            let frame = create(w!("Static"), None);
            let edit = create(w!("Edit"), Some(frame));
            let console = create(mks, Some(frame));
            let child = create(w!("Static"), Some(console));
            let mut gui = GUITHREADINFO {
                hwndActive: frame,
                ..Default::default()
            };
            for w in [HWND::default(), frame, edit] {
                gui.hwndFocus = w;
                assert_eq!(console_in(&gui), None);
            }
            for w in [console, child] {
                gui.hwndFocus = w;
                assert_eq!(console_in(&gui), Some(w));
            }
            gui.flags = GUI_INMENUMODE;
            assert_eq!(console_in(&gui), None);
            DestroyWindow(frame).unwrap();
            UnregisterClassW(mks, None).unwrap();
        }
    }

    fn keys(batch: &[INPUT]) -> Vec<(u16, bool)> {
        batch
            .iter()
            .map(|input| {
                assert_eq!(input.r#type, INPUT_KEYBOARD);
                let key = unsafe { input.Anonymous.ki };
                assert_eq!((key.wVk.0, key.dwExtraInfo), (0, INJECTED));
                assert_eq!(key.dwFlags & !KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE);
                (key.wScan, key.dwFlags.contains(KEYEVENTF_KEYUP))
            })
            .collect()
    }

    #[test]
    fn workstation_text_uses_real_layout_and_balanced_keys() {
        // 不安装或切换本机键盘。用已经加载的美式英文或简体中文布局核对 #340 的样例。
        let mut layouts = [HKL::default(); 64];
        let n = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) } as usize;
        let Some(&layout) = layouts[..n]
            .iter()
            .find(|k| matches!(k.0 as usize, 0x04090409 | 0x08040804))
        else {
            eprintln!("no US/Chinese keyboard layout loaded");
            return;
        };
        let batch = scan_codes("AirhandText123", |unit| stroke(unit, layout, false)).unwrap();
        let expected = [
            0x2a, 0x1e, 0x17, 0x13, 0x23, 0x1e, 0x31, 0x20, 0x2a, 0x14, 0x12, 0x2d, 0x14, 0x02,
            0x03, 0x04,
        ];
        let actual = keys(&batch);
        assert_eq!(
            actual
                .iter()
                .filter_map(|&(sc, up)| (!up).then_some(sc))
                .collect::<Vec<_>>(),
            expected
        );
        let mut down = Vec::new();
        for (sc, up) in actual {
            if up {
                assert_eq!(down.pop(), Some(sc));
            } else {
                down.push(sc);
            }
        }
        assert!(down.is_empty());
        assert_eq!(stroke(b'A'.into(), layout, true), Some((0x1e, false)));
        assert_eq!(stroke(b'a'.into(), layout, true), Some((0x1e, true)));
        assert_eq!(stroke(b'!'.into(), layout, true), Some((0x02, true)));
    }

    #[test]
    fn unsupported_text_does_not_type_a_prefix_or_control_keys() {
        for text in ["a中", "a🌱", "a\n", "a\r", "a\t", "a\u{1b}"] {
            assert!(scan_codes(text, |unit| (unit < 128).then_some((0x1e, false))).is_none());
        }
        let text = "A中文🌱";
        let batch = unicode(text);
        assert_eq!(batch.len(), text.encode_utf16().count() * 2);
        for (pair, unit) in batch.as_chunks::<2>().0.iter().zip(text.encode_utf16()) {
            for (input, flags) in pair
                .iter()
                .zip([KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP])
            {
                let k = unsafe { input.Anonymous.ki };
                assert_eq!(
                    (k.wVk.0, k.wScan, k.dwFlags, k.dwExtraInfo),
                    (0, unit, flags, INJECTED)
                );
            }
        }
    }

    #[test]
    fn partial_injection_releases_only_our_unpaired_presses() {
        let batch = scan_codes("AA", |_| Some((0x1e, true))).unwrap();
        for n in 0..=batch.len() {
            let mut calls = Vec::new();
            send_keys(&batch, |keys_to_send| {
                calls.push(keys(keys_to_send));
                if calls.len() == 1 {
                    n
                } else {
                    keys_to_send.len()
                }
            });
            let expected = match n % 4 {
                0 => vec![],
                2 => vec![vec![(0x1e, true), (0x2a, true)]],
                _ => vec![vec![(0x2a, true)]],
            };
            assert_eq!(&calls[1..], &expected);
        }
    }
}
