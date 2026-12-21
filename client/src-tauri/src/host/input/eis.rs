//! RemoteDesktop 的 EI 发送端。连接属于获准的门户会话，不属于临时的注入线程：
//! 切换到仅观看时仍要答复 ping、处理设备的暂停/替换，恢复控制时不能再 ConnectToEIS。
//! 由门户线程的 GLib 主循环独占套接字；注入线程只交接一个事件，不另排一条长队。

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use airhand_proto::session::{DisplayInfo, InputEvent};
use anyhow::{Result, bail};
use glib::IOCondition;
use reis::PendingRequestResult;
use reis::ei::{self, button::ButtonState, keyboard::KeyState};
use reis::event::{Device, DeviceCapability as Cap, EiEvent, EiEventConverter, Region};
use reis::handshake::EiHandshaker;
use tokio::sync::{mpsc, oneshot};

use super::{evdev, thread::Inject};
use crate::host::wayland::{KEYBOARD, POINTER};

#[cfg(test)]
pub(in crate::host) mod tests;
mod text;

struct Command {
    generation: u64,
    index: u8,
    event: InputEvent,
    done: oneshot::Sender<()>,
}

pub struct Channel {
    tx: mpsc::Sender<Command>,
    next: AtomicU64,
}

impl Channel {
    /// 在创建线程之前分配代次，不能依赖新旧线程的调度顺序。
    pub(super) fn injector(&self) -> Input {
        Input {
            tx: self.tx.clone(),
            generation: self.next.fetch_add(1, Ordering::Relaxed),
        }
    }
}

pub(super) struct Input {
    tx: mpsc::Sender<Command>,
    generation: u64,
}

impl Input {
    fn send(&self, index: u8, event: InputEvent) {
        let (done, wait) = oneshot::channel();
        let command = Command {
            generation: self.generation,
            index,
            event,
            done,
        };
        if self.tx.blocking_send(command).is_ok() {
            // 保留注入线程原有的背压和取消边界，尤其不能在切到仅观看后继续打字。
            let _ = wait.blocking_recv();
        }
    }
}

impl Inject for Input {
    fn handle(&mut self, events: &[InputEvent], display: &DisplayInfo) {
        for event in events {
            self.send(display.index, event.clone());
        }
    }

    fn release_all(&mut self) {
        self.send(0, InputEvent::ReleaseAll);
    }
}

async fn ready(socket: &impl AsRawFd, condition: IOCondition) {
    let fd = socket.as_raw_fd();
    glib::SourceFuture::new(move |send| {
        let mut send = Some(send);
        glib::unix_fd_source_new(fd, condition, None, glib::Priority::DEFAULT, move |_, _| {
            let _ = send.take().unwrap().send(());
            glib::ControlFlow::Break
        })
    })
    .await
}

async fn flush(socket: &ei::Context) -> Result<()> {
    let mut result = socket.flush();
    if result == Err(rustix::io::Errno::AGAIN) {
        let mut timeout = glib::timeout_future(Duration::from_secs(3));
        while result == Err(rustix::io::Errno::AGAIN) {
            tokio::select! {
                _ = ready(socket, IOCondition::OUT) => result = socket.flush(),
                _ = &mut timeout => bail!("EIS write timed out"),
            }
        }
    }
    Ok(result?)
}

fn decode(event: PendingRequestResult<ei::Event>) -> Result<ei::Event> {
    match event {
        PendingRequestResult::Request(event) => Ok(event),
        PendingRequestResult::InvalidObject(id) => bail!("invalid EIS object {id}"),
        PendingRequestResult::ParseError(e) => bail!("invalid EIS event: {e}"),
    }
}

pub struct Driver {
    socket: ei::Context,
    events: EiEventConverter,
    input: mpsc::Receiver<Command>,
    granted: u32,
    mappings: Vec<String>,
    sequence: u32,
    active: Vec<Device>,
    pointer: Option<Device>,
    keys: HashMap<u32, Device>,
    buttons: HashMap<u32, Device>,
    wheel: [i32; 2],
    keyboard: text::Keyboard,
}

