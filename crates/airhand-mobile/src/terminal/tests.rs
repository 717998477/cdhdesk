use std::time::Duration;

use airhand_link::controller::{SessionEvent, SessionUi};
use airhand_proto::terminal::{CHUNK, MAX_TERMINALS, WINDOW};
use serde_json::Value;

use super::*;
use crate::ctl::Cmd;
use crate::session_queue::SessionQueue;

fn output(queue: &SessionQueue, term: u32, data: &str, bytes: u32) {
    queue
        .event(SessionEvent::TerminalOutput {
            term,
            data: data.into(),
            bytes,
        })
        .unwrap();
}

fn poll(queue: &SessionQueue) -> Value {
    serde_json::from_slice(&queue.pop(Duration::ZERO).unwrap()).unwrap()
}

fn data(screen: i64, args: Value) -> String {
    let json = action(screen, &args.to_string()).unwrap();
    serde_json::from_str::<Value>(&json).unwrap()["data"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn mobile_screen_command_keeps_resume_and_64_bit_handle() {
    let request = json!({
        "cmd": "openScreen", "screen": 1_i64 << 42, "term": 37, "sid": 2,
        "size": {"cols": 60, "rows": 25},
        "resume": {"token":"0f".repeat(16), "offset": 1_u64 << 39}
    });
    let Cmd::OpenScreen {
        sid,
        term,
        screen,
        size,
        resume,
    } = serde_json::from_value(request).unwrap()
    else {
        panic!("not a local screen")
    };
    assert_eq!(
        (sid, term, screen, size.cols, size.rows),
        (2, 37, 1 << 42, 60, 25)
    );
    assert_eq!(resume.unwrap().offset, 1 << 39);
}

#[test]
fn tabs_route_updates_independently_and_resume_parser_state() {
    let queue = SessionQueue::default();
    let a = create(40, 6);
    let b = create(40, 6);
    queue.bind(1, &lookup(a).unwrap());
    queue.bind(2, &lookup(b).unwrap());
    output(&queue, 1, "一", 3);
    output(&queue, 1, "\x1b[?1h\x1b[?2004h", 14);
    output(&queue, 2, "second\x07\x1b[6n", 11);
    output(&queue, 1, "\x1b[", 2);
    // No decoded output in the UI queue; only cumulative wire counts and terminal replies.
    assert_eq!(
        poll(&queue),
        json!({"type":"terminalUpdate","term":1,"bytes":17,"reply":"","bell":false})
    );
    assert_eq!(
        poll(&queue),
        json!({"type":"terminalUpdate","term":2,"bytes":11,"reply":"\x1b[1;7R","bell":true})
    );
    assert_eq!(poll(&queue)["bytes"], 2);
    queue.close();

    let next = SessionQueue::default();
    next.bind(3, &lookup(a).unwrap());
    output(&next, 3, "31mred", 6);
    assert_eq!(poll(&next)["term"], 3);
    let key = json!({"op":"key","name":"ArrowUp","mods":0});
    assert_eq!(data(a, key.clone()), "\x1bOA");
    assert_eq!(data(b, key), "\x1b[A");
    let paste = json!({"op":"paste","text":"ok","enter":true});
    assert_eq!(data(a, paste.clone()), "\x1b[200~ok\x1b[201~\r");
    assert_eq!(data(b, paste), "ok\r");
    assert_eq!(data(a, json!({"op":"copy"})), "一red");
    assert_eq!(data(b, json!({"op":"copy"})), "second");
    assert_eq!(data(a, json!({"op":"text","text":" ","mods":4})), "\0");
    output(&next, 3, "late", 4);
    release(a);
    assert!(next.pop(Duration::ZERO).unwrap().is_empty());
    assert!(frame(a, true).is_none());
    assert_eq!(data(b, json!({"op":"copy"})), "second");
    release(b);
}

fn u16_at(b: &[u8], at: usize) -> usize {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap()) as usize
}

// Decode exactly the same row/run boundaries as both native views.
fn rows(b: &[u8]) -> Vec<usize> {
    let mut i = 14;
    let mut seen = vec![];
    while i < b.len() {
        let y = u16_at(b, i);
        assert!(y < u16_at(b, 2));
        seen.push(y);
        let count = u16_at(b, i + 2);
        i += 4;
        for _ in 0..count {
            let x = u16_at(b, i);
            let width = u16_at(b, i + 2);
            assert!(x + width <= u16_at(b, 0));
            let len = u16_at(b, i + 14);
            i += 16;
            std::str::from_utf8(&b[i..i + len]).unwrap();
            i += len;
        }
    }
    assert_eq!(i, b.len());
    seen
}

#[test]
fn frame_tracks_damage_colors_unicode_and_cursor() {
    let mut s = Screen::new(Size(40, 4));
    s.feed(1, "\x1b[1;4;38;2;1;2;3;48;5;196mABC\x1b[0m中e\u{301}🙂", 0);
    let f = s.frame(true);
    assert_eq!(rows(&f), [0, 1, 2, 3]);
    assert_eq!(u16_at(&f, 4), 8);
    assert_eq!(u16_at(&f, 8) & 7, 5); // visible blinking block
    assert_eq!(u16_at(&f, 16), 4);
    assert_eq!(u16_at(&f, 20), 3);
    assert_eq!(&f[22..26], &0xff010203u32.to_le_bytes());
    assert_eq!(&f[26..30], &0xffff0000u32.to_le_bytes());
    assert_eq!(u16_at(&f, 30), 5);
    assert_eq!(&f[34..37], b"ABC");
    assert_eq!(u16_at(&f, 39), 2);
    s.feed(1, "\x1b[?25l!", 0);
    let f = s.frame(false);
    assert_eq!(rows(&f), [0]);
    assert_eq!(u16_at(&f, 8) & 3, 0);
    s.feed(1, "\x1b[?25h\x1b[6 q", 0);
    assert_eq!(u16_at(&s.frame(false), 8) & 7, 3); // steady beam
}

#[test]
fn fullscreen_color_queries_and_sgr_wheel() {
    let mut s = Screen::new(Size(48, 14));
    // A TUI may enable several mouse modes before querying its theme, across packets.
    s.feed(
        1,
        "\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b]10;",
        0,
    );
    let msg = s.feed(1, "?\x07\x1b]11;?\x07\x1b]4;2;?\x07\x1b[c", 0);
    let reply = serde_json::from_slice::<Value>(&msg).unwrap();
    assert_eq!(
        reply["reply"],
        concat!(
            "\x1b]10;rgb:e3e3/e6e6/efef\x07",
            "\x1b]11;rgb:0b0b/0d0d/1414\x07",
            "\x1b]4;2;rgb:3535/d4d4/9a9a\x07",
            "\x1b[?6c",
        )
    );
    s.feed(1, "\x1b[48;2;18;48;36m  ok  \x1b[49m", 0);
    let frame = s.frame(true);
    assert_eq!(u16_at(&frame, 20), 6); // including trailing spaces
    assert_eq!(&frame[26..30], &0xff123024u32.to_le_bytes());
    let wheel = |lines| Action::Scroll { lines, x: 2, y: 4 };
    assert_eq!(s.action(wheel(1)), "\x1b[<64;3;5M");
    assert_eq!(s.action(wheel(-1)), "\x1b[<65;3;5M");
}

#[test]
fn scrollback_and_full_screen_wheel_do_not_mix() {
    let mut s = Screen::new(Size(10, 3));
    s.feed(1, "1\r\n2\r\n3\r\n4\r\n5", 0);
    let scroll = || Action::Scroll {
        lines: 1,
        x: 2,
        y: 1,
    };
    assert_eq!(s.action(scroll()), "");
    let f = s.frame(false);
    assert_eq!(u16_at(&f, 10), 1);
    assert_eq!(u16_at(&f, 12), 2);
    s.action(Action::Bottom);
    s.feed(1, "\x1b[?1049h\x1b[?1h", 0);
    assert_eq!(s.action(scroll()), "\x1bOA");
    s.feed(1, "\x1b[?1000h\x1b[?1006h", 0);
    assert_eq!(s.action(scroll()), "\x1b[<64;3;2M");
    s.feed(1, "\x1b[?1049l", 0);
    assert_eq!(s.action(Action::Copy), "1\n2\n3\n4\n5");
    s.action(Action::Resize { cols: 15, rows: 5 });
    let f = s.frame(false);
    assert_eq!(rows(&f), [0, 1, 2, 3, 4]);
}

#[test]
fn eight_streams_consume_bounded_windows_without_drawing_background_tabs() {
    let q = SessionQueue::default();
    let ids: Vec<_> = (0..MAX_TERMINALS)
        .map(|term| {
            let id = create(80, 32);
            q.bind(term as u32, &lookup(id).unwrap());
            id
        })
        .collect();
    let block = "0123456789abcd\r\n".repeat(CHUNK / 16);
    let start = Instant::now();
    for _ in 0..2 {
        for _ in 0..WINDOW as usize / CHUNK {
            for term in 0..MAX_TERMINALS {
                output(&q, term as u32, &block, CHUNK as u32);
            }
        }
        let mut bytes = [0u64; MAX_TERMINALS];
        while let Some(update) = q.pop(Duration::ZERO) {
            let event: Value = serde_json::from_slice(&update).unwrap();
            bytes[event["term"].as_u64().unwrap() as usize] += event["bytes"].as_u64().unwrap();
        }
        assert_eq!(bytes, [WINDOW; MAX_TERMINALS]);
        assert_eq!(rows(&frame(ids[0], true).unwrap()).len(), 32);
    }
    eprintln!("8 tabs, 2 MiB: {:?}", start.elapsed());
    for id in ids {
        let f = frame(id, true).unwrap();
        assert_eq!(u16_at(&f, 12), 2500);
        assert_eq!(rows(&f).len(), 32);
        release(id);
    }
}
