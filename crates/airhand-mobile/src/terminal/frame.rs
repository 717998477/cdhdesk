//! Incremental binary display list, little endian. Header (all u16): columns,
//! rows, cursor column/row, flags, scroll offset, history length. Then until EOF:
//! row number, run count, [column, width, fg (u32), bg (u32), style, byte count,
//! UTF-8]. A row replaces the entire cached row, including when its count is zero.
//! ASCII with matching attributes is sent in one run. Fallback fonts, combining
//! marks and wide characters get explicit cell positions (no cumulative drift).

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{TermDamage, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, Rgb};

use super::Screen;

const FG: u32 = 0xe3e6ef;
const BG: u32 = 0x0b0d14;
const ANSI: [u32; 16] = [
    0x1b1e28, 0xff5d6c, 0x35d49a, 0xf5b84a, 0x7c95ff, 0xc792ea, 0x5ccfe6, 0xd5d8e2, 0x5c6370,
    0xff7a86, 0x5ee3b0, 0xffcc6b, 0x9aaeff, 0xdcb0f5, 0x86e1f0, 0xffffff,
];

fn put(out: &mut Vec<u8>, value: usize) {
    out.extend_from_slice(&(value as u16).to_le_bytes());
}

fn ascii(cell: &Cell) -> bool {
    cell.c.is_ascii()
        && cell.zerowidth().is_none()
        && !cell.flags.intersects(
            Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
        )
}

impl Screen {
    pub(super) fn rgb(&self, index: usize) -> Rgb {
        if let Some(rgb) = self.term.colors()[index] {
            return rgb;
        }
        let v = match index {
            0..=15 => ANSI[index],
            16..=231 => {
                let n = index - 16;
                let channel = |i: usize| [0, 95, 135, 175, 215, 255][i % 6];
                channel(n / 36) << 16 | channel(n / 6) << 8 | channel(n)
            }
            232..=255 => (8 + (index as u32 - 232) * 10) * 0x010101,
            257 => BG,
            258 => 0xaab8ff,
            259..=266 => ANSI[index - 259],
            _ => FG,
        };
        Rgb {
            r: (v >> 16) as u8,
            g: (v >> 8) as u8,
            b: v as u8,
        }
    }

    fn color(&self, color: Color, dim: bool) -> u32 {
        let rgb = match color {
            Color::Named(index) => self.rgb(index as usize),
            Color::Indexed(index) => self.rgb(index as usize),
            Color::Spec(rgb) => rgb,
        };
        let channel = |v: u8| if dim { (v as u32 * 2 / 3) as u8 } else { v };
        u32::from_be_bytes([255, channel(rgb.r), channel(rgb.g), channel(rgb.b)])
    }

    pub(super) fn frame(&mut self, full: bool) -> Vec<u8> {
        self.flush_expired();
        let rows = self.term.screen_lines();
        let mut out = Vec::with_capacity(if full { rows * 80 } else { 256 });
        let cursor = self.term.grid().cursor.point;
        let style = self.term.cursor_style();
        let offset = self.term.grid().display_offset();
        let mode = self.term.mode();
        let mut flags = match style.shape {
            CursorShape::Hidden => 0,
            CursorShape::Underline => 2,
            CursorShape::Beam => 3,
            _ => 1,
        };
        if !mode.contains(TermMode::SHOW_CURSOR) || offset != 0 {
            flags = 0;
        }
        if style.blinking {
            flags |= 4;
        }
        if mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE) {
            flags |= 8;
        }
        if self.parser.sync_timeout().sync_timeout().is_some() {
            flags |= 16;
        }
        for n in [
            self.term.columns(),
            rows,
            cursor.column.0,
            cursor.line.0 as usize,
            flags,
            offset,
            self.term.history_size(),
        ] {
            put(&mut out, n);
        }
        let damage = match self.term.damage() {
            TermDamage::Full => None,
            TermDamage::Partial(lines) if !full => Some(lines.map(|l| l.line).collect::<Vec<_>>()),
            _ => None,
        };
        if let Some(lines) = damage {
            for line in lines {
                self.row(line, offset, &mut out);
            }
        } else {
            for line in 0..rows {
                self.row(line, offset, &mut out);
            }
        }
        self.term.reset_damage();
        out
    }

    fn row(&self, y: usize, offset: usize, out: &mut Vec<u8>) {
        let row = &self.term.grid()[Line(y as i32 - offset as i32)];
        put(out, y);
        let count_at = out.len();
        put(out, 0);
        let mut count = 0u16;
        let mut x = 0;
        while x < self.term.columns() {
            let cell = &row[Column(x)];
            let f = cell.flags;
            let start = x;
            x += 1;
            if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let mut fg = self.color(cell.fg, f.contains(Flags::DIM));
            let mut bg = self.color(cell.bg, false);
            if f.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let style = usize::from(f.contains(Flags::BOLD))
                | usize::from(f.contains(Flags::ITALIC)) << 1
                | usize::from(f.intersects(Flags::ALL_UNDERLINES)) << 2
                | usize::from(f.contains(Flags::STRIKEOUT)) << 3;
            let plain = ascii(cell);
            if plain {
                while x < self.term.columns() {
                    let c = &row[Column(x)];
                    if c.fg != cell.fg || c.bg != cell.bg || c.flags != f || !ascii(c) {
                        break;
                    }
                    x += 1;
                }
            }
            let mut end = x;
            if plain && style & 12 == 0 && bg == (0xff000000 | BG) {
                while end > start && row[Column(end - 1)].c == ' ' {
                    end -= 1;
                }
                if start == end {
                    continue;
                }
            }
            put(out, start);
            put(out, end - start + usize::from(f.contains(Flags::WIDE_CHAR)));
            out.extend_from_slice(&fg.to_le_bytes());
            out.extend_from_slice(&bg.to_le_bytes());
            put(out, style);
            let len_at = out.len();
            put(out, 0);
            if !f.contains(Flags::HIDDEN) {
                if plain {
                    for i in start..end {
                        let c = row[Column(i)].c;
                        out.push(if c.is_ascii_control() { b' ' } else { c as u8 });
                    }
                } else {
                    for c in std::iter::once(&cell.c)
                        .chain(cell.zerowidth().unwrap_or_default().iter().take(32))
                    {
                        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
            }
            let len = (out.len() - len_at - 2) as u16;
            out[len_at..len_at + 2].copy_from_slice(&len.to_le_bytes());
            count += 1;
        }
        out[count_at..count_at + 2].copy_from_slice(&count.to_le_bytes());
    }
}
