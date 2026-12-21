//! 在本地 socketpair 的另一端跑 EIS，不需要图形桌面，也不往本机注入输入。

use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use airhand_proto::session::MouseButton;
use reis::eis::{self, Request, device::Request as DeviceRequest};
use reis::handshake::EisHandshaker;
use xkbcommon::xkb;

use super::*;

async fn send(input: &Input, index: u8, event: InputEvent) {
    let (done, wait) = oneshot::channel();
    input
        .tx
        .send(Command {
            generation: input.generation,
            index,
            event,
            done,
        })
        .await
        .unwrap();
    wait.await.unwrap();
}

async fn request(server: &eis::Context) -> Request {
    loop {
        if let Some(msg) = server.pending_request() {
            let PendingRequestResult::Request(req) = msg else {
                panic!("{msg:?}")
            };
            return req;
        }
        ready(server, IOCondition::IN).await;
        server.read().unwrap();
    }
}

pub(in crate::host) struct Devices {
    absolute: eis::Device,
    keyboard: Option<(eis::Keyboard, eis::Text)>,
}

pub(in crate::host) async fn setup(server: &eis::Context, granted: u32) -> Devices {
    let mut handshake = EisHandshaker::new(server, 7);
    let hello = loop {
        if let Some(hello) = handshake.handle_request(request(server).await).unwrap() {
            break hello;
        }
    };
    assert_eq!(hello.context_type, eis::handshake::ContextType::Sender);
    let seat = hello.connection.seat(1);
    seat.capability(1, "ei_pointer");
    seat.capability(2, "ei_pointer_absolute");
    seat.capability(4, "ei_button");
    seat.capability(8, "ei_scroll");
    seat.capability(16, "ei_keyboard");
    seat.capability(32, "ei_text");
    seat.capability(64, "ei_touchscreen");
    seat.done();
    server.flush().unwrap();
    let Request::Seat(_, eis::seat::Request::Bind { capabilities }) = request(server).await else {
        panic!("no seat binding")
    };
    assert_eq!(capabilities, if granted & KEYBOARD != 0 { 63 } else { 15 });
    // 模拟 GNOME：相对和绝对指针分属不同设备。v2 不发 ready，v3 必须先发 ready。
    let relative = seat.device(2);
    relative.device_type(eis::device::DeviceType::Virtual);
    relative.interface::<eis::Pointer>(1);
    relative.interface::<eis::Button>(1);
    let keyboard = (granted & KEYBOARD != 0).then(|| {
        let keyboard = relative.interface::<eis::Keyboard>(1);
        let map = xkb::Keymap::new_from_names(&xkb::Context::new(0), "", "", "us,de", "", None, 0)
            .unwrap()
            .get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(map.as_bytes()).unwrap();
        keyboard.keymap(
            eis::keyboard::KeymapType::Xkb,
            map.len() as u32,
            file.as_fd(),
        );
        (keyboard, relative.interface::<eis::Text>(1))
    });
    relative.done();
    relative.resumed(8);
    let device = seat.device(3);
    device.device_type(eis::device::DeviceType::Virtual);
    device.interface::<eis::PointerAbsolute>(1);
    device.interface::<eis::Button>(1);
    device.interface::<eis::Scroll>(1);
    device.region_mapping_id("left");
    device.region(0, 0, 1920, 1080, 1.);
    device.region_mapping_id("right");
    device.region(1920, 80, 2304, 1440, 4. / 3.);
    device.done();
    server.flush().unwrap();
    assert!(matches!(
        request(server).await,
        Request::Device(
            _,
            DeviceRequest::StartEmulating {
                last_serial: 8,
                sequence: 1
            }
        )
    ));
    assert!(matches!(
        request(server).await,
        Request::Device(_, DeviceRequest::Ready)
    ));
    device.resumed(9);
    server.flush().unwrap();
    assert!(matches!(
        request(server).await,
        Request::Device(
            _,
            DeviceRequest::StartEmulating {
                last_serial: 9,
                sequence: 2
            }
        )
    ));
    Devices {
        absolute: device,
        keyboard,
    }
}

async fn pair(granted: u32) -> (Channel, Driver, eis::Context, Devices) {
    let (a, b) = UnixStream::pair().unwrap();
    let server = eis::Context::new(a).unwrap();
    let ids = vec!["right".into(), "left".into()];
    let (result, device) = tokio::join!(
        Driver::connect(b.into(), granted, ids),
        setup(&server, granted)
    );
    let (input, driver) = result.unwrap();
    (input, driver, server, device)
}

fn run(test: impl Future<Output = ()>) {
    glib::MainContext::new().block_on(async {
        tokio::select! {
            _ = test => (),
            _ = glib::timeout_future(Duration::from_secs(5)) => panic!("EIS test timed out"),
        }
    })
}

