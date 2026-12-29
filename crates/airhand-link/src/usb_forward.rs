//! 桌面版 USB 重定向：用 USB/IP 把一端电脑上的物理 USB 设备接到另一端。
//!
//! * 导出端（本地或远程）：用 usbipd-win 共享设备，并在 127.0.0.1:3240 提供 USB/IP 服务；
//! * 接入端：起一个只监听 127.0.0.1 的临时 TCP 端口，用 usbip-win2 的 `usbip attach -r 127.0.0.1 -t <port>`
//!   把设备挂到系统里，真正的 USB/IP 字节通过 Airhand 会话的大块通道转发。
//!
//! 这样不需要两台电脑在同一个局域网，也不会把 USB/IP 端口暴露到公网。当前实现只支持 Windows 桌面版
//! （Linux/macOS 返回明确的错误说明）。

use std::path::PathBuf;
use std::process::Command as StdCommand;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airhand_proto::handshake::SEAL_OVERHEAD;
use airhand_proto::framing;
use airhand_proto::session::{
    ControllerMsg, HostMsg, UsbDevice, UsbDirection, UsbForwardState,
};
use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::controller::{SessionEvent, SessionUi};
use crate::host::Outbox;

const USBIP_PORT: u16 = 3240;
const CHUNK: usize = 32 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const ATTACH_TIMEOUT: Duration = Duration::from_secs(20);

fn command(program: &std::path::Path) -> StdCommand {
    #[allow(unused_mut)]
    let mut c = StdCommand::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn find_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for d in dirs {
        let p = d.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default()
}

fn program_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(p) = std::env::var_os(key) {
            v.push(PathBuf::from(p));
        }
    }
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        v.push(PathBuf::from(p).join("Programs"));
    }
    v
}

fn find_usbipd() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AIRHAND_USBIPD") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut dirs = path_dirs();
    for base in program_dirs() {
        dirs.push(base.join("usbipd-win"));
        dirs.push(base.clone());
    }
    find_in_dirs(
        if cfg!(windows) { "usbipd.exe" } else { "usbipd" },
        &dirs,
    )
}

fn find_usbip() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AIRHAND_USBIP") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut dirs = path_dirs();
    for base in program_dirs() {
        for sub in ["USBip", "usbip", "usbip-win2", "USBip Win2"] {
            dirs.push(base.join(sub));
        }
    }
    find_in_dirs(
        if cfg!(windows) { "usbip.exe" } else { "usbip" },
        &dirs,
    )
}

fn output_text(r: &std::process::Output) -> String {
    let mut s = String::from_utf8_lossy(&r.stdout).trim().to_string();
    let e = String::from_utf8_lossy(&r.stderr).trim().to_string();
    if !e.is_empty() {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&e);
    }
    s.chars().take(600).collect()
}

fn is_busid(s: &str) -> bool {
    !s.is_empty()
        && s.starts_with(|c: char| c.is_ascii_digit())
        && s.contains('-')
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | ':'))
}

fn parse_vid_pid(s: &str) -> Option<(u16, u16)> {
    let mut it = s.split(':');
    let vid = u16::from_str_radix(it.next()?, 16).ok()?;
    let pid = u16::from_str_radix(it.next()?, 16).ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((vid, pid))
}

