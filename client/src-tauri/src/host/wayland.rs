//! Wayland 被控端：每个确认了握手的控制端各有一个会话。默认向桌面门户申请，屏幕和输入必须在
//! 同一个 RemoteDesktop 会话里；只有 ScreenCast 的桌面可以只看。绝不拿另一个控制端的
//! 授权，也不在拒绝 / 撤销后换后端或反复弹窗。只有本机明确选择 wlr 才直接连合成器。
//!
//! GDBus 的信号交给订阅时的 GLib 主循环。单独开一条总线连接和一个线程，不依赖托盘的
//! 主循环（headless_host 也能用）。会话丢掉接收端时关连接，连还没回答的授权对话框也会撤下。

use std::collections::HashMap;
use std::os::fd::{FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use airhand_proto::session::{DisplayInfo, StreamView};
use anyhow::{Context, Result, bail, ensure};
use gio::prelude::*;
use gio::{DBusCallFlags, DBusConnection, DBusConnectionFlags, DBusSignalFlags};
use glib::Variant;
use glib::variant::{Handle, ObjectPath};
use tokio::sync::mpsc;

use super::input::eis;
use crate::config::wayland::{self, Grant, Mode};

#[cfg(test)]
mod portal_test;
pub(crate) mod wlr;

const BUS: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";
const SESSION: &str = "org.freedesktop.portal.Session";
const EMBEDDED: u32 = 2;
pub const KEYBOARD: u32 = 1;
pub const POINTER: u32 = 2;

type Dict = HashMap<String, Variant>;

/// XWayland 也有 DISPLAY；反过来，纯 Wayland 不一定有 DISPLAY。
pub fn active() -> bool {
    static ACTIVE: OnceLock<bool> = OnceLock::new();
    *ACTIVE.get_or_init(|| {
        std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
            || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty())
            || super::x11::X11::connect().is_ok_and(|x| x.has_extension("XWAYLAND"))
    })
}

pub struct Sharing {
    pub view: Vec<StreamView>,
    pub audio: bool,
    pub session: Option<Share>,
    events: Option<mpsc::UnboundedReceiver<Event>>,
}

#[derive(Clone)]
pub enum Share {
    Portal(Arc<Session>),
    Wlr(Arc<wlr::Desktop>),
}

impl Share {
    pub fn displays(&self) -> Vec<DisplayInfo> {
        match self {
            Self::Portal(session) => session.displays(),
            Self::Wlr(desktop) => desktop.displays.clone(),
        }
    }

    pub fn devices(&self) -> u32 {
        match self {
            Self::Portal(session) => session.devices,
            Self::Wlr(desktop) => desktop.devices(),
        }
    }
}

pub enum Event {
    Waiting,
    Started(Share),
    Layout(Arc<wlr::Desktop>),
    /// 本机用户取消了授权，或从系统界面停止了共享
    Closed,
    /// 没有可用的门户、PipeWire 插件等
    Failed,
}

impl Sharing {
    pub fn new(view: Vec<StreamView>, audio: bool) -> Self {
        Self {
            view,
            audio,
            session: None,
            events: None,
        }
    }

    pub fn confirmed(&mut self, view_only: bool, controller: Option<[u8; 32]>) {
        let (tx, rx) = mpsc::unbounded_channel();
        self.events = Some(rx);
        let mode = wayland::current();
        if let Err(e) = std::thread::Builder::new()
            .name("airhand-wayland".into())
            .spawn(move || {
                if let Err(e) = serve(&tx, view_only, controller, mode) {
                    tracing::warn!("can't share the Wayland desktop: {e:#}");
                    let _ = tx.send(Event::Failed);
                }
            })
        {
            tracing::warn!("can't start the Wayland thread: {e}");
        }
    }

    pub async fn next(&mut self) -> Event {
        let Some(rx) = &mut self.events else {
            return std::future::pending().await;
        };
        let event = match rx.recv().await {
            // 监视线程异常退出、合成器断开等也不能让已经授权的会话继续。
            None | Some(Event::Failed) if self.session.is_some() => Event::Closed,
            other => other.unwrap_or(Event::Failed),
        };
        if matches!(event, Event::Closed | Event::Failed) {
            self.events = None;
        }
        event
    }
}

fn serve(
    tx: &mpsc::UnboundedSender<Event>,
    view_only: bool,
    controller: Option<[u8; 32]>,
    mode: Mode,
) -> Result<()> {
    if mode == Mode::Wlr && wlr::run(tx, view_only)? {
        return Ok(());
    }
    if tx.send(Event::Waiting).is_err() {
        return Ok(());
    }
    let remember = controller.filter(|_| mode == Mode::Remember);
    glib::MainContext::new().block_on(run(tx, view_only, remember))
}