fn motion(x: f32, y: f32) -> InputEvent {
    InputEvent::MouseMove { stream: 0, x, y }
}

fn button(down: bool) -> InputEvent {
    InputEvent::MouseButton {
        button: MouseButton::Left,
        down,
    }
}

fn key(down: bool) -> InputEvent {
    InputEvent::Key {
        code: "KeyA".into(),
        down,
        caps_lock: None,
    }
}

#[test]
fn gnome_fractional_scale_reaches_the_last_logical_pixel() {
    // #355：视频 3072×1920，EIS 区域 2304×1440。Mutter 对 EIS 不再除以 scale。
    let region = Region {
        x: 0,
        y: 0,
        width: 2304,
        height: 1440,
        scale: 4. / 3.,
        mapping_id: Some("monitor".into()),
    };
    assert_eq!(position(&region, 1., 1.), Some((2303., 1439.)));
    assert_eq!(position(&region, 0., 0.), Some((0., 0.)));
    assert_eq!(position(&region, 0., f32::INFINITY), None);
    assert_eq!(position(&Region { width: 0, ..region }, 0., 0.), None);
}

pub(in crate::host) async fn framed(server: &eis::Context, serial: u32) -> Request {
    let event = request(server).await;
    assert!(matches!(request(server).await,
        Request::Device(_, DeviceRequest::Frame { last_serial, timestamp })
            if last_serial == serial && timestamp > 0));
    event
}

#[test]
fn scaled_region_matches_stream_not_order_and_frames_use_last_serial() {
    run(async {
        let (channel, driver, server, _) = pair(POINTER | KEYBOARD).await;
        let input = channel.injector();
        let exercise = async {
            for (index, x, y, expected) in [
                (0, 1., 1., (4223., 1519.)),
                (0, 0.5, 0.5, (3071.5, 799.5)),
                (0, -0.5, 2., (1920., 1519.)),
                (1, 1., 1., (1919., 1079.)),
            ] {
                send(&input, index, motion(x, y)).await;
                let Request::PointerAbsolute(
                    _,
                    eis::pointer_absolute::Request::MotionAbsolute { x, y },
                ) = framed(&server, 9).await
                else {
                    panic!("no absolute motion")
                };
                assert_eq!((x, y), expected);
            }
            for event in [
                InputEvent::Wheel { dx: 60, dy: 60 },
                InputEvent::Wheel { dx: 60, dy: 60 },
                button(true),
                button(true),
                key(true),
                key(true),
                InputEvent::ReleaseAll,
                InputEvent::MouseDelta { dx: -2, dy: 5 },
                InputEvent::Text {
                    text: "你好".into(),
                },
            ] {
                send(&input, 0, event).await;
            }
            assert!(matches!(
                framed(&server, 9).await,
                Request::Scroll(_, eis::scroll::Request::ScrollDiscrete { x: 120, y: -120 })
            ));
            assert!(matches!(
                framed(&server, 9).await,
                Request::Button(
                    _,
                    eis::button::Request::Button {
                        button: 0x110,
                        state: ButtonState::Press
                    }
                )
            ));
            for state in [KeyState::Press, KeyState::Released] {
                assert!(
                    matches!(framed(&server, 9).await, Request::Keyboard(_, eis::keyboard::Request::Key { key: 30, state: s }) if s == state)
                );
            }
            assert!(matches!(
                framed(&server, 9).await,
                Request::Button(
                    _,
                    eis::button::Request::Button {
                        button: 0x110,
                        state: ButtonState::Released
                    }
                )
            ));
            assert!(matches!(
                framed(&server, 9).await,
                Request::Pointer(_, eis::pointer::Request::MotionRelative { x: -2., y: 5. })
            ));
            assert!(
                matches!(framed(&server, 9).await, Request::Text(_, eis::text::Request::Utf8 { text }) if text == "你好")
            );
        };
        tokio::select! {
            _ = exercise => (),
            result = driver.run() => panic!("unexpected disconnect: {result:?}"),
        }
    });
}