/// 解析 `usbipd list` 的表格。表头、Persisted 段、无法识别的行都跳过。
pub fn parse_usbipd_list(text: &str) -> Vec<UsbDevice> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.ends_with(':') || line.to_ascii_uppercase().starts_with("BUSID") {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 3 || !is_busid(tokens[0]) {
            continue;
        }
        let Some((vid, pid)) = parse_vid_pid(tokens[1]) else {
            continue;
        };
        let mut end = tokens.len();
        let mut bound = false;
        let lower_last = tokens[end - 1].to_ascii_lowercase();
        if lower_last == "shared" || lower_last == "attached" || lower_last == "forced" {
            bound = lower_last == "shared" || lower_last == "forced";
            end -= 1;
            if end >= 3 && tokens[end - 1].eq_ignore_ascii_case("not") {
                bound = false;
                end -= 1;
            } else if end >= 3 && tokens[end - 1].eq_ignore_ascii_case("shared") && lower_last == "forced" {
                bound = true;
                end -= 1;
            }
        } else if end >= 4
            && tokens[end - 2].eq_ignore_ascii_case("not")
            && tokens[end - 1].eq_ignore_ascii_case("shared")
        {
            bound = false;
            end -= 2;
        } else if lower_last == "shared," || lower_last == "shared:" {
            bound = true;
            end -= 1;
        }
        let name = if end > 2 {
            tokens[2..end].join(" ")
        } else {
            format!("{:04x}:{:04x}", vid, pid)
        };
        out.push(UsbDevice {
            busid: tokens[0].to_string(),
            name,
            vid,
            pid,
            bound,
        });
    }
    out
}

/// 列出本机物理 USB 设备。第二个返回值是缺少工具/执行失败时的说明。
pub fn list_local() -> (Vec<UsbDevice>, Option<String>) {
    if !cfg!(windows) {
        return (Vec::new(), Some("USB 重定向目前只支持 Windows 桌面版".into()));
    }
    let Some(tool) = find_usbipd() else {
        return (
            Vec::new(),
            Some("未检测到 usbipd-win，请重新运行 Airhand 安装程序安装 USB 重定向组件".into()),
        );
    };
    match command(&tool).arg("list").output() {
        Ok(r) if r.status.success() => {
            let text = String::from_utf8_lossy(&r.stdout).to_string();
            (parse_usbipd_list(&text), None)
        }
        Ok(r) => (Vec::new(), Some(format!("列出 USB 设备失败：{}", output_text(&r)))),
        Err(e) => (Vec::new(), Some(format!("无法运行 usbipd：{e}"))),
    }
}

fn run_bind(busid: &str) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("USB 重定向目前只支持 Windows 桌面版".into());
    }
    let Some(tool) = find_usbipd() else {
        return Err("未检测到 usbipd-win，请重新运行 Airhand 安装程序安装 USB 重定向组件".into());
    };
    // 已经被共享（包括上一次异常退出留下的）就直接用
    let already = command(&tool)
        .arg("list")
        .output()
        .ok()
        .map(|r| String::from_utf8_lossy(&r.stdout).to_string())
        .and_then(|t| {
            parse_usbipd_list(&t)
                .into_iter()
                .find(|d| d.busid == busid)
                .map(|d| d.bound)
        })
        .unwrap_or(false);
    if already {
        return Ok(());
    }
    let r = command(&tool)
        .args(["bind", "--busid", busid])
        .output()
        .map_err(|e| format!("无法运行 usbipd：{e}"))?;
    if r.status.success() {
        return Ok(());
    }
    let text = output_text(&r);
    if text.to_ascii_lowercase().contains("access is denied")
        || text.to_ascii_lowercase().contains("elevation")
        || text.contains("拒绝访问")
    {
        return Err("共享 USB 设备需要管理员权限：请以管理员身份运行 Airhand 后再试".into());
    }
    Err(format!("共享 USB 设备 {busid} 失败：{text}"))
}

fn run_unbind(busid: &str) {
    if !cfg!(windows) {
        return;
    }
    if let Some(tool) = find_usbipd() {
        let _ = command(&tool)
            .args(["unbind", "--busid", busid])
            .output();
    }
}

fn run_attach(port: u16, busid: &str) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("USB 重定向目前只支持 Windows 桌面版".into());
    }
    let Some(tool) = find_usbip() else {
        return Err("未检测到 usbip-win2 客户端，请重新运行 Airhand 安装程序安装虚拟 USB 驱动".into());
    };
    // -t 是 usbip.exe 的顶层选项，要写在子命令前面
    let r = command(&tool)
        .arg("-t")
        .arg(port.to_string())
        .args(["attach", "-r", "127.0.0.1", "-b", busid])
        .output()
        .map_err(|e| format!("无法运行 usbip：{e}"))?;
    if r.status.success() {
        Ok(())
    } else {
        Err(format!("接入 USB 设备 {busid} 失败：{}", output_text(&r)))
    }
}

