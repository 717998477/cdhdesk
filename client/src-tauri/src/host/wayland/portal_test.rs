//! 私有 D-Bus 上的简化门户。检查实际发出的 a{sv}，不需要桌面、PipeWire 或真实授权。

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::config;

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn connect(address: &str) -> DBusConnection {
    DBusConnection::for_address_sync(
        address,
        DBusConnectionFlags::AUTHENTICATION_CLIENT | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )
    .unwrap()
}

#[test]
#[ignore = "requires dbus-daemon"]
fn portal_restore() {
    let mut daemon = Daemon(
        Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let address = BufReader::new(daemon.0.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    let bus = connect(&address);
    let (ready, started) = std::sync::mpsc::channel();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (sent, calls) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        glib::MainContext::new().block_on(async {
        let service = connect(&address);
        service.call_sync(
            Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus",
            "RequestName", Some(&(BUS, 0u32).to_variant()), None, DBusCallFlags::NONE,
            1000, gio::Cancellable::NONE,
        ).unwrap();
        for (interface, select) in [(CAST, "SelectSources"), (DESKTOP, "SelectDevices")] {
            let info = gio::DBusNodeInfo::for_xml(&format!(r#"<node><interface name="{interface}">
                <property name="version" type="u" access="read"/>
                <property name="AvailableDeviceTypes" type="u" access="read"/>
                <property name="AvailableCursorModes" type="u" access="read"/>
                <method name="CreateSession"><arg type="a{{sv}}"/><arg direction="out" type="o"/></method>
                <method name="{select}"><arg type="o"/><arg type="a{{sv}}"/><arg direction="out" type="o"/></method>
                <method name="Start"><arg type="o"/><arg type="s"/><arg type="a{{sv}}"/><arg direction="out" type="o"/></method>
            </interface></node>"#)).unwrap().lookup_interface(interface).unwrap();
            let sent = sent.clone();
            let seq = AtomicU32::new(0);
            service.register_object(PATH, &info, move |bus, sender, _, _, method, args, invocation| {
                let mut result = Dict::new();
                match method {
                    "CreateSession" => {
                        result.insert("session_handle".into(), "/test/session".to_variant());
                    }
                    "Start" => {
                        let n = seq.fetch_add(1, Ordering::Relaxed);
                        result.insert("streams".into(), vec![(47u32, Dict::new())].to_variant());
                        result.insert("devices".into(), KEYBOARD.to_variant());
                        result.insert("restore_token".into(), format!("{interface}_{n}").to_variant());
                    }
                    _ => {
                        let options = args.child_get::<Dict>(1);
                        let _ = sent.send((method.to_owned(), options));
                    }
                }
                let path = ObjectPath::try_from("/test/request").unwrap();
                invocation.return_value(Some(&(&path,).to_variant()));
                let _ = bus.emit_signal(Some(sender), &path, "org.freedesktop.portal.Request",
                    "Response", Some(&(0u32, result).to_variant()));
            }, |_, _, _, _, name| {
                (if name == "version" { 4u32 } else { KEYBOARD | POINTER }).to_variant()
            }, |_, _, _, _, _, _| false).unwrap();
        }
        ready.send(()).unwrap();
        let _ = stopped.await;
        let _ = service.close_sync(gio::Cancellable::NONE);
    })
    });
    started.recv_timeout(Duration::from_secs(3)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let key = [7; 32];
    config::TEST_PATH.with(|p| *p.borrow_mut() = Some(dir.path().join("config.toml")));
    std::fs::write(
        config::path().unwrap(),
        format!(
            "wayland_mode = 'remember'\n[[paired]]\nkey = '{}'\n",
            airhand_link::secure::hex(&key)
        ),
    )
    .unwrap();
    let context = glib::MainContext::new();
    for (view_only, remember, expected) in [
        (false, false, None),
        (false, true, None),
        (true, true, None),
        (false, true, Some(format!("{DESKTOP}_1"))),
        (true, true, Some(format!("{CAST}_0"))),
        (false, true, Some(format!("{DESKTOP}_2"))),
    ] {
        let (closed, _rx) = mpsc::unbounded_channel();
        let (session, grant) = context
            .block_on(share(&bus, closed, view_only, remember.then_some(key)))
            .unwrap()
            .unwrap();
        assert_eq!(session.devices, if view_only { 0 } else { KEYBOARD });
        assert_eq!(grant.is_some(), remember);
        let options = |method| {
            let (name, options) = calls.try_recv().unwrap();
            assert_eq!(name, method);
            options
        };
        let check = |opts: Dict, persist: bool| {
            assert_eq!(
                opts.get("persist_mode").and_then(Variant::get::<u32>),
                persist.then_some(2)
            );
            assert_eq!(
                opts.get("restore_token").and_then(Variant::str),
                expected.as_deref().filter(|_| persist)
            );
        };
        if !view_only {
            check(options("SelectDevices"), remember);
        }
        check(options("SelectSources"), remember && view_only);
    }
    config::TEST_PATH.with(|p| *p.borrow_mut() = None);
    let _ = stop.send(());
    worker.join().unwrap();
}