/// 选中的一块屏幕。门户的 size 是合成器的逻辑尺寸，和视频的像素尺寸可能不同。
pub struct Stream {
    pub node: u32,
    pub serial: Option<u64>,
    mapping_id: Option<String>,
    position: Option<(i32, i32)>,
    logical: Option<(u32, u32)>,
    pixels: Mutex<Option<(u32, u32)>>,
}

impl Stream {
    fn new(node: u32, props: Dict) -> Self {
        let logical = props
            .get("size")
            .and_then(Variant::get::<(i32, i32)>)
            .filter(|&(w, h)| w > 0 && h > 0)
            .map(|(w, h)| (w as u32, h as u32));
        Self {
            node,
            serial: props.get("pipewire-serial").and_then(Variant::get),
            mapping_id: props
                .get("mapping_id")
                .and_then(Variant::str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
            position: props.get("position").and_then(Variant::get),
            logical,
            pixels: Mutex::default(),
        }
    }

    pub fn set_pixels(&self, size: (u32, u32)) {
        if self.logical.is_none() {
            *self.pixels.lock().unwrap() = Some(size);
        }
    }

    pub fn size(&self) -> Option<(u32, u32)> {
        self.logical.or_else(|| *self.pixels.lock().unwrap())
    }
}

pub struct Session {
    /// 采集线程的共享范围：两个会话的第 0 块屏幕可能根本不是同一块
    pub id: u64,
    bus: DBusConnection,
    pub handle: ObjectPath,
    pub streams: Vec<Stream>,
    pub devices: u32,
    pub embedded: bool,
    pub(super) eis: Option<eis::Channel>,
}

impl Session {
    pub fn displays(&self) -> Vec<DisplayInfo> {
        let mut right = 0;
        self.streams
            .iter()
            .enumerate()
            .map(|(i, s)| {
                // size 是可选的，第一帧到来前用占位尺寸，之后由会话的显示器检查更新。
                let (width, height) = s.size().unwrap_or((1, 1));
                let (x, y) = s.position.unwrap_or((right, 0));
                right = x.saturating_add(width as i32);
                DisplayInfo {
                    index: i as u8,
                    name: format!("Wayland {}", i + 1),
                    x,
                    y,
                    width,
                    height,
                    primary: i == 0,
                }
            })
            .collect()
    }

    /// 每次开管线都拿一条新的 PipeWire 连接，不能把同一个套接字交给两个 pw_core。
    pub fn remote(&self) -> Result<OwnedFd> {
        let (reply, fds) = self.bus.call_with_unix_fd_list_sync(
            Some(BUS),
            PATH,
            CAST,
            "OpenPipeWireRemote",
            Some(&(&self.handle, Dict::new()).to_variant()),
            None,
            DBusCallFlags::NONE,
            5000,
            gio::UnixFDList::NONE,
            gio::Cancellable::NONE,
        )?;
        portal_fd(reply, fds).context("invalid PipeWire remote")
    }

    /// ConnectToEIS 只允许调用一次；成功后整个会话（包括键盘）都不能再用 Notify*。
    /// 只在明确不支持时保留旧路径。超时、拒绝、坏 fd 或握手失败都不能重试输入。
    async fn connect_eis(&mut self, version: u32) -> Result<Option<eis::Driver>> {
        if version < 2 || self.devices & POINTER == 0 {
            return Ok(None);
        }
        // 即使只共享一块屏幕，EIS 也可能给出多个区域，且设备可以暂停、替换。
        // 没有可靠映射时在连接前保留按流定位的旧路径，不根据当前设备数猜测。
        let Some(ids) = self
            .streams
            .iter()
            .map(|s| s.mapping_id.clone())
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(None);
        };
        if ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id)) {
            return Ok(None);
        }
        let request =
            gio::DBusMessage::new_method_call(Some(BUS), PATH, Some(DESKTOP), "ConnectToEIS");
        request.set_body(&(&self.handle, Dict::new()).to_variant());
        let reply = self
            .bus
            .send_message_with_reply_future(&request, gio::DBusSendMessageFlags::NONE, 3000)
            .await?;
        if let Some(name) = reply.error_name() {
            match name.as_str() {
                "org.freedesktop.DBus.Error.UnknownMethod"
                | "org.freedesktop.DBus.Error.NotSupported"
                | "org.freedesktop.portal.Error.NotSupported"
                | "org.freedesktop.portal.Error.NotImplemented" => return Ok(None),
                _ => bail!("ConnectToEIS: {name}"),
            }
        }
        let fd = portal_fd(
            reply.body().context("missing EIS reply")?,
            reply.unix_fd_list().context("missing EIS socket")?,
        )?;
        let (input, driver) = eis::Driver::connect(fd, self.devices, ids).await?;
        self.eis = Some(input);
        Ok(Some(driver))
    }

    /// 只在注入线程上等返回，避免长文本向总线无限排队。
    pub fn notify(&self, method: &str, params: Variant) -> Result<()> {
        ensure!(
            self.eis.is_none() && self.devices != 0,
            "Notify* unavailable"
        );
        call(&self.bus, DESKTOP, method, params)?;
        Ok(())
    }
}