#[test]
fn pause_clears_held_buttons_and_missing_mapping_cannot_click_stale_position() {
    run(async {
        let (_input, mut driver, server, devices) = pair(POINTER).await;
        let device = devices.absolute;
        driver.apply(0, motion(1., 1.)).await.unwrap();
        driver.apply(0, button(true)).await.unwrap();
        driver.socket.flush().unwrap();
        assert!(matches!(
            framed(&server, 9).await,
            Request::PointerAbsolute(..)
        ));
        assert!(matches!(framed(&server, 9).await, Request::Button(..)));
        device.paused(10);
        server.flush().unwrap();
        driver.socket.read().unwrap();
        driver.dispatch().unwrap();
        assert!(driver.buttons.is_empty());
        driver.apply(0, motion(0., 0.)).await.unwrap();
        driver.apply(0, button(true)).await.unwrap();
        driver.apply(0, key(true)).await.unwrap();
        device.resumed(11);
        server.flush().unwrap();
        driver.socket.read().unwrap();
        driver.dispatch().unwrap();
        driver.apply(0, motion(f32::NAN, 0.)).await.unwrap();
        driver.apply(0, button(true)).await.unwrap();
        driver.mappings[0] = "unknown".into();
        driver.apply(0, motion(0., 0.)).await.unwrap();
        driver.apply(0, button(true)).await.unwrap();
        driver.apply(1, motion(0., 0.)).await.unwrap();
        driver.socket.flush().unwrap();
        assert!(matches!(
            request(&server).await,
            Request::Device(
                _,
                DeviceRequest::StartEmulating {
                    last_serial: 11,
                    sequence: 3
                }
            )
        ));
        assert!(matches!(
            framed(&server, 11).await,
            Request::PointerAbsolute(..)
        ));
        drop(server);
        assert!(driver.run().await.is_err());
    });
}

#[test]
fn old_injector_cannot_release_new_injectors_keys() {
    run(async {
        let (channel, driver, server, _) = pair(POINTER | KEYBOARD).await;
        let old = channel.injector();
        let new = channel.injector();
        let exercise = async {
            send(&old, 0, button(true)).await;
            send(&new, 0, key(true)).await;
            send(&old, 0, InputEvent::ReleaseAll).await;
            send(&new, 0, motion(0., 0.)).await;
            send(&new, 0, key(false)).await;
            for expected in [ButtonState::Press, ButtonState::Released] {
                assert!(matches!(framed(&server, 9).await,
                    Request::Button(_, eis::button::Request::Button { state, .. }) if state == expected));
            }
            assert!(matches!(framed(&server, 9).await, Request::Keyboard(..)));
            assert!(matches!(
                framed(&server, 9).await,
                Request::PointerAbsolute(..)
            ));
            assert!(matches!(framed(&server, 9).await, Request::Keyboard(..)));
        };
        tokio::select! {
            _ = exercise => (),
            result = driver.run() => panic!("unexpected disconnect: {result:?}"),
        }
    });
}

#[test]
fn closing_a_session_releases_held_input_before_disconnecting() {
    run(async {
        let (_channel, mut driver, server, _) = pair(POINTER | KEYBOARD).await;
        driver.apply(0, button(true)).await.unwrap();
        driver.apply(0, key(true)).await.unwrap();
        drop(driver);
        assert!(matches!(framed(&server, 9).await, Request::Button(..)));
        assert!(matches!(framed(&server, 9).await, Request::Keyboard(..)));
        assert!(matches!(
            framed(&server, 9).await,
            Request::Keyboard(
                _,
                eis::keyboard::Request::Key {
                    state: KeyState::Released,
                    ..
                }
            )
        ));
        assert!(matches!(
            framed(&server, 9).await,
            Request::Button(
                _,
                eis::button::Request::Button {
                    state: ButtonState::Released,
                    ..
                }
            )
        ));
        for _ in 0..2 {
            assert!(matches!(
                request(&server).await,
                Request::Device(_, DeviceRequest::StopEmulating { last_serial: 9 })
            ));
        }
        assert!(matches!(
            request(&server).await,
            Request::Connection(_, eis::connection::Request::Disconnect)
        ));
    });
}

#[test]
fn keyboard_text_waits_for_modifiers_and_uses_the_advertised_keymap() {
    run(async {
        let (_channel, mut driver, server, devices) = pair(POINTER | KEYBOARD).await;
        let (keyboard, text) = devices.keyboard.unwrap();
        text.destroyed(10);
        keyboard.modifiers(11, 1, 0, 0, 0);
        server.flush().unwrap();
        driver.socket.read().unwrap();
        driver.dispatch().unwrap();
        let reply = async {
            let Request::Connection(_, eis::connection::Request::Sync { callback }) =
                request(&server).await
            else {
                panic!("missing keyboard sync")
            };
            // 模拟 Shift 已抬起、切换到德语布局。
            keyboard.modifiers(12, 0, 0, 0, 1);
            callback.done(0);
            server.flush().unwrap();
        };
        tokio::join!(driver.type_text("y"), reply).0.unwrap();
        driver.socket.flush().unwrap();
        for expected in [KeyState::Press, KeyState::Released] {
            assert!(matches!(framed(&server, 12).await,
                Request::Keyboard(_, eis::keyboard::Request::Key { key: 44, state }) if state == expected));
        }
    });
}