impl Driver {
    pub async fn connect(
        fd: OwnedFd,
        granted: u32,
        mappings: Vec<String>,
    ) -> Result<(Channel, Self)> {
        tokio::select! {
            result = Self::open(fd, granted, mappings) => result,
            _ = glib::timeout_future(Duration::from_secs(3)) => bail!("EIS device setup timed out"),
        }
    }

    async fn open(fd: OwnedFd, granted: u32, mappings: Vec<String>) -> Result<(Channel, Self)> {
        let socket = ei::Context::new(fd.into())?;
        let mut handshake = EiHandshaker::new("Airhand", ei::handshake::ContextType::Sender);
        let response = loop {
            if let Some(event) = socket.pending_event() {
                if let Some(response) = handshake.handle_event(decode(event)?)? {
                    break response;
                }
            } else {
                flush(&socket).await?;
                ready(&socket, IOCondition::IN).await;
                socket.read()?;
            }
        };
        let (tx, input) = mpsc::channel(1);
        let mut driver = Self {
            events: EiEventConverter::new(&socket, response),
            socket,
            input,
            granted,
            mappings,
            sequence: 0,
            active: Vec::new(),
            pointer: None,
            keys: HashMap::new(),
            buttons: HashMap::new(),
            wheel: [0; 2],
            keyboard: text::Keyboard::default(),
        };
        // 握手和 seat 可能在同一个包里。等设备恢复再交给控制端，避免丢掉第一笔输入。
        loop {
            driver.dispatch()?;
            flush(&driver.socket).await?;
            if driver.usable() {
                // 相对模式的第一笔输入也可能是点击或滚轮。
                driver.pointer = driver.region(0).map(|(d, _)| d.clone());
                return Ok((
                    Channel {
                        tx,
                        next: AtomicU64::new(1),
                    },
                    driver,
                ));
            }
            ready(&driver.socket, IOCondition::IN).await;
            driver.socket.read()?;
        }
    }

    fn usable(&self) -> bool {
        (self.granted & KEYBOARD == 0 || self.device(Cap::Keyboard).is_some())
            && (self.granted & POINTER == 0
                || (self.device(Cap::Button).is_some()
                    && (0..self.mappings.len()).all(|i| self.region(i).is_some())))
    }

    pub async fn run(mut self) -> Result<()> {
        let mut generation = 0;
        let socket = self.socket.clone();
        let readable = ready(&socket, IOCondition::IN);
        tokio::pin!(readable);
        loop {
            tokio::select! {
                biased;
                _ = &mut readable => {
                    socket.read()?;
                    self.dispatch()?;
                    flush(&socket).await?;
                    readable.set(ready(&socket, IOCondition::IN));
                }
                msg = self.input.recv() => {
                    let Some(Command { generation: owner, index, event, done }) = msg else { return Ok(()) };
                    // 前一个注入线程退出时的 ReleaseAll 不能松开新线程刚按下的键。
                    if owner < generation {
                        let _ = done.send(());
                        continue;
                    }
                    if owner != generation {
                        self.release_all();
                        generation = owner;
                    }
                    self.apply(index, event).await?;
                    flush(&socket).await?;
                    let _ = done.send(());
                }
            }
        }
    }

