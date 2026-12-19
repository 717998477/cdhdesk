use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use airhand_proto::session::{CursorVisibility, InputEvent, MouseButton};
use tokio::sync::mpsc;
use wayland_client::Connection;

use super::{Event, KEYBOARD, POINTER, run_on};
use crate::host::{capture, input::InjectorThread};

struct Sway(Child);

impl Drop for Sway {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn socket(dir: &Path, prefix: &str) -> PathBuf {
    use std::os::unix::fs::FileTypeExt;
    let start = Instant::now();
    loop {
        for item in std::fs::read_dir(dir).unwrap().flatten() {
            if item.file_name().to_string_lossy().starts_with(prefix)
                && item.file_type().unwrap().is_socket()
            {
                return item.path();
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no {prefix} socket"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// 只连接在私有临时目录中启动的无头 Sway；不使用当前桌面的套接字或配置。
#[tokio::test]
#[ignore = "requires sway and swaymsg"]
async fn wlr_headless() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::write(
        &config,
        "xwayland disable\n\
         output HEADLESS-2 scale 2\n\
         bindsym Ctrl+F8 workspace number 7\n\
         bindsym --whole-window button3 workspace number 8\n",
    )
    .unwrap();
    let _sway = Sway(
        Command::new("sway")
            .arg("-c")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("WLR_BACKENDS", "headless")
            .env("WLR_HEADLESS_OUTPUTS", "2")
            .env("WLR_RENDERER", "pixman")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env_remove("SWAYSOCK")
            .spawn()
            .unwrap(),
    );
    let ipc = socket(dir.path(), "sway-ipc");
    let wl = socket(dir.path(), "wayland-");
    let msg = |args: &[&str]| {
        let out = Command::new("swaymsg")
            .arg("-s")
            .arg(&ipc)
            .arg("-r")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out);
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let workspace = |number: i64| {
        let start = Instant::now();
        loop {
            let list = msg(&["-t", "get_workspaces"]);
            if let Some(w) = list.as_array().unwrap().iter().find(|w| w["num"] == number) {
                return w["output"].as_str().unwrap().to_owned();
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "workspace {number}: {list}"
            );
            std::thread::sleep(Duration::from_millis(30));
        }
    };
    for view_only in [true, false] {
        let conn = Connection::from_socket(UnixStream::connect(&wl).unwrap()).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let worker = std::thread::spawn(move || run_on(conn, &tx, view_only).unwrap());
        let Some(Event::Started(share)) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
        else {
            panic!("no wlr desktop")
        };
        assert_eq!(
            share.devices(),
            if view_only { 0 } else { KEYBOARD | POINTER }
        );
        let displays = share.displays();
        assert_eq!(displays.len(), 2);
        let second = displays.iter().find(|d| d.name == "HEADLESS-2").unwrap();
        let source = capture::Source::Wayland(share.clone(), second.index);
        let sub = source.subscribe(30, 0, true);
        let slot = sub.slot();
        slot.wait_change(0, u64::MAX, Duration::from_secs(6), true);
        let (seq, frame) = slot
            .try_newer(0, true)
            .unwrap_or_else(|| panic!("{:?}", slot.error()));
        assert_eq!(
            (frame.width, frame.height),
            (second.width * 2, second.height * 2)
        );
        assert_eq!(slot.cursor().visibility, CursorVisibility::InFrame);
        if !view_only {
            let mut input = InjectorThread::wayland(share);
            let key = |code: &str, down| InputEvent::Key {
                code: code.to_string(),
                down,
                caps_lock: None,
            };
            input.handle(
                vec![
                    InputEvent::Text {
                        text: "测试😀".into(),
                    },
                    key("ControlLeft", true),
                    key("F8", true),
                    InputEvent::ReleaseAll,
                ],
                &displays,
            );
            workspace(7);
            input.handle(
                vec![
                    InputEvent::MouseMove {
                        x: 0.5,
                        y: 0.5,
                        stream: second.index,
                    },
                    InputEvent::MouseButton {
                        button: MouseButton::Right,
                        down: true,
                    },
                    InputEvent::ReleaseAll,
                ],
                &displays,
            );
            assert_eq!(workspace(8), "HEADLESS-2");
            slot.wait_change(seq, u64::MAX, Duration::from_secs(3), true);
            assert!(slot.try_newer(seq, true).is_some(), "no damaged frame");
            msg(&["output", "HEADLESS-2", "scale", "1"]);
            let Some(Event::Layout(next)) = tokio::time::timeout(Duration::from_secs(3), rx.recv())
                .await
                .unwrap()
            else {
                panic!("no layout update")
            };
            assert_eq!(next.displays[second.index as usize].width, frame.width);
        }
        drop(sub);
        drop(rx);
        assert!(worker.join().unwrap());
    }
}
