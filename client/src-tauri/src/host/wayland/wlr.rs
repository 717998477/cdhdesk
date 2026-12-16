//! 显式选择的原生后端。一条连接只服务一个确认过握手的会话；只有这里读套接字。
//! 采集线程各自发请求，按帧接收事件，不与输入线程或另一块显示器争抢事件队列。

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use airhand_proto::session::DisplayInfo;
use anyhow::{Context, Result, ensure};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tokio::sync::mpsc::UnboundedSender;
use wayland_client::protocol::{
    wl_buffer, wl_callback,
    wl_output::{self, Transform, WlOutput},
    wl_registry,
    wl_seat::WlSeat,
    wl_shm::WlShm,
    wl_shm_pool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use super::{Event, KEYBOARD, POINTER, Share};

#[cfg(test)]
mod tests;

pub struct Desktop {
    pub id: u64,
    pub displays: Vec<DisplayInfo>,
    pub outputs: Vec<(WlOutput, Transform)>,
    pub connection: Connection,
    pub queue: QueueHandle<Registry>,
    pub manager: ZwlrScreencopyManagerV1,
    pub shm: WlShm,
    pub input: Devices,
}

#[derive(Clone, Default)]
pub struct Devices {
    pub pointer: Option<ZwlrVirtualPointerV1>,
    pub keyboard: Option<ZwpVirtualKeyboardV1>,
    /// 热插拔之后注入线程不能再按旧的桌面范围定位。
    pub layout: Arc<Mutex<Vec<DisplayInfo>>>,
}

impl Desktop {
    pub fn devices(&self) -> u32 {
        (u32::from(self.input.keyboard.is_some()) * KEYBOARD)
            | (u32::from(self.input.pointer.is_some()) * POINTER)
    }
}

struct Output {
    global: u32,
    wl: WlOutput,
    xdg: Option<ZxdgOutputV1>,
    name: String,
    transform: Transform,
    position: (i32, i32),
    logical_position: Option<(i32, i32)>,
    logical_size: Option<(u32, u32)>,
    mode: (u32, u32),
    scale: u32,
}

impl Output {
    fn info(&self, index: u8) -> Option<DisplayInfo> {
        let (x, y) = self.logical_position.unwrap_or(self.position);
        let (width, height) = self.logical_size.unwrap_or_else(|| {
            let (w, h) = oriented(self.mode, self.transform);
            (w / self.scale, h / self.scale)
        });
        (width > 0 && height > 0).then(|| DisplayInfo {
            index,
            name: self.name.clone(),
            x,
            y,
            width,
            height,
            primary: index == 0,
        })
    }
}

pub fn oriented((w, h): (u32, u32), transform: Transform) -> (u32, u32) {
    match transform {
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270 => (h, w),
        _ => (w, h),
    }
}

#[derive(Default)]
pub struct Registry {
    synced: bool,
    changed: bool,
    // 会话用到的全局接口被撤销时，不能留下仍能注入的连接。
    globals: Vec<u32>,
    revoked: bool,
    view_only: bool,
    outputs: Vec<Output>,
    xdg: Option<ZxdgOutputManagerV1>,
    manager: Option<ZwlrScreencopyManagerV1>,
    shm: Option<WlShm>,
    seat: Option<WlSeat>,
    pointer: Option<ZwlrVirtualPointerManagerV1>,
    keyboard: Option<ZwpVirtualKeyboardManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Registry {
    fn event(
        s: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                match interface.as_str() {
                    "wl_shm" => s.shm = Some(registry.bind(name, 1, q, ())),
                    "zwlr_screencopy_manager_v1" => {
                        s.manager = Some(registry.bind(name, version.min(3), q, ()))
                    }
                    "zxdg_output_manager_v1" => {
                        s.xdg = Some(registry.bind(name, version.min(3), q, ()));
                        s.changed = true;
                    }
                    "wl_seat" if !s.view_only && s.seat.is_none() => {
                        s.seat = Some(registry.bind(name, 1, q, ()))
                    }
                    "zwlr_virtual_pointer_manager_v1" if !s.view_only => {
                        s.pointer = Some(registry.bind(name, version.min(2), q, ()));
                    }
                    "zwp_virtual_keyboard_manager_v1" if !s.view_only => {
                        s.keyboard = Some(registry.bind(name, 1, q, ()));
                    }
                    "wl_output" => {
                        s.outputs.push(Output {
                            global: name,
                            wl: registry.bind(name, version.min(4), q, name),
                            xdg: None,
                            name: format!("Wayland {name}"),
                            transform: Transform::Normal,
                            position: (0, 0),
                            logical_position: None,
                            logical_size: None,
                            mode: (0, 0),
                            scale: 1,
                        });
                        s.changed = true;
                        return;
                    }
                    _ => return,
                }
                s.globals.push(name);
            }
            wl_registry::Event::GlobalRemove { name } => {
                s.revoked |= s.globals.contains(&name);
                if let Some(i) = s.outputs.iter().position(|o| o.global == name) {
                    let output = s.outputs.remove(i);
                    if let Some(xdg) = output.xdg {
                        xdg.destroy();
                    }
                    if output.wl.version() >= 3 {
                        output.wl.release();
                    }
                    s.changed = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Registry {
    fn event(
        s: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(o) = s.outputs.iter_mut().find(|o| o.global == *name) else {
            return;
        };
        match event {
            // 毫米尺寸对虚拟输出可以未知；不用它计算分辨率或缩放。
            wl_output::Event::Geometry {
                x, y, transform, ..
            } => {
                o.position = (x, y);
                o.transform = transform.into_result().unwrap_or(Transform::Normal);
            }
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) && width > 0 && height > 0 => {
                o.mode = (width as u32, height as u32);
            }
            wl_output::Event::Name { name } => o.name = name,
            wl_output::Event::Scale { factor } => o.scale = factor.max(1) as u32,
            _ => return,
        }
        s.changed = true;
    }
}

impl Dispatch<ZxdgOutputV1, u32> for Registry {
    fn event(
        s: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(o) = s.outputs.iter_mut().find(|o| o.global == *name) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => o.logical_position = Some((x, y)),
            zxdg_output_v1::Event::LogicalSize { width, height } if width > 0 && height > 0 => {
                o.logical_size = Some((width as u32, height as u32));
            }
            zxdg_output_v1::Event::Name { name } => o.name = name,
            _ => return,
        }
        s.changed = true;
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, mpsc::Sender<frame::Event>> for Registry {
    fn event(
        _: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: frame::Event,
        tx: &mpsc::Sender<frame::Event>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let _ = tx.send(event);
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Registry {
    fn event(
        s: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        s.synced = true;
    }
}

delegate_noop!(Registry: ignore WlShm);
delegate_noop!(Registry: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Registry: ignore wl_buffer::WlBuffer);
delegate_noop!(Registry: ignore ZxdgOutputManagerV1);
delegate_noop!(Registry: ignore ZwlrScreencopyManagerV1);
delegate_noop!(Registry: ignore WlSeat);
delegate_noop!(Registry: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Registry: ignore ZwlrVirtualPointerV1);
delegate_noop!(Registry: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Registry: ignore ZwpVirtualKeyboardV1);

impl Registry {
    fn dispatch(&mut self, queue: &mut EventQueue<Self>) -> Result<()> {
        queue.flush()?;
        if let Some(read) = queue.prepare_read() {
            let mut fds = [PollFd::new(queue, PollFlags::IN)];
            let timeout = Timespec {
                tv_sec: 0,
                tv_nsec: 100_000_000,
            };
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => {}
                Ok(_) => {
                    read.read()?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        queue.dispatch_pending(self)?;
        ensure!(!self.revoked, "Wayland interface withdrawn");
        Ok(())
    }

    fn sync(&mut self, conn: &Connection, queue: &mut EventQueue<Self>) -> Result<()> {
        let start = Instant::now();
        self.synced = false;
        conn.display().sync(&queue.handle(), ());
        while !self.synced {
            ensure!(
                start.elapsed() < Duration::from_secs(3),
                "Wayland sync timed out"
            );
            self.dispatch(queue)?;
        }
        Ok(())
    }

    fn snapshot(
        &mut self,
        conn: &Connection,
        queue: &mut EventQueue<Self>,
        input: &Devices,
    ) -> Result<Desktop> {
        let q = queue.handle();
        if let Some(xdg) = &self.xdg {
            for o in &mut self.outputs {
                o.xdg
                    .get_or_insert_with(|| xdg.get_xdg_output(&o.wl, &q, o.global));
            }
        }
        // 等同一批的逻辑布局和像素模式都到齐，不能只用整数 scale 推算分数缩放。
        self.sync(conn, queue)?;
        self.changed = false;
        let mut displays = Vec::new();
        let mut outputs = Vec::new();
        for o in &self.outputs {
            let index = u8::try_from(displays.len()).context("too many Wayland outputs")?;
            if let Some(info) = o.info(index) {
                displays.push(info);
                outputs.push((o.wl.clone(), o.transform));
            }
        }
        ensure!(!outputs.is_empty(), "no active Wayland outputs");
        *input.layout.lock().unwrap() = displays.clone();
        Ok(Desktop {
            id: crate::host::capture::next_source(),
            displays,
            outputs,
            connection: conn.clone(),
            queue: q,
            manager: self.manager.clone().context("missing screencopy manager")?,
            shm: self.shm.clone().context("missing wl_shm")?,
            input: input.clone(),
        })
    }
}

/// 只有探测阶段没有原生采集协议才返回 false，交给普通门户。共享后失去连接必须断开。
pub(super) fn run(tx: &UnboundedSender<Event>, view_only: bool) -> Result<bool> {
    let Ok(conn) = Connection::connect_to_env() else {
        return Ok(false);
    };
    run_on(conn, tx, view_only)
}

fn run_on(conn: Connection, tx: &UnboundedSender<Event>, view_only: bool) -> Result<bool> {
    let mut queue = conn.new_event_queue();
    let q = queue.handle();
    conn.display().get_registry(&q, ());
    let mut state = Registry {
        view_only,
        ..Default::default()
    };
    state.sync(&conn, &mut queue)?;
    if state.manager.is_none() || state.shm.is_none() {
        tracing::info!("no wlr screencopy support, using the desktop portal");
        return Ok(false);
    }
    if tx.is_closed() {
        return Ok(true);
    }
    let input = Devices {
        pointer: state
            .pointer
            .as_ref()
            .map(|m| m.create_virtual_pointer(state.seat.as_ref(), &q, ())),
        keyboard: state
            .keyboard
            .as_ref()
            .zip(state.seat.as_ref())
            .map(|(m, seat)| m.create_virtual_keyboard(seat, &q, ())),
        ..Devices::default()
    };
    let mut desktop = Arc::new(state.snapshot(&conn, &mut queue, &input)?);
    tracing::info!(
        screens = desktop.displays.len(),
        devices = desktop.devices(),
        "wlr desktop shared"
    );
    let _ = tx.send(Event::Started(Share::Wlr(desktop.clone())));
    while !tx.is_closed() {
        state.dispatch(&mut queue)?;
        if state.changed {
            let next = state.snapshot(&conn, &mut queue, &input)?;
            if next.displays != desktop.displays || next.outputs != desktop.outputs {
                desktop = Arc::new(next);
                let _ = tx.send(Event::Layout(desktop.clone()));
            }
        }
    }
    Ok(true)
}