    fn dispatch(&mut self) -> Result<()> {
        while let Some(event) = self.socket.pending_event() {
            self.events.handle_event(decode(event)?)?;
            while let Some(event) = self.events.next_event() {
                match event {
                    EiEvent::Disconnected(_) => bail!("EIS disconnected"),
                    EiEvent::SeatAdded(e) => {
                        let mut caps = reis::enumflags2::BitFlags::empty();
                        if self.granted & POINTER != 0 {
                            caps |= Cap::Pointer | Cap::PointerAbsolute | Cap::Button | Cap::Scroll;
                        }
                        if self.granted & KEYBOARD != 0 {
                            caps |= Cap::Keyboard | Cap::Text;
                        }
                        e.seat.bind_capabilities(caps);
                    }
                    EiEvent::DeviceAdded(e) => {
                        if e.device.device().version() >= 3 {
                            e.device.device().ready();
                        }
                    }
                    EiEvent::DeviceResumed(e) => {
                        if !self.active.contains(&e.device) {
                            self.sequence = self.sequence.wrapping_add(1);
                            e.device.device().start_emulating(e.serial, self.sequence);
                            self.active.push(e.device);
                        }
                    }
                    EiEvent::DevicePaused(e) => self.remove(&e.device),
                    EiEvent::DeviceRemoved(e) => self.remove(&e.device),
                    EiEvent::SeatRemoved(e) => {
                        for device in self.active.clone() {
                            if device.seat() == &e.seat {
                                self.remove(&device);
                            }
                        }
                    }
                    EiEvent::KeyboardModifiers(e) => self.keyboard.modifiers(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn remove(&mut self, device: &Device) {
        // paused 已隐含释放全部按键，不能再往旧设备发任何事件。
        self.active.retain(|d| d != device);
        self.keys.retain(|_, d| d != device);
        self.buttons.retain(|_, d| d != device);
        if self.pointer.as_ref() == Some(device) {
            self.pointer = None;
            self.wheel = [0; 2];
        }
        self.keyboard.remove(device);
    }

    fn device(&self, cap: Cap) -> Option<&Device> {
        self.active.iter().find(|d| d.has_capability(cap))
    }

    fn region(&self, index: usize) -> Option<(&Device, &Region)> {
        let id = self.mappings.get(index)?;
        let mut matching = self
            .active
            .iter()
            .filter(|d| d.has_capability(Cap::PointerAbsolute))
            .flat_map(|d| d.regions().iter().map(move |r| (d, r)))
            .filter(|(_, r)| r.mapping_id.as_ref() == Some(id));
        let (device, region) = matching.next()?;
        (matching.next().is_none() && region.width > 0 && region.height > 0)
            .then_some((device, region))
    }

    fn motion(&self, index: usize, x: f32, y: f32) -> Option<Device> {
        let (device, region) = self.region(index)?;
        let (x, y) = position(region, x, y)?;
        device
            .interface::<ei::PointerAbsolute>()?
            .motion_absolute(x, y);
        self.frame(device);
        Some(device.clone())
    }

    fn pointer_device(&self, cap: Cap) -> Option<&Device> {
        let pointer = self.pointer.as_ref()?;
        if pointer.has_capability(cap) {
            Some(pointer)
        } else {
            self.active
                .iter()
                .find(|d| d.seat() == pointer.seat() && d.has_capability(cap))
        }
    }

    async fn apply(&mut self, index: u8, event: InputEvent) -> Result<()> {
        let pointer = self.granted & POINTER != 0;
        let keyboard = self.granted & KEYBOARD != 0;
        match event {
            InputEvent::MouseMove { x, y, .. } if pointer => {
                // 映射丢失时不在旧位置点击；已按下的键仍然交给按下它的设备释放。
                self.pointer = self.motion(index as usize, x, y);
            }
            InputEvent::MouseDelta { dx, dy } if pointer => {
                self.pointer = self.device(Cap::Pointer).and_then(|device| {
                    device
                        .interface::<ei::Pointer>()?
                        .motion_relative(dx as f32, dy as f32);
                    self.frame(device);
                    Some(device.clone())
                });
            }
            InputEvent::MouseButton { button, down } if pointer => {
                if let Some(code) = evdev::button(button) {
                    let target = self.pointer_device(Cap::Button).cloned();
                    if let Some(device) = change(&mut self.buttons, code, down, target)
                        && let Some(button) = device.interface::<ei::Button>()
                    {
                        button.button(
                            code,
                            if down {
                                ButtonState::Press
                            } else {
                                ButtonState::Released
                            },
                        );
                        self.frame(&device);
                    }
                }
            }
            InputEvent::Wheel { dx, dy } if pointer => {
                let Some(device) = self.pointer_device(Cap::Scroll).cloned() else {
                    self.wheel = [0; 2];
                    return Ok(());
                };
                // Mutter 会把不足一格的 scroll_discrete 截掉，仍在这里累计。
                let dx = evdev::scroll(&mut self.wheel[0], i32::from(dx));
                let dy = evdev::scroll(&mut self.wheel[1], -i32::from(dy));
                if (dx != 0 || dy != 0)
                    && let Some(scroll) = device.interface::<ei::Scroll>()
                {
                    scroll.scroll_discrete(dx * evdev::WHEEL_STEP, dy * evdev::WHEEL_STEP);
                    self.frame(&device);
                }
            }
            InputEvent::Key { code, down, .. } if keyboard => {
                if let Some(code) = evdev::lookup(&code).map(u32::from) {
                    let target = self.device(Cap::Keyboard).cloned();
                    if let Some(device) = change(&mut self.keys, code, down, target)
                        && let Some(keyboard) = device.interface::<ei::Keyboard>()
                    {
                        keyboard.key(
                            code,
                            if down {
                                KeyState::Press
                            } else {
                                KeyState::Released
                            },
                        );
                        self.frame(&device);
                    }
                }
            }
            InputEvent::Text { text } if keyboard => self.type_text(&text).await?,
            InputEvent::ReleaseAll => self.release_all(),
            _ => {}
        }
        Ok(())
    }

    async fn type_text(&mut self, text: &str) -> Result<()> {
        let Some(device) = self
            .device(Cap::Text)
            .or_else(|| self.device(Cap::Keyboard))
            .cloned()
        else {
            return Ok(());
        };
        self.release_keys();
        if !device.has_capability(Cap::Text) {
            // 键码和修饰键的反馈是异步的。先等之前的键（包括上面的释放）处理完，
            // 再用当前布局反查。等待过程中仍要处理设备暂停、替换、断开。
            let callback = self.events.connection().connection().sync(1);
            let (done, mut wait) = oneshot::channel();
            self.events.add_callback_handler(callback, move |_| {
                let _ = done.send(());
            });
            let mut timeout = glib::timeout_future(Duration::from_secs(3));
            loop {
                flush(&self.socket).await?;
                tokio::select! {
                    _ = &mut timeout => bail!("EIS keyboard sync timed out"),
                    result = &mut wait => { result?; break; }
                    _ = ready(&self.socket, IOCondition::IN) => {
                        self.socket.read()?;
                        self.dispatch()?;
                    }
                }
            }
        }
        if self.active.contains(&device) {
            self.keyboard
                .type_text(&device, self.events.connection().serial(), text);
        }
        Ok(())
    }

    fn frame(&self, device: &Device) {
        frame(device, self.events.connection().serial());
    }

    fn release_keys(&mut self) {
        let serial = self.events.connection().serial();
        for (code, device) in self.keys.drain() {
            if let Some(keyboard) = device.interface::<ei::Keyboard>() {
                keyboard.key(code, KeyState::Released);
                frame(&device, serial);
            }
        }
    }

    fn release_all(&mut self) {
        self.release_keys();
        let serial = self.events.connection().serial();
        for (code, device) in self.buttons.drain() {
            if let Some(button) = device.interface::<ei::Button>() {
                button.button(code, ButtonState::Released);
                frame(&device, serial);
            }
        }
        self.wheel = [0; 2];
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let connection = self.events.connection().connection();
        if !connection.is_alive() {
            return;
        }
        self.release_all();
        for device in &self.active {
            device
                .device()
                .stop_emulating(self.events.connection().serial());
        }
        self.events.connection().connection().disconnect();
        let _ = self.socket.flush();
    }
}

fn change(
    held: &mut HashMap<u32, Device>,
    code: u32,
    down: bool,
    target: Option<Device>,
) -> Option<Device> {
    if !down {
        return held.remove(&code);
    }
    let Entry::Vacant(entry) = held.entry(code) else {
        return None;
    };
    Some(entry.insert(target?).clone())
}

fn frame(device: &Device, serial: u32) {
    device.device().frame(serial, glib::monotonic_time() as u64);
}

/// EI 绝对坐标在区域的逻辑坐标系内，包含区域偏移。不乘 physical scale，
/// 也不使用门户的布局尺寸、PipeWire 帧尺寸或 XWayland 根窗口尺寸。
fn position(region: &Region, x: f32, y: f32) -> Option<(f32, f32)> {
    let axis = |value: f32, origin: u32, size: u32| {
        if !value.is_finite() || size == 0 {
            return None;
        }
        let point = origin as f32 + value.clamp(0.0, 1.0) * (size - 1) as f32;
        (f64::from(point) >= f64::from(origin)
            && f64::from(point) < f64::from(origin.checked_add(size)?))
        .then_some(point)
    };
    Some((
        axis(x, region.x, region.width)?,
        axis(y, region.y, region.height)?,
    ))
}