fn portal_fd(reply: Variant, fds: gio::UnixFDList) -> Result<OwnedFd> {
    let (Handle(index),) = reply.get().context("invalid portal handle")?;
    ensure!(index >= 0 && index < fds.length(), "missing portal fd");
    // g_unix_fd_list_get 返回独立的副本，调用方拥有。
    Ok(unsafe { OwnedFd::from_raw_fd(fds.get(index)?) })
}

fn call(bus: &DBusConnection, interface: &str, method: &str, params: Variant) -> Result<Variant> {
    bus.call_sync(
        Some(BUS),
        PATH,
        interface,
        method,
        Some(&params),
        None,
        DBusCallFlags::NONE,
        3000,
        gio::Cancellable::NONE,
    )
    .with_context(|| format!("{interface}.{method}"))
}

fn property(bus: &DBusConnection, interface: &str, name: &str) -> Option<u32> {
    let (v,) = call(
        bus,
        "org.freedesktop.DBus.Properties",
        "Get",
        (interface, name).to_variant(),
    )
    .ok()?
    .get::<(Variant,)>()?;
    v.get()
}

/// 门户的方法只返回请求路径，真正的结果是 Response 信号。必须先订阅再调用，否则
/// 不需要用户交互的步骤可能在方法返回前就已经答复。按实际返回的路径匹配。
async fn request(
    bus: &DBusConnection,
    interface: &str,
    method: &str,
    params: Variant,
) -> Result<Option<Dict>> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = bus.signal_subscribe(
        Some(BUS),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        None,
        None,
        DBusSignalFlags::NONE,
        move |_, _, path, _, _, args| {
            let _ = tx.send((path.to_owned(), args.clone()));
        },
    );
    let (handle,) = call(bus, interface, method, params)?
        .get::<(ObjectPath,)>()
        .context("invalid portal request handle")?;
    let timeout = glib::timeout_future(Duration::from_secs(if method == "Start" {
        180
    } else {
        30
    }));
    tokio::pin!(timeout);
    let reply = loop {
        let (path, args) = tokio::select! {
            _ = &mut timeout => bail!("{interface}.{method} timed out"),
            r = rx.recv() => r.context("lost the portal request")?,
        };
        if path == handle.as_str() {
            break args;
        }
    };
    bus.signal_unsubscribe(sub);
    let (status, results) = reply
        .get::<(u32, Dict)>()
        .context("invalid portal response")?;
    match status {
        0 => Ok(Some(results)),
        1 => Ok(None),
        _ => bail!("{interface}.{method} failed (response {status})"),
    }
}

fn token() -> Variant {
    format!("airhand_{:016x}", rand::random::<u64>()).to_variant()
}