fn encode_controller_data(generation: u32, data: &[u8]) -> Bytes {
    let msg = ControllerMsg::UsbData {
        generation,
        data: data.to_vec(),
    };
    Bytes::from(framing::encode_with_spare(&msg, SEAL_OVERHEAD))
}

async fn send_host_data(out: &Outbox, generation: u32, data: &[u8]) -> bool {
    let msg = HostMsg::UsbData {
        generation,
        data: data.to_vec(),
    };
    loop {
        match out.send(&msg) {
            Ok(()) => return true,
            Err(crate::host::SendError::Full) => {
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
            Err(crate::host::SendError::TooLarge) => return true,
            Err(crate::host::SendError::Closed) => return false,
        }
    }
}

// ───────────────────────────── 控制端（本地电脑） ─────────────────────────────

struct CtrlInner {
    generation: u32,
    direction: Option<UsbDirection>,
    busid: String,
    tx: Option<mpsc::UnboundedSender<Vec<u8>>>,
    task: Option<AbortHandle>,
    attaching: bool,
    bound_local: bool,
}

/// 控制端（本地电脑）的 USB 重定向：导出本机设备，或把远程设备接到本机。
pub struct ControllerUsb {
    inner: Mutex<CtrlInner>,
    bulk_tx: mpsc::Sender<Bytes>,
    rt: tokio::runtime::Handle,
    ui: Arc<dyn SessionUi>,
}

impl ControllerUsb {
    pub fn new(
        bulk_tx: mpsc::Sender<Bytes>,
        rt: tokio::runtime::Handle,
        ui: Arc<dyn SessionUi>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(CtrlInner {
                generation: 0,
                direction: None,
                busid: String::new(),
                tx: None,
                task: None,
                attaching: false,
                bound_local: false,
            }),
            bulk_tx,
            rt,
            ui,
        })
    }

    fn emit(&self, generation: u32, state: UsbForwardState, detail: Option<String>) {
        let _ = self.ui.event(SessionEvent::UsbState {
            generation,
            state,
            detail,
        });
    }

    pub fn emit_devices(&self, side: &str, devices: Vec<UsbDevice>, detail: Option<String>) {
        let _ = self.ui.event(SessionEvent::UsbDevices {
            side: side.to_string(),
            devices,
            detail,
        });
    }

    /// 开始重定向（generation 由界面每次递增）。会先停掉上一次的隧道。
    pub fn start(self: &Arc<Self>, generation: u32, direction: UsbDirection, busid: String) {
        if generation == 0 {
            self.stop(true);
            return;
        }
        self.stop(false);
        {
            let mut m = self.inner.lock().unwrap();
            m.generation = generation;
            m.direction = Some(direction);
            m.busid = busid.clone();
        }
        self.emit(generation, UsbForwardState::Starting, None);
        match direction {
            UsbDirection::LocalToRemote => {
                let me = self.clone();
                self.rt.spawn(async move {
                    if !cfg!(windows) {
                        me.emit(
                            generation,
                            UsbForwardState::Failed,
                            Some("USB 重定向目前只支持 Windows 桌面版".into()),
                        );
                        return;
                    }
                    let b = busid.clone();
                    let bound = tokio::task::spawn_blocking(move || run_bind(&b)).await;
                    match bound {
                        Ok(Ok(())) => {
                            me.inner.lock().unwrap().bound_local = true;
                        }
                        Ok(Err(e)) => {
                            me.emit(generation, UsbForwardState::Failed, Some(e));
                            return;
                        }
                        Err(e) => {
                            me.emit(generation, UsbForwardState::Failed, Some(e.to_string()));
                            return;
                        }
                    }
                    let stream = match tokio::time::timeout(
                        CONNECT_TIMEOUT,
                        TcpStream::connect(("127.0.0.1", USBIP_PORT)),
                    )
                    .await
                    {
                        Ok(Ok(s)) => s,
                        Ok(Err(e)) => {
                            me.emit(
                                generation,
                                UsbForwardState::Failed,
                                Some(format!("连接本机 USB/IP 服务（127.0.0.1:{USBIP_PORT}）失败：{e}")),
                            );
                            return;
                        }
                        Err(_) => {
                            me.emit(
                                generation,
                                UsbForwardState::Failed,
                                Some(format!("连接本机 USB/IP 服务（127.0.0.1:{USBIP_PORT}）超时")),
                            );
                            return;
                        }
                    };
                    if me.is_current(generation) {
                        me.install_socket(stream, generation);
                    }
                });
            }
            UsbDirection::RemoteToLocal => {
                // 等远程导出端连上它自己的 USB/IP 服务（HostMsg::UsbState ready）后，再在本机 attach
            }
            UsbDirection::Unknown(_) => {
                self.emit(
                    generation,
                    UsbForwardState::Failed,
                    Some("不支持的 USB 重定向方向".into()),
                );
            }
        }
    }

    fn is_current(&self, generation: u32) -> bool {
        let m = self.inner.lock().unwrap();
        m.generation == generation && m.direction.is_some()
    }

    fn install_socket(self: &Arc<Self>, stream: TcpStream, generation: u32) {
        let (mut rd, mut wr) = stream.into_split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let bulk_tx = self.bulk_tx.clone();
        let task = self.rt.spawn(async move {
            let mut buf = vec![0u8; CHUNK];
            loop {
                tokio::select! {
                    r = rd.read(&mut buf) => {
                        match r {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let bytes = encode_controller_data(generation, &buf[..n]);
                                if bulk_tx.send(bytes).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    d = rx.recv() => {
                        match d {
                            Some(d) => {
                                if wr.write_all(&d).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
        });
        let mut m = self.inner.lock().unwrap();
        if m.generation != generation {
            task.abort();
            return;
        }
        if let Some(old) = m.task.replace(task.abort_handle()) {
            old.abort();
        }
        m.tx = Some(tx);
        m.attaching = false;
        drop(m);
        self.emit(generation, UsbForwardState::Ready, None);
    }

    /// 远程端报告的隧道状态（在会话读循环里调用）。
    pub fn on_host_state(
        self: &Arc<Self>,
        generation: u32,
        state: UsbForwardState,
        detail: Option<String>,
    ) {
        let (direction, busid, spawn_attach) = {
            let mut m = self.inner.lock().unwrap();
            if m.generation != generation || m.direction.is_none() {
                return;
            }
            let direction = m.direction;
            let mut spawn_attach = false;
            if state == UsbForwardState::Ready {
                if direction == Some(UsbDirection::RemoteToLocal) && !m.attaching && m.tx.is_none() {
                    m.attaching = true;
                    spawn_attach = true;
                }
                if direction == Some(UsbDirection::LocalToRemote) || m.tx.is_some() {
                    // 本地已经连好，远程也接好了：真正就绪
                }
            } else if state == UsbForwardState::Failed {
                if let Some(t) = m.task.take() {
                    t.abort();
                }
                m.tx = None;
                m.attaching = false;
            }
            (direction, m.busid.clone(), spawn_attach)
        };
        if spawn_attach && direction == Some(UsbDirection::RemoteToLocal) {
            let me = self.clone();
            self.rt.spawn(async move {
                let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
                    Ok(l) => l,
                    Err(e) => {
                        me.emit(
                            generation,
                            UsbForwardState::Failed,
                            Some(format!("本机监听 USB/IP 端口失败：{e}")),
                        );
                        return;
                    }
                };
                let Ok(port) = listener.local_addr().map(|a| a.port()) else {
                    me.emit(generation, UsbForwardState::Failed, Some("取不到本机监听端口".into()));
                    return;
                };
                let (cli_tx, mut cli_rx) = tokio::sync::oneshot::channel();
                let b = busid.clone();
                tokio::task::spawn_blocking(move || {
                    let _ = cli_tx.send(run_attach(port, &b));
                });
                let accept = tokio::time::timeout(ATTACH_TIMEOUT, listener.accept());
                tokio::pin!(accept);
                let mut cli_done = false;
                let stream = loop {
                    tokio::select! {
                        r = &mut accept => {
                            match r {
                                Ok(Ok((s, _))) => break Some(s),
                                Ok(Err(e)) => {
                                    me.emit(generation, UsbForwardState::Failed, Some(format!("接受 USB/IP 连接失败：{e}")));
                                    return;
                                }
                                Err(_) => {
                                    me.emit(generation, UsbForwardState::Failed, Some("等待 USB 设备接入超时".into()));
                                    return;
                                }
                            }
                        }
                        r = &mut cli_rx, if !cli_done => {
                            cli_done = true;
                            match r {
                                Ok(Ok(())) => {}
                                Ok(Err(e)) => {
                                    me.emit(generation, UsbForwardState::Failed, Some(e));
                                    return;
                                }
                                Err(_) => {}
                            }
                        }
                    }
                };
                if let Some(s) = stream {
                    if me.is_current(generation) {
                        me.install_socket(s, generation);
                    } else {
                        drop(s);
                    }
                }
            });
        } else if state == UsbForwardState::Failed
            || state == UsbForwardState::Stopped
            || (state == UsbForwardState::Ready && direction == Some(UsbDirection::LocalToRemote))
        {
            if state != UsbForwardState::Ready || detail.is_some() {
                self.emit(generation, state, detail);
            } else {
                self.emit(generation, state, detail);
            }
        } else {
            self.emit(generation, state, detail);
        }
    }

    /// 会话读循环收到远程隧道数据：交给本机 TCP 写任务（不阻塞读循环）。
    pub fn host_data(&self, generation: u32, data: Vec<u8>) {
        let tx = {
            let m = self.inner.lock().unwrap();
            if m.generation != generation {
                return;
            }
            m.tx.clone()
        };
        if let Some(tx) = tx {
            let _ = tx.send(data);
        }
    }

    /// 停止重定向。`emit` 为真时给界面发 stopped。
    pub fn stop(&self, emit: bool) {
        let (generation, task, bound, busid) = {
            let mut m = self.inner.lock().unwrap();
            let generation = m.generation;
            m.generation = 0;
            m.direction = None;
            m.tx = None;
            m.attaching = false;
            let task = m.task.take();
            let bound = std::mem::replace(&mut m.bound_local, false);
            (generation, task, bound, m.busid.clone())
        };
        if let Some(t) = task {
            t.abort();
        }
        if bound && !busid.is_empty() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let _ = handle.spawn_blocking(move || run_unbind(&busid));
            } else {
                let _ = self.rt.spawn_blocking(move || run_unbind(&busid));
            }
        }
        if emit && generation != 0 {
            self.emit(generation, UsbForwardState::Stopped, None);
        }
    }
}

impl Drop for ControllerUsb {
    fn drop(&mut self) {
        self.stop(false);
    }
}

// ───────────────────────────── 被控端（远程电脑） ─────────────────────────────

struct HostInner {
    generation: u32,
    tx: Option<mpsc::UnboundedSender<Vec<u8>>>,
    task: Option<AbortHandle>,
    bound_busid: Option<String>,
}

/// 被控端（远程电脑）的 USB 重定向：导出远程设备，或把控制端的设备接到远程。
pub struct HostUsb {
    inner: Mutex<HostInner>,
    out: Outbox,
    rt: tokio::runtime::Handle,
}

impl HostUsb {
    pub fn new(out: Outbox, rt: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(HostInner {
                generation: 0,
                tx: None,
                task: None,
                bound_busid: None,
            }),
            out,
            rt,
        })
    }

    fn send(&self, msg: HostMsg) -> bool {
        self.out.send(&msg).is_ok()
    }

    fn emit(&self, generation: u32, state: UsbForwardState, detail: Option<String>) {
        let _ = self.send(HostMsg::UsbState {
            generation,
            state,
            detail,
        });
    }

    /// 列出远程电脑上的 USB 设备并发给控制端。
    pub fn list(self: &Arc<Self>) {
        let me = self.clone();
        let rt = self.rt.clone();
        rt.spawn(async move {
            let (devices, detail) = tokio::task::spawn_blocking(list_local)
                .await
                .unwrap_or_else(|e| (Vec::new(), Some(e.to_string())));
            let _ = me.send(HostMsg::UsbDevices {
                side: "remote".into(),
                devices,
                detail,
            });
        });
    }

    pub fn start(self: &Arc<Self>, generation: u32, direction: UsbDirection, busid: String) {
        if generation == 0 {
            self.stop(true);
            return;
        }
        self.stop(false);
        self.inner.lock().unwrap().generation = generation;
        let me = self.clone();
        self.rt.spawn(async move {
            if !cfg!(windows) {
                me.emit(
                    generation,
                    UsbForwardState::Failed,
                    Some("USB 重定向目前只支持 Windows 桌面版".into()),
                );
                return;
            }
            me.emit(generation, UsbForwardState::Starting, None);
            match direction {
                UsbDirection::LocalToRemote => {
                    // 控制端已经导出本机（控制端）设备；这里只负责在远程把设备 attach 进来
                    let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
                        Ok(l) => l,
                        Err(e) => {
                            me.emit(
                                generation,
                                UsbForwardState::Failed,
                                Some(format!("远程监听 USB/IP 端口失败：{e}")),
                            );
                            return;
                        }
                    };
                    let Ok(port) = listener.local_addr().map(|a| a.port()) else {
                        me.emit(generation, UsbForwardState::Failed, Some("取不到远程监听端口".into()));
                        return;
                    };
                    let (cli_tx, mut cli_rx) = tokio::sync::oneshot::channel();
                    let b = busid.clone();
                    tokio::task::spawn_blocking(move || {
                        let _ = cli_tx.send(run_attach(port, &b));
                    });
                    let accept = tokio::time::timeout(ATTACH_TIMEOUT, listener.accept());
                    tokio::pin!(accept);
                    let mut cli_done = false;
                    let stream = loop {
                        tokio::select! {
                            r = &mut accept => match r {
                                Ok(Ok((s, _))) => break s,
                                Ok(Err(e)) => {
                                    me.emit(generation, UsbForwardState::Failed, Some(format!("接受 USB/IP 连接失败：{e}")));
                                    return;
                                }
                                Err(_) => {
                                    me.emit(generation, UsbForwardState::Failed, Some("等待 USB 设备接入超时".into()));
                                    return;
                                }
                            },
                            r = &mut cli_rx, if !cli_done => {
                                cli_done = true;
                                match r {
                                    Ok(Ok(())) => {}
                                    Ok(Err(e)) => {
                                        me.emit(generation, UsbForwardState::Failed, Some(e));
                                        return;
                                    }
                                    Err(_) => {}
                                }
                            }
                        }
                    };
                    me.install_socket(stream, generation);
                }
                UsbDirection::RemoteToLocal => {
                    // 这里要导出远程电脑上的物理 USB 设备
                    let b = busid.clone();
                    let bound = tokio::task::spawn_blocking(move || run_bind(&b)).await;
                    match bound {
                        Ok(Ok(())) => {
                            me.inner.lock().unwrap().bound_busid = Some(busid.clone());
                        }
                        Ok(Err(e)) => {
                            me.emit(generation, UsbForwardState::Failed, Some(e));
                            return;
                        }
                        Err(e) => {
                            me.emit(generation, UsbForwardState::Failed, Some(e.to_string()));
                            return;
                        }
                    }
                    let stream = match tokio::time::timeout(
                        CONNECT_TIMEOUT,
                        TcpStream::connect(("127.0.0.1", USBIP_PORT)),
                    )
                    .await
                    {
                        Ok(Ok(s)) => s,
                        Ok(Err(e)) => {
                            me.emit(
                                generation,
                                UsbForwardState::Failed,
                                Some(format!("连接远程 USB/IP 服务失败：{e}")),
                            );
                            return;
                        }
                        Err(_) => {
                            me.emit(
                                generation,
                                UsbForwardState::Failed,
                                Some(format!("连接远程 USB/IP 服务（127.0.0.1:{USBIP_PORT}）超时")),
                            );
                            return;
                        }
                    };
                    me.install_socket(stream, generation);
                }
                UsbDirection::Unknown(_) => {
                    me.emit(
                        generation,
                        UsbForwardState::Failed,
                        Some("不支持的 USB 重定向方向".into()),
                    );
                }
            }
        });
    }

    fn install_socket(self: &Arc<Self>, stream: TcpStream, generation: u32) {
        let (mut rd, mut wr) = stream.into_split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let out = self.out.clone();
        let task = self.rt.spawn(async move {
            let mut buf = vec![0u8; CHUNK];
            loop {
                tokio::select! {
                    r = rd.read(&mut buf) => {
                        match r {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if !send_host_data(&out, generation, &buf[..n]).await {
                                    break;
                                }
                            }
                        }
                    }
                    d = rx.recv() => {
                        match d {
                            Some(d) => {
                                if wr.write_all(&d).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
        });
        let mut m = self.inner.lock().unwrap();
        if m.generation != generation {
            task.abort();
            return;
        }
        if let Some(old) = m.task.replace(task.abort_handle()) {
            old.abort();
        }
        m.tx = Some(tx);
        drop(m);
        self.emit(generation, UsbForwardState::Ready, None);
    }

    pub fn data(&self, generation: u32, data: Vec<u8>) {
        let tx = {
            let m = self.inner.lock().unwrap();
            if m.generation != generation {
                return;
            }
            m.tx.clone()
        };
        if let Some(tx) = tx {
            let _ = tx.send(data);
        }
    }

    pub fn stop(&self, emit: bool) {
        let (generation, task, bound) = {
            let mut m = self.inner.lock().unwrap();
            let generation = m.generation;
            m.generation = 0;
            m.tx = None;
            let task = m.task.take();
            let bound = m.bound_busid.take();
            (generation, task, bound)
        };
        if let Some(t) = task {
            t.abort();
        }
        if let Some(busid) = bound {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let _ = handle.spawn_blocking(move || run_unbind(&busid));
            } else {
                let _ = self.rt.spawn_blocking(move || run_unbind(&busid));
            }
        }
        if emit && generation != 0 {
            self.emit(generation, UsbForwardState::Stopped, None);
        }
    }
}

impl Drop for HostUsb {
    fn drop(&mut self) {
        self.stop(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usbipd_win_table() {
        let s = "Connected:\n\
BUSID  VID:PID    DEVICE                                                        STATE\n\
1-1    046d:c52b  Logitech USB Input Device, USB Input Device                  Not shared\n\
1-4    0781:5581  USB Mass Storage Device                                      Shared\n\
2-1    04f3:0c4c  ELAN WBF Fingerprint Sensor                                 Not shared\n\
Persisted:\n";
        let d = parse_usbipd_list(s);
        assert_eq!(d.len(), 3);
        assert_eq!(d[0].busid, "1-1");
        assert_eq!((d[0].vid, d[0].pid), (0x046d, 0xc52b));
        assert!(!d[0].bound);
        assert_eq!(d[1].busid, "1-4");
        assert!(d[1].bound);
        assert_eq!(d[1].name, "USB Mass Storage Device");
        assert_eq!(d[2].busid, "2-1");
    }
}
