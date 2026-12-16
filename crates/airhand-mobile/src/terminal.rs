//! A local screen lives as long as its tab, across multiple (sid, term) bindings.
//! Parse on the session poller, not on the network or UI thread. Only the visible
//! view pulls frames; the history and all terminal modes stay here.

mod frame;
mod input;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::{Config, Osc52, TermMode};
use alacritty_terminal::vte::ansi::{CursorStyle, Processor};
use serde::Deserialize;
use serde_json::json;

type Shared = Arc<Mutex<Screen>>;
static SCREENS: LazyLock<Mutex<HashMap<i64, Shared>>> = LazyLock::new(Mutex::default);
static NEXT: AtomicI64 = AtomicI64::new(1);

pub fn create(cols: usize, rows: usize) -> i64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let screen = Screen::new(Size::new(cols, rows));
    SCREENS
        .lock()
        .unwrap()
        .insert(id, Arc::new(Mutex::new(screen)));
    id
}

pub fn release(id: i64) {
    let screen = SCREENS.lock().unwrap().remove(&id);
    drop(screen);
}

pub(crate) fn lookup(id: i64) -> Option<Shared> {
    SCREENS.lock().unwrap().get(&id).cloned()
}

/// Low-frequency UI actions. JSON also carries control characters (including NUL)
/// unambiguously through both JNI and the C string ABI.
pub fn action(id: i64, json: &str) -> Option<String> {
    let screen = lookup(id)?;
    let action = serde_json::from_str(json).ok()?;
    let data = screen.lock().unwrap().action(action);
    Some(json!({ "data": data }).to_string())
}

pub fn frame(id: i64, full: bool) -> Option<Vec<u8>> {
    let screen = lookup(id)?;
    // Never wait for a burst of output on the display thread. Retry at next vsync.
    let mut screen = screen.try_lock().ok()?;
    Some(screen.frame(full))
}

#[derive(Clone, Copy)]
struct Size(usize, usize);

impl Size {
    fn new(cols: usize, rows: usize) -> Self {
        Self(cols.clamp(2, 500), rows.clamp(1, 300))
    }
}

impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.0
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn total_lines(&self) -> usize {
        self.1
    }
}

#[derive(Default, Clone)]
struct Listener(Arc<Mutex<Vec<Event>>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::Bell
                | Event::PtyWrite(_)
                | Event::ColorRequest(..)
                | Event::TextAreaSizeRequest(_)
        ) {
            self.0.lock().unwrap().push(event);
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Action {
    Resize { cols: usize, rows: usize },
    Key { name: String, mods: u8 },
    Text { text: String, mods: u8 },
    Paste { text: String, enter: bool },
    Scroll { lines: i32, x: usize, y: usize },
    Bottom,
    Copy,
}

pub(crate) struct Screen {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
}

impl Screen {
    fn config(size: Size) -> Config {
        Config {
            // Bound even wide (tablet) tabs by number of cells, not just lines.
            scrolling_history: (200_000 / size.columns()).min(4000),
            osc52: Osc52::Disabled,
            default_cursor_style: CursorStyle {
                blinking: true,
                ..Default::default()
            },
            ..Config::default()
        }
    }

    fn new(size: Size) -> Self {
        let listener = Listener::default();
        Self {
            term: Term::new(Self::config(size), &size, listener.clone()),
            parser: Processor::new(),
            listener,
        }
    }

    fn flush_expired(&mut self) {
        if self
            .parser
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|t| Instant::now() >= t)
        {
            self.parser.stop_sync(&mut self.term);
        }
    }

    /// Keep the wire byte count (not the decoded string length) for ACK and resume.
    pub(crate) fn feed(&mut self, term: u32, data: &str, bytes: u32) -> Vec<u8> {
        self.flush_expired();
        self.parser.advance(&mut self.term, data.as_bytes());
        let mut reply = String::new();
        let mut bell = false;
        for event in self.listener.0.lock().unwrap().drain(..) {
            match event {
                Event::Bell => bell = true,
                Event::PtyWrite(s) => reply += &s,
                Event::ColorRequest(index, format) => reply += &format(self.rgb(index)),
                Event::TextAreaSizeRequest(format) => {
                    reply += &format(WindowSize {
                        num_cols: self.term.columns() as u16,
                        num_lines: self.term.screen_lines() as u16,
                        cell_width: 1,
                        cell_height: 1,
                    })
                }
                _ => (),
            }
        }
        json!({"type":"terminalUpdate", "term":term, "bytes":bytes, "reply":reply, "bell":bell})
            .to_string()
            .into_bytes()
    }

    fn action(&mut self, action: Action) -> String {
        let mode = *self.term.mode();
        let data = match action {
            Action::Resize { cols, rows } => {
                let size = Size::new(cols, rows);
                self.term.set_options(Self::config(size));
                self.term.resize(size);
                return String::new();
            }
            Action::Scroll { lines, x, y } => {
                if let Some(data) = input::wheel(
                    mode,
                    lines,
                    x.min(self.term.columns() - 1),
                    y.min(self.term.screen_lines() - 1),
                ) {
                    return data;
                }
                self.term
                    .scroll_display(Scroll::Delta(lines.clamp(-10000, 10000)));
                return String::new();
            }
            Action::Bottom => String::new(),
            Action::Copy => {
                let first =
                    self.term.screen_lines() as i32 - self.term.total_lines().min(2000) as i32;
                return self
                    .term
                    .bounds_to_string(
                        Point::new(Line(first), Column(0)),
                        Point::new(self.term.bottommost_line(), self.term.last_column()),
                    )
                    .trim_end()
                    .to_owned();
            }
            Action::Key { name, mods } => {
                input::key(&name, mods, mode.contains(TermMode::APP_CURSOR))
            }
            Action::Text { text, mods } => input::text(&text, mods),
            Action::Paste { text, enter } => {
                input::paste(&text, enter, mode.contains(TermMode::BRACKETED_PASTE))
            }
        };
        if self.term.grid().display_offset() != 0 {
            self.term.scroll_display(Scroll::Bottom);
        }
        data
    }
}
