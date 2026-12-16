use alacritty_terminal::term::TermMode;

// Same mask as the xterm modifier parameter minus one.
const SHIFT: u8 = 1;
const ALT: u8 = 2;
const CTRL: u8 = 4;

pub(super) fn key(name: &str, mods: u8, app_cursor: bool) -> String {
    let p = 1 + (mods & 7);
    let alt = if mods & ALT != 0 { "\x1b" } else { "" };
    let ctrl = mods & CTRL != 0;
    let (code, ss3) = match name {
        "ArrowUp" => ("A", app_cursor),
        "ArrowDown" => ("B", app_cursor),
        "ArrowRight" => ("C", app_cursor),
        "ArrowLeft" => ("D", app_cursor),
        "Home" => ("H", app_cursor),
        "End" => ("F", app_cursor),
        "F1" => ("P", true),
        "F2" => ("Q", true),
        "F3" => ("R", true),
        "F4" => ("S", true),
        "Escape" => return format!("{alt}\x1b"),
        "Tab" if mods & SHIFT != 0 => return "\x1b[Z".into(),
        "Tab" => return format!("{alt}\t"),
        "Enter" => return format!("{alt}\r"),
        "Backspace" => return format!("{alt}{}", if ctrl { '\x08' } else { '\x7f' }),
        "Space" | " " => return format!("{alt}{}", if ctrl { '\0' } else { ' ' }),
        _ => {
            let n = match name {
                "Insert" => 2,
                "Delete" => 3,
                "PageUp" => 5,
                "PageDown" => 6,
                "F5" => 15,
                "F6" => 17,
                "F7" => 18,
                "F8" => 19,
                "F9" => 20,
                "F10" => 21,
                "F11" => 23,
                "F12" => 24,
                _ => return String::new(),
            };
            return if p > 1 {
                format!("\x1b[{n};{p}~")
            } else {
                format!("\x1b[{n}~")
            };
        }
    };
    if p > 1 {
        format!("\x1b[1;{p}{code}")
    } else if ss3 {
        format!("\x1bO{code}")
    } else {
        format!("\x1b[{code}")
    }
}

pub(super) fn text(text: &str, mods: u8) -> String {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mods & (CTRL | ALT) == 0 {
        return text;
    }
    let mut out = String::new();
    for c in text.chars() {
        if mods & ALT != 0 {
            out.push('\x1b');
        }
        out.push(if mods & CTRL == 0 {
            c
        } else {
            match c {
                'a'..='z' | 'A'..='Z' => (c as u8 & 31) as char,
                '@' | ' ' | '2' => '\0',
                '[' | '3' => '\x1b',
                '\\' | '4' => '\x1c',
                ']' | '5' => '\x1d',
                '^' | '6' => '\x1e',
                '_' | '-' | '/' | '7' => '\x1f',
                '?' | '8' => '\x7f',
                _ => c,
            }
        });
    }
    out
}

pub(super) fn paste(s: &str, enter: bool, bracketed: bool) -> String {
    let mut out = text(s, 0);
    if bracketed {
        // A pasted escape must not terminate the bracket early.
        out.retain(|c| !matches!(c, '\x1b' | '\u{9b}'));
        out = format!("\x1b[200~{out}\x1b[201~");
    }
    if enter {
        out.push('\r');
    }
    out
}

pub(super) fn wheel(mode: TermMode, lines: i32, x: usize, y: usize) -> Option<String> {
    let up = lines > 0;
    let one = if mode.intersects(TermMode::MOUSE_MODE) {
        let button = if up { 64 } else { 65 };
        if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{button};{};{}M", x + 1, y + 1)
        } else {
            // The transport is UTF-8. Legacy X10 coordinates must be single bytes.
            let max = if mode.contains(TermMode::UTF8_MOUSE) {
                2014
            } else {
                94
            };
            let coord = |n: usize| char::from_u32(33 + n.min(max) as u32).unwrap();
            format!(
                "\x1b[M{}{}{}",
                (32 + button) as u8 as char,
                coord(x),
                coord(y)
            )
        }
    } else if mode.contains(TermMode::ALT_SCREEN) {
        key(
            if up { "ArrowUp" } else { "ArrowDown" },
            0,
            mode.contains(TermMode::APP_CURSOR),
        )
    } else {
        return None;
    };
    Some(one.repeat(lines.unsigned_abs().min(64) as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_keys() {
        assert_eq!(key("ArrowUp", 0, false), "\x1b[A");
        assert_eq!(key("ArrowUp", 0, true), "\x1bOA");
        assert_eq!(key("ArrowRight", SHIFT | ALT, true), "\x1b[1;4C");
        assert_eq!(key("ArrowLeft", CTRL, false), "\x1b[1;5D");
        assert_eq!(key("End", 0, true), "\x1bOF");
        assert_eq!(key("PageUp", CTRL, false), "\x1b[5;5~");
        assert_eq!(key("F1", 0, false), "\x1bOP");
        assert_eq!(key("F4", SHIFT, false), "\x1b[1;2S");
        assert_eq!(key("F12", 0, false), "\x1b[24~");
        assert_eq!(key("Tab", SHIFT, false), "\x1b[Z");
        assert_eq!(key("Backspace", CTRL, false), "\x08");
        assert_eq!(key("Backspace", ALT, false), "\x1b\x7f");
        assert_eq!(key("Enter", ALT, false), "\x1b\r");
        assert_eq!(key("Nope", 0, false), "");
        assert_eq!(text("你好🙂\r\na\n", 0), "你好🙂\ra\r");
        assert_eq!(text("cC[ ?好", CTRL), "\x03\x03\x1b\0\x7f好");
        assert_eq!(text("x", CTRL | ALT), "\x1b\x18");
        assert_eq!(paste("a\nb", false, true), "\x1b[200~a\rb\x1b[201~");
        assert_eq!(paste("a", true, true), "\x1b[200~a\x1b[201~\r");
    }
}