async fn run(
    tx: &mpsc::UnboundedSender<Event>,
    view_only: bool,
    remember: Option<[u8; 32]>,
) -> Result<()> {
    gstreamer::init()?;
    ensure!(
        gstreamer::ElementFactory::find("pipewiresrc").is_some(),
        "install gstreamer1.0-pipewire"
    );
    let address =
        gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let bus = DBusConnection::for_address_sync(
        &address,
        DBusConnectionFlags::AUTHENTICATION_CLIENT | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None,
        gio::Cancellable::NONE,
    )?;
    let (closed, mut end) = mpsc::unbounded_channel();
    let lost = closed.clone();
    bus.connect_closed(move |_, _, _| {
        let _ = lost.send(());
    });
    let lost = closed.clone();
    bus.signal_subscribe(
        Some("org.freedesktop.DBus"),
        Some("org.freedesktop.DBus"),
        Some("NameOwnerChanged"),
        Some("/org/freedesktop/DBus"),
        Some(BUS),
        DBusSignalFlags::NONE,
        move |_, _, _, _, _, args| {
            if let Some((_, old, _)) = args.get::<(String, String, String)>()
                && !old.is_empty()
            {
                let _ = lost.send(());
            }
        },
    );
    let result = tokio::select! {
        biased;
        _ = tx.closed() => Ok(()),
        _ = end.recv() => { let _ = tx.send(Event::Closed); Ok(()) },
        r = share(&bus, closed, view_only, remember) => match r {
            Ok(Some(Started { session, grant, eis })) => {
                let handle = session.handle.clone();
                let _ = tx.send(Event::Started(Share::Portal(Arc::new(session))));
                let stopped = tokio::select! {
                    biased;
                    _ = end.recv() => true,
                    _ = tx.closed() => false,
                    result = async {
                        match eis {
                            Some(driver) => driver.run().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        match result {
                            Ok(()) => false,
                            Err(e) => {
                                tracing::warn!("Wayland EIS connection closed: {e:#}");
                                true
                            }
                        }
                    }
                };
                if stopped {
                    let _ = tx.send(Event::Closed);
                    // 本机停止共享、门户或输入连接退出：下一次需要重新批准。
                    if let Some(grant) = grant && grant.replace(None).is_err() {
                        tracing::warn!("can't forget the Wayland grant");
                    }
                } else {
                    let _ = bus.call_sync(Some(BUS), &handle, SESSION, "Close", None, None,
                        DBusCallFlags::NONE, 1000, gio::Cancellable::NONE);
                }
                Ok(())
            }
            Ok(None) => { let _ = tx.send(Event::Closed); Ok(()) }
            Err(e) => Err(e),
        },
    };
    // 私有连接：门户随总线名字的消失回收所有未完成的 Request 和 Session。
    let _ = bus.close_sync(gio::Cancellable::NONE);
    result
}

fn persistence_supported(interface: &str, version: u32) -> bool {
    matches!(interface, CAST if version >= 4) || matches!(interface, DESKTOP if version >= 2)
}

// 合并会话只能在 RemoteDesktop.SelectDevices 里传，不能再给 ScreenCast.SelectSources。
fn persistence_options(
    options: &mut HashMap<&str, Variant>,
    interface: &str,
    step: &str,
    grant: Option<&Grant>,
) {
    if interface == step
        && let Some(grant) = grant
    {
        options.insert("persist_mode", 2u32.to_variant());
        if let Some(token) = &grant.token {
            options.insert("restore_token", token.to_variant());
        }
    }
}

struct Started {
    session: Session,
    grant: Option<Grant>,
    eis: Option<eis::Driver>,
}

async fn share(
    bus: &DBusConnection,
    closed: mpsc::UnboundedSender<()>,
    view_only: bool,
    remember: Option<[u8; 32]>,
) -> Result<Option<Started>> {
    let devices = if view_only {
        0 // 只打开 ScreenCast，不请求键鼠权限。
    } else {
        property(bus, DESKTOP, "AvailableDeviceTypes").unwrap_or(0) & (KEYBOARD | POINTER)
    };
    let interface = if devices == 0 { CAST } else { DESKTOP };
    let embedded = property(bus, CAST, "AvailableCursorModes").unwrap_or(0) & EMBEDDED != 0;
    let create = HashMap::from([("session_handle_token", token()), ("handle_token", token())]);
    let Some(result) = request(bus, interface, "CreateSession", (create,).to_variant()).await?
    else {
        return Ok(None);
    };
    // 规范里 session_handle 是字符串，之后的调用用对象路径（o）。
    let handle = ObjectPath::try_from(
        result
            .get("session_handle")
            .and_then(Variant::str)
            .context("missing portal session handle")?,
    )?;
    bus.signal_subscribe(
        Some(BUS),
        Some(SESSION),
        Some("Closed"),
        Some(&handle),
        None,
        DBusSignalFlags::NONE,
        move |_, _, _, _, _, _| {
            let _ = closed.send(());
        },
    );
    let version = property(bus, interface, "version").unwrap_or(0);
    let grant = if let Some(key) = remember
        && persistence_supported(interface, version)
    {
        Grant::take(&key, view_only, devices != 0).unwrap_or_else(|_| {
            tracing::warn!("can't load the Wayland grant; requesting a fresh one-time share");
            None
        })
    } else {
        None
    };
    if devices != 0 {
        let mut options =
            HashMap::from([("types", devices.to_variant()), ("handle_token", token())]);
        persistence_options(&mut options, interface, DESKTOP, grant.as_ref());
        if request(
            bus,
            DESKTOP,
            "SelectDevices",
            (&handle, options).to_variant(),
        )
        .await?
        .is_none()
        {
            return Ok(None);
        }
    }
    let mut options = HashMap::from([
        ("types", 1u32.to_variant()), // 只选显示器，不要窗口或虚拟屏
        ("multiple", true.to_variant()),
        ("handle_token", token()),
    ]);
    if embedded {
        options.insert("cursor_mode", EMBEDDED.to_variant());
    }
    persistence_options(&mut options, interface, CAST, grant.as_ref());
    if request(bus, CAST, "SelectSources", (&handle, options).to_variant())
        .await?
        .is_none()
    {
        return Ok(None);
    }
    let options = HashMap::from([("handle_token", token())]);
    let Some(result) =
        request(bus, interface, "Start", (&handle, "", options).to_variant()).await?
    else {
        return Ok(None);
    };
    let streams = result
        .get("streams")
        .and_then(Variant::get::<Vec<(u32, Dict)>>)
        .context("missing PipeWire streams")?;
    ensure!(
        !streams.is_empty() && streams.len() <= 256,
        "invalid number of PipeWire streams"
    );
    let mut session = Session {
        id: super::capture::next_source(),
        bus: bus.clone(),
        handle,
        embedded,
        eis: None,
        devices: devices
            & result
                .get("devices")
                .and_then(Variant::get::<u32>)
                .unwrap_or(0),
        streams: streams
            .into_iter()
            .map(|(node, props)| Stream::new(node, props))
            .collect(),
    };
    let eis = match session.connect_eis(version).await {
        Ok(eis) => eis,
        Err(e) => {
            tracing::warn!("Wayland EIS unavailable, sharing screen only: {e:#}");
            session.devices = 0;
            None
        }
    };
    if let Some(grant) = &grant
        && let Some(token) = result.get("restore_token").and_then(Variant::str)
        && grant.replace(Some(token)).is_err()
    {
        tracing::warn!("can't save the new Wayland grant");
    }
    tracing::info!(
        screens = session.streams.len(),
        devices = session.devices,
        eis = eis.is_some(),
        embedded,
        "Wayland desktop shared"
    );
    Ok(Some(Started {
        session,
        grant,
        eis,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_persistence_requires_the_right_interface_version() {
        assert!(!persistence_supported(CAST, 3));
        assert!(persistence_supported(CAST, 4));
        assert!(!persistence_supported(DESKTOP, 1));
        assert!(persistence_supported(DESKTOP, 2));
    }

    #[test]
    fn portal_geometry_is_logical_and_optional() {
        let props = Dict::from([
            ("position".into(), (-1280, 0).to_variant()),
            ("size".into(), (1280, 720).to_variant()),
            ("pipewire-serial".into(), 9001u64.to_variant()),
        ]);
        let stream = Stream::new(47, props);
        stream.set_pixels((2560, 1440));
        assert_eq!(stream.position, Some((-1280, 0)));
        assert_eq!(stream.size(), Some((1280, 720)));
        assert_eq!(stream.serial, Some(9001));
        let other = Stream::new(51, Dict::new());
        assert_eq!(other.size(), None);
        other.set_pixels((1920, 1080));
        assert_eq!(other.size(), Some((1920, 1080)));
    }

    /// 需要支持 ScreenCast 的桌面和本机授权。只读一帧，不操作键鼠。
    #[tokio::test]
    #[ignore]
    async fn wayland_capture() {
        let mut portal = Sharing::new(Vec::new(), false);
        portal.confirmed(false, None);
        assert!(matches!(portal.next().await, Event::Waiting));
        let Event::Started(Share::Portal(session)) = portal.next().await else {
            panic!("no portal session")
        };
        println!(
            "shared: {:?}, devices: {}",
            session.displays(),
            session.devices
        );
        let source = crate::host::capture::Source::Wayland(Share::Portal(session), 0);
        let sub = source.subscribe(30, 0, false);
        let slot = sub.slot();
        slot.wait_change(0, u64::MAX, Duration::from_secs(10), false);
        let (_, frame) = slot
            .try_newer(0, false)
            .unwrap_or_else(|| panic!("no frame: {:?}", slot.error()));
        assert_eq!(
            frame.pixels().unwrap().len(),
            frame.width as usize * frame.height as usize * 4
        );
        println!(
            "{}x{} {:?}",
            frame.width,
            frame.height,
            slot.cursor().visibility
        );
    }
}
