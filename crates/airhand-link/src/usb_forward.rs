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
use tracing::{info, warn};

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
        // 状态在行尾，可能是 "Not shared"、"Shared"、"Attached" 或
        // "Shared (forced)"（括号和逗号都出现过，不能只比较最后一个词）
        let clean = |t: &str| {
            t.trim_matches(|c: char| c == '(' || c == ')' || c == ',' || c == ':')
                .to_ascii_lowercase()
        };
        let mut state_start = tokens.len();
        while state_start > 2 {
            let w = clean(tokens[state_start - 1]);
            if matches!(w.as_str(), "shared" | "not" | "attached" | "forced") {
                state_start -= 1;
            } else {
                break;
            }
        }
        let state = tokens[state_start..]
            .iter()
            .map(|t| clean(t))
            .collect::<Vec<_>>()
            .join(" ");
        let bound = !state.is_empty()
            && (state.contains("shared") || state == "forced" || state == "shared forced")
            && !state.contains("not shared")
            && !state.contains("attached");
        let end = if state.is_empty() { tokens.len() } else { state_start };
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
    // 已经是 Shared (forced) 就直接复用。不要先 unbind 再重绑：usbipd-win 的 unbind
    // 在 UnforceVBoxDriver 里遇到正在释放/重枚举的设备会抛未处理的
    // ERROR_NO_SUCH_DEVINST 导致 usbipd.exe 崩溃弹窗。
    let already_forced = command(&tool)
        .arg("list")
        .output()
        .ok()
        .map(|r| String::from_utf8_lossy(&r.stdout).to_string())
        .map(|t| {
            t.lines().any(|l| {
                l.split_whitespace().next() == Some(busid) && l.contains("(forced)")
            })
        })
        .unwrap_or(false);
    if already_forced {
        crate::trace::line("usb", format!("bind {busid}: already Shared (forced), reuse"));
        return Ok(());
    }
    crate::trace::line("usb", format!("bind {busid}: running usbipd bind --force"));
    // 必须先带 --force：装了 UsbDk 过滤驱动时，不带 --force 的 bind 虽然返回退出码 0、
    // 列表里也显示 Shared，但实际没有把 VBoxUSB 绑到设备上，随后导入会报
    // "Device in error state."（事件日志里是 VBoxUsb.ClaimDeviceOnce FileNotFound）。
    let mut r = command(&tool)
        .args(["bind", "--force", "--busid", busid])
        .output()
        .map_err(|e| format!("无法运行 usbipd：{e}"))?;
    if !r.status.success() {
        let first = output_text(&r);
        let lower = first.to_ascii_lowercase();
        // 没有 UsbDk 冲突或旧版 usbipd 不认 --force 时退回普通 bind
        if lower.contains("unknown") || lower.contains("unrecognized") || lower.contains("--force") {
            r = command(&tool)
                .args(["bind", "--busid", busid])
                .output()
                .map_err(|e| format!("无法运行 usbipd：{e}"))?;
        }
    }
    if r.status.success() {
        return Ok(());
    }
    let text = output_text(&r);
    let lower = text.to_ascii_lowercase();
    let denied = lower.contains("access is denied")
        || lower.contains("elevation")
        || lower.contains("administrator")
        || text.contains("拒绝访问")
        || text.contains("管理员")
        || text.contains("提升")
        || text.contains("权限");
    if denied {
        // Airhand 界面通常以普通权限运行；弹一次 UAC 用管理员权限执行 bind，成功后重新核对状态
        if let Ok(()) = run_bind_elevated(&tool, busid) {
            let ok = command(&tool)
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
            if ok {
                return Ok(());
            }
        }
        return Err("共享 USB 设备需要管理员权限：请在弹出提示时允许管理员授权，或以管理员身份运行 Airhand 后再试".into());
    }
    Err(format!("共享 USB 设备 {busid} 失败：{text}"))
}

async fn connect_usbipd() -> Result<TcpStream, String> {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    // 移动云电脑/穿云（ZTEUsbIpSvc）等虚拟桌面客户端也会监听 IPv4 的 3240 端口。Windows 上
    // usbipd-win 遇到这种情况只绑在 IPv6 的 [::]:3240，如果还连 127.0.0.1:3240 就会连到别的
    // USB/IP 服务，对方没有我们的设备，远程 attach 永远报 Device not available。所以先试 IPv6
    // 回环 ::1，再退回 IPv4 127.0.0.1（没有冲突或系统禁用 IPv6 时用得上）。
    let candidates = [IpAddr::V6(Ipv6Addr::LOCALHOST), IpAddr::V4(Ipv4Addr::LOCALHOST)];
    let mut errors = Vec::new();
    for ip in candidates {
        let addr = SocketAddr::new(ip, USBIP_PORT);
        match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(addr)).await {
            Ok(Ok(s)) => {
                crate::trace::line("usb", format!("connected to usbipd via {addr}"));
                return Ok(s);
            }
            Ok(Err(e)) => errors.push(format!("{addr} {e}")),
            Err(_) => errors.push(format!("{addr} 超时")),
        }
    }
    Err(format!(
        "连接本机 USB/IP 服务（usbipd-win）失败：{}。如果这台电脑装了移动云电脑/穿云等自带 USB 重定向的软件，它可能占用了 3240 端口；请退出该软件后重试",
        errors.join("；")
    ))
}

fn run_bind_elevated(tool: &std::path::Path, busid: &str) -> Result<(), String> {
    let tool_s = tool.display().to_string().replace('\'', "''");
    let busid_s = busid.replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath '{tool_s}' -ArgumentList @('bind','--force','--busid','{busid_s}') -Verb RunAs -Wait -PassThru -WindowStyle Hidden; exit $p.ExitCode"
    );
    let r = command(std::path::Path::new("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| format!("无法请求管理员权限：{e}"))?;
    if r.status.success() {
        Ok(())
    } else {
        Err(output_text(&r))
    }
}

fn run_unbind(busid: &str) {
    // 停止重定向后不再调用 `usbipd unbind`，让设备保持 Shared (forced) 复用即可。
    // usbipd-win 5.x 在设备刚释放/正在重枚举时执行 unbind，会在
    // UnforceVBoxDriver -> SetNullDriver 抛 ERROR_NO_SUCH_DEVINST 未处理异常，
    // 弹出 "usbipd.exe - 系统错误（基于堆栈的缓冲区溢出）" 窗口。
    crate::trace::line("usb", format!("unbind {busid}: skipped (keep Shared (forced))"));
}

fn run_attach(port: u16, busid: &str) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("USB 重定向目前只支持 Windows 桌面版".into());
    }
    let Some(tool) = find_usbip() else {
        return Err("未检测到 usbip-win2 客户端，请重新运行 Airhand 安装程序安装虚拟 USB 驱动".into());
    };
    // -t 是 usbip.exe 的顶层选项，要写在子命令前面；--once 避免连不上时一直重试
    info!("usb: usbip attach {busid} on local port {port}");
    crate::trace::line(
        "usb",
        format!(
            "usbip attach {busid} on local port {port}: start ({})",
            tool.display()
        ),
    );
    let r = command(&tool)
        .arg("-t")
        .arg(port.to_string())
        .args(["attach", "-r", "127.0.0.1", "-b", busid, "--once"])
        .output()
        .map_err(|e| {
            crate::trace::line("usb", format!("usbip attach {busid}: spawn failed: {e}"));
            format!("无法运行 usbip：{e}")
        })?;
    if r.status.success() {
        crate::trace::line("usb", format!("usbip attach {busid}: ok"));
        info!("usb: usbip attach {busid} ok");
        Ok(())
    } else {
        let msg = output_text(&r);
        crate::trace::line("usb", format!("usbip attach {busid}: failed: {msg}"));
        warn!("usb: usbip attach {busid} failed: {msg}");
        Err(format!("接入 USB 设备 {busid} 失败：{msg}"))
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

const MAX_TUNNELS: usize = 16;

struct CtrlTunnel {
    direction: UsbDirection,
    busid: String,
    tx: Option<mpsc::UnboundedSender<Vec<u8>>>,
    /// 本机 usbipd 还没接好时对方先送到的数据（典型是 usbip 的 40 字节导入请求）：
    /// 不能丢，等隧道接好再补写；否则对方只能等到 20 秒超时。
    pending: Vec<Vec<u8>>,
    task: Option<AbortHandle>,
    start_task: Option<AbortHandle>,
    attaching: bool,
    bound_local: bool,
    local_ready: bool,
    host_ready: bool,
}

/// 控制端（本地电脑）的 USB 重定向：可以同时导出多台本机设备，或把多台远程设备接到本机。
/// 每个 generation 是一条独立隧道，停掉/失败一条不影响其他隧道。
pub struct ControllerUsb {
    inner: Mutex<std::collections::HashMap<u32, CtrlTunnel>>,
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
            inner: Mutex::new(std::collections::HashMap::new()),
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

    fn spawn_unbind(&self, busid: String) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _ = handle.spawn_blocking(move || run_unbind(&busid));
        } else {
            let _ = self.rt.spawn_blocking(move || run_unbind(&busid));
        }
    }

    fn release(&self, task: Option<AbortHandle>, start_task: Option<AbortHandle>, bound: bool, busid: String) {
        if let Some(t) = task {
            t.abort();
        }
        if let Some(t) = start_task {
            t.abort();
        }
        if bound && !busid.is_empty() {
            self.spawn_unbind(busid);
        }
    }

    /// 开始一条新的重定向隧道（generation 由界面每次递增）。不会停止其他设备。
    pub fn start(self: &Arc<Self>, generation: u32, direction: UsbDirection, busid: String) {
        if generation == 0 {
            self.stop(true);
            return;
        }
        {
            let mut m = self.inner.lock().unwrap();
            if m.contains_key(&generation) {
                drop(m);
                self.emit(generation, UsbForwardState::Failed, Some("重复的 USB 重定向编号".into()));
                return;
            }
            if m.values().any(|t| t.direction == direction && t.busid == busid) {
                drop(m);
                self.emit(generation, UsbForwardState::Failed, Some("这个设备已经在重定向中".into()));
                return;
            }
            if m.len() >= MAX_TUNNELS {
                drop(m);
                self.emit(generation, UsbForwardState::Failed, Some("同时重定向的设备太多".into()));
                return;
            }
            m.insert(
                generation,
                CtrlTunnel {
                    direction,
                    busid: busid.clone(),
                    tx: None,
                    pending: Vec::new(),
                    task: None,
                    start_task: None,
                    attaching: false,
                    bound_local: false,
                    local_ready: false,
                    host_ready: false,
                },
            );
        }
        crate::trace::line(
            "usb",
            format!("controller gen {generation} start {direction:?} {busid}"),
        );
        self.emit(generation, UsbForwardState::Starting, None);
        match direction {
            UsbDirection::LocalToRemote => {
                let me = self.clone();
                let b = busid.clone();
                let task = self.rt.spawn(async move {
                    me.start_local_export(generation, b).await;
                });
                let mut m = self.inner.lock().unwrap();
                if let Some(t) = m.get_mut(&generation) {
                    t.start_task = Some(task.abort_handle());
                } else {
                    task.abort();
                }
            }
            UsbDirection::RemoteToLocal => {
                // 等远程导出端连上它自己的 USB/IP 服务（HostMsg::UsbState ready）后，再在本机 attach
            }
            UsbDirection::Unknown(_) => {
                self.fail_now(generation, "不支持的 USB 重定向方向".into());
            }
        }
    }

    /// 本地导出：共享本机 USB 设备，连接本机 usbipd 服务并等远程把设备接进去。
    async fn start_local_export(self: Arc<Self>, generation: u32, busid: String) {
        info!("usb: bind local device {busid}");
        let b = busid.clone();
        let bound = tokio::task::spawn_blocking(move || run_bind(&b)).await;
        match bound {
            Ok(Ok(())) => {
                let still = {
                    let mut m = self.inner.lock().unwrap();
                    if let Some(t) = m.get_mut(&generation) {
                        t.bound_local = true;
                        true
                    } else {
                        false
                    }
                };
                if !still {
                    let _ = tokio::task::spawn_blocking(move || run_unbind(&busid)).await;
                    return;
                }
            }
            Ok(Err(e)) => {
                warn!("usb: bind failed: {e}");
                self.fail_now(generation, e);
                return;
            }
            Err(e) => {
                self.fail_now(generation, e.to_string());
                return;
            }
        }
        let stream = match connect_usbipd().await {
            Ok(s) => s,
            Err(e) => {
                self.fail_now(generation, e);
                return;
            }
        };
        if self.is_current(generation) && self.install_bridge(stream, generation) {
            self.mark_local_ready(generation);
        }
    }

    fn is_current(&self, generation: u32) -> bool {
        self.inner.lock().unwrap().contains_key(&generation)
    }

    /// 本端 TCP socket 已经接好，可以开始转发；返回 false 表示隧道已取消。
    fn install_bridge(self: &Arc<Self>, stream: TcpStream, generation: u32) -> bool {
        let (mut rd, mut wr) = stream.into_split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let bulk_tx = self.bulk_tx.clone();
        let me = self.clone();
        let task = self.rt.spawn(async move {
            let mut buf = vec![0u8; CHUNK];
            loop {
                tokio::select! {
                    r = rd.read(&mut buf) => {
                        match r {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                crate::trace::line(
                                    "usb",
                                    format!("controller gen {generation} usbipd -> host {n}B"),
                                );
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
                                crate::trace::line(
                                    "usb",
                                    format!("controller gen {generation} host -> usbipd {}B", d.len()),
                                );
                                if wr.write_all(&d).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
            me.bridge_closed(generation);
        });
        let mut m = self.inner.lock().unwrap();
        let Some(t) = m.get_mut(&generation) else {
            task.abort();
            return false;
        };
        if let Some(old) = t.task.replace(task.abort_handle()) {
            old.abort();
        }
        let pending = std::mem::take(&mut t.pending);
        if !pending.is_empty() {
            crate::trace::line(
                "usb",
                format!(
                    "controller gen {generation} flush {} early chunk(s), {}B",
                    pending.len(),
                    pending.iter().map(Vec::len).sum::<usize>()
                ),
            );
        }
        for d in &pending {
            let _ = tx.send(d.clone());
        }
        t.tx = Some(tx);
        t.attaching = false;
        true
    }

    fn mark_local_ready(&self, generation: u32) {
        let ready = {
            let mut m = self.inner.lock().unwrap();
            match m.get_mut(&generation) {
                Some(t) => {
                    t.local_ready = true;
                    t.host_ready && t.tx.is_some()
                }
                None => false,
            }
        };
        if ready {
            crate::trace::line("usb", format!("controller gen {generation} ready"));
            self.emit(generation, UsbForwardState::Ready, None);
        }
    }

    fn fail_now(&self, generation: u32, detail: String) {
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(t) = removed else { return };
        let CtrlTunnel { task, start_task, bound_local, busid, .. } = t;
        self.release(task, start_task, bound_local, busid);
        crate::trace::line("usb", format!("controller gen {generation} failed: {detail}"));
        self.emit(generation, UsbForwardState::Failed, Some(detail));
    }

    fn bridge_closed(&self, generation: u32) {
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(mut t) = removed else { return };
        // 当前任务就是桥接任务自身，不要再 abort 自己
        t.task = None;
        let CtrlTunnel { task, start_task, bound_local, busid, .. } = t;
        self.release(task, start_task, bound_local, busid);
        crate::trace::line("usb", format!("controller gen {generation} bridge closed"));
        self.emit(
            generation,
            UsbForwardState::Failed,
            Some("USB 设备连接已断开".into()),
        );
    }

    /// 远程端报告的隧道状态（在会话读循环里调用）。
    pub fn on_host_state(
        self: &Arc<Self>,
        generation: u32,
        state: UsbForwardState,
        detail: Option<String>,
    ) {
        crate::trace::line(
            "usb",
            format!(
                "controller gen {generation} host state {state:?}{}",
                detail.as_ref().map(|d| format!(": {d}")).unwrap_or_default()
            ),
        );
        let mut spawn_attach = false;
        let mut busid = String::new();
        let mut emit: Option<(UsbForwardState, Option<String>)> = None;
        let mut remove = false;
        {
            let mut m = self.inner.lock().unwrap();
            let Some(t) = m.get_mut(&generation) else { return };
            match state {
                UsbForwardState::Starting => {
                    emit = Some((UsbForwardState::Starting, detail));
                }
                UsbForwardState::Ready => {
                    t.host_ready = true;
                    if t.direction == UsbDirection::RemoteToLocal {
                        if !t.attaching && t.tx.is_none() && !t.local_ready {
                            t.attaching = true;
                            spawn_attach = true;
                            busid = t.busid.clone();
                        }
                    } else if t.local_ready && t.tx.is_some() {
                        emit = Some((UsbForwardState::Ready, None));
                    } else {
                        emit = Some((UsbForwardState::Starting, None));
                    }
                }
                UsbForwardState::Failed | UsbForwardState::Stopped => {
                    remove = true;
                    let out_state = if state == UsbForwardState::Stopped {
                        UsbForwardState::Stopped
                    } else {
                        UsbForwardState::Failed
                    };
                    emit = Some((out_state, detail));
                }
                _ => emit = Some((state, detail)),
            }
        }
        if remove {
            let removed = {
                let mut m = self.inner.lock().unwrap();
                m.remove(&generation)
            };
            if let Some(t) = removed {
                let CtrlTunnel { task, start_task, bound_local, busid, .. } = t;
                self.release(task, start_task, bound_local, busid);
            }
        }
        if spawn_attach {
            let me = self.clone();
            let task = self.rt.spawn(async move {
                me.run_local_attach(generation, busid).await;
            });
            let mut m = self.inner.lock().unwrap();
            if let Some(t) = m.get_mut(&generation) {
                t.start_task = Some(task.abort_handle());
            } else {
                task.abort();
            }
        }
        if let Some((state, detail)) = emit {
            if state == UsbForwardState::Failed {
                crate::trace::line(
                    "usb",
                    format!(
                        "controller gen {generation} failed{}",
                        detail.as_ref().map(|d| format!(": {d}")).unwrap_or_default()
                    ),
                );
            }
            self.emit(generation, state, detail);
        }
    }

    /// 远程已经共享它的设备：在本机起临时端口让 usbip.exe attach 进来，并把 TCP 桥接到 Airhand。
    async fn run_local_attach(self: Arc<Self>, generation: u32, busid: String) {
        let result: Result<(), String> = tokio::time::timeout(ATTACH_TIMEOUT, async {
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|e| format!("本机监听 USB/IP 端口失败：{e}"))?;
            let port = listener
                .local_addr()
                .map(|a| a.port())
                .map_err(|_| "取不到本机监听端口".to_string())?;
            let (cli_tx, mut cli_rx) = tokio::sync::oneshot::channel();
            let b = busid.clone();
            tokio::task::spawn_blocking(move || {
                let _ = cli_tx.send(run_attach(port, &b));
            });
            let accept = listener.accept();
            tokio::pin!(accept);
            let mut cli_done = false;
            let mut cli_ok = false;
            let mut bridged = false;
            loop {
                if bridged && cli_ok {
                    return Ok(());
                }
                tokio::select! {
                    r = &mut accept, if !bridged => {
                        match r {
                            Ok((s, _)) => {
                                crate::trace::line(
                                    "usb",
                                    format!("controller gen {generation} local usbip connected to listener"),
                                );
                                if !self.is_current(generation) {
                                    return Err("已取消".into());
                                }
                                if !self.install_bridge(s, generation) {
                                    return Err("已取消".into());
                                }
                                bridged = true;
                                if cli_ok {
                                    return Ok(());
                                }
                            }
                            Err(e) => return Err(format!("接受 USB/IP 连接失败：{e}")),
                        }
                    }
                    r = &mut cli_rx, if !cli_done => {
                        cli_done = true;
                        match r {
                            Ok(Ok(())) => {
                                cli_ok = true;
                                if bridged {
                                    return Ok(());
                                }
                            }
                            Ok(Err(e)) => return Err(e),
                            Err(_) => return Err("usbip attach 意外退出".into()),
                        }
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| Err("等待 USB 设备接入超时".into()));
        match result {
            Ok(()) => {
                info!("usb: local attach ready ({busid})");
                if self.is_current(generation) {
                    self.mark_local_ready(generation);
                }
            }
            Err(e) => {
                if e != "已取消" {
                    warn!("usb: local attach failed: {e}");
                    self.fail_now(generation, e);
                }
            }
        }
    }

    /// 会话读循环收到远程隧道数据：交给本机 TCP 写任务（不阻塞读循环）。
    pub fn host_data(&self, generation: u32, data: Vec<u8>) {
        let (tx, has, full) = {
            let mut m = self.inner.lock().unwrap();
            match m.get_mut(&generation) {
                Some(t) => match &t.tx {
                    Some(tx) => (Some(tx.clone()), true, false),
                    None => {
                        let full = t.pending.len() >= 128;
                        if !full {
                            t.pending.push(data.clone());
                        }
                        (None, true, full)
                    }
                },
                None => (None, false, false),
            }
        };
        crate::trace::line(
            "usb",
            format!(
                "controller gen {generation} rx data {}B tunnel={has} bridge={}{}",
                data.len(),
                tx.is_some(),
                if tx.is_none() && has && !full { " (buffered)" }
                else if full { " (dropped: early buffer full)" }
                else { "" }
            ),
        );
        if let Some(tx) = tx {
            let _ = tx.send(data);
        }
    }

    /// 停止某一条隧道（generation 为 0 时停止全部）。`emit` 为真时给界面发 stopped。
    pub fn stop_generation(&self, generation: u32, emit: bool) {
        if generation == 0 {
            self.stop(emit);
            return;
        }
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(t) = removed else { return };
        let CtrlTunnel { task, start_task, bound_local, busid, .. } = t;
        self.release(task, start_task, bound_local, busid);
        crate::trace::line("usb", format!("controller gen {generation} stopped by user"));
        if emit {
            self.emit(generation, UsbForwardState::Stopped, None);
        }
    }

    /// 停止全部重定向。`emit` 为真时给界面发 stopped。
    pub fn stop(&self, emit: bool) {
        let all = {
            let mut m = self.inner.lock().unwrap();
            std::mem::take(&mut *m)
        };
        for (generation, t) in all {
            let CtrlTunnel { task, start_task, bound_local, busid, .. } = t;
            self.release(task, start_task, bound_local, busid);
            if emit && generation != 0 {
                self.emit(generation, UsbForwardState::Stopped, None);
            }
        }
    }
}

impl Drop for ControllerUsb {
    fn drop(&mut self) {
        self.stop(false);
    }
}

// ───────────────────────────── 被控端（远程电脑） ─────────────────────────────

struct HostTunnel {
    tx: Option<mpsc::UnboundedSender<Vec<u8>>>,
    /// 被控端 usbip 还没连上监听端口时先到的数据：留着，等桥接接好后按顺序写入。
    pending: Vec<Vec<u8>>,
    task: Option<AbortHandle>,
    start_task: Option<AbortHandle>,
    bound_busid: Option<String>,
}

/// 被控端（远程电脑）的 USB 重定向：可以同时导出多台远程设备，或把多台控制端设备接到远程。
pub struct HostUsb {
    inner: Mutex<std::collections::HashMap<u32, HostTunnel>>,
    out: Outbox,
    rt: tokio::runtime::Handle,
}

impl HostUsb {
    pub fn new(out: Outbox, rt: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(std::collections::HashMap::new()),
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

    fn is_current(&self, generation: u32) -> bool {
        self.inner.lock().unwrap().contains_key(&generation)
    }

    fn spawn_unbind(&self, busid: String) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let _ = handle.spawn_blocking(move || run_unbind(&busid));
        } else {
            let _ = self.rt.spawn_blocking(move || run_unbind(&busid));
        }
    }

    fn release(&self, task: Option<AbortHandle>, start_task: Option<AbortHandle>, bound: Option<String>) {
        if let Some(t) = task {
            t.abort();
        }
        if let Some(t) = start_task {
            t.abort();
        }
        if let Some(busid) = bound {
            self.spawn_unbind(busid);
        }
    }

    fn fail_now(&self, generation: u32, detail: String) {
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(t) = removed else { return };
        let HostTunnel { task, start_task, bound_busid, .. } = t;
        self.release(task, start_task, bound_busid);
        crate::trace::line("usb", format!("host gen {generation} failed: {detail}"));
        self.emit(generation, UsbForwardState::Failed, Some(detail));
    }

    pub fn start(self: &Arc<Self>, generation: u32, direction: UsbDirection, busid: String) {
        if generation == 0 {
            self.stop(true);
            return;
        }
        {
            let mut m = self.inner.lock().unwrap();
            if m.contains_key(&generation) {
                drop(m);
                self.emit(generation, UsbForwardState::Failed, Some("重复的 USB 重定向编号".into()));
                return;
            }
            if m.len() >= MAX_TUNNELS {
                drop(m);
                self.emit(generation, UsbForwardState::Failed, Some("同时重定向的设备太多".into()));
                return;
            }
            m.insert(
                generation,
                HostTunnel {
                    tx: None,
                    pending: Vec::new(),
                    task: None,
                    start_task: None,
                    bound_busid: None,
                },
            );
        }
        crate::trace::line(
            "usb",
            format!("host gen {generation} start {direction:?} {busid}"),
        );
        self.emit(generation, UsbForwardState::Starting, None);
        if !cfg!(windows) {
            self.fail_now(
                generation,
                "USB 重定向目前只支持 Windows 桌面版".into(),
            );
            return;
        }
        let me = self.clone();
        let task = match direction {
            UsbDirection::LocalToRemote => {
                let b = busid.clone();
                self.rt.spawn(async move {
                    me.accept_attach(generation, b).await;
                })
            }
            UsbDirection::RemoteToLocal => {
                let b = busid.clone();
                self.rt.spawn(async move {
                    me.export_local(generation, b).await;
                })
            }
            UsbDirection::Unknown(_) => {
                self.fail_now(generation, "不支持的 USB 重定向方向".into());
                return;
            }
        };
        let mut m = self.inner.lock().unwrap();
        if let Some(t) = m.get_mut(&generation) {
            t.start_task = Some(task.abort_handle());
        } else {
            task.abort();
        }
    }

    /// 控制端导出它的设备：远程起临时端口让 usbip.exe attach，把设备的 USB 流量接过 Airhand 隧道。
    async fn accept_attach(self: Arc<Self>, generation: u32, busid: String) {
        let result: Result<(), String> = tokio::time::timeout(ATTACH_TIMEOUT, async {
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|e| format!("远程监听 USB/IP 端口失败：{e}"))?;
            let port = listener
                .local_addr()
                .map(|a| a.port())
                .map_err(|_| "取不到远程监听端口".to_string())?;
            crate::trace::line(
                "usb",
                format!("host gen {generation} listening 127.0.0.1:{port}, attaching {busid}"),
            );
            let (cli_tx, mut cli_rx) = tokio::sync::oneshot::channel();
            let b = busid.clone();
            tokio::task::spawn_blocking(move || {
                let _ = cli_tx.send(run_attach(port, &b));
            });
            let accept = listener.accept();
            tokio::pin!(accept);
            let mut cli_done = false;
            let mut cli_ok = false;
            let mut bridged = false;
            loop {
                if bridged && cli_ok {
                    return Ok(());
                }
                tokio::select! {
                    r = &mut accept, if !bridged => {
                        match r {
                            Ok((s, _)) => {
                                crate::trace::line(
                                    "usb",
                                    format!("host gen {generation} usbip connected to listener"),
                                );
                                if !self.is_current(generation) {
                                    return Err("已取消".into());
                                }
                                if !self.install_bridge(s, generation) {
                                    return Err("已取消".into());
                                }
                                bridged = true;
                                if cli_ok {
                                    return Ok(());
                                }
                            }
                            Err(e) => return Err(format!("接受 USB/IP 连接失败：{e}")),
                        }
                    }
                    r = &mut cli_rx, if !cli_done => {
                        cli_done = true;
                        match r {
                            Ok(Ok(())) => {
                                cli_ok = true;
                                if bridged {
                                    return Ok(());
                                }
                            }
                            Ok(Err(e)) => return Err(e),
                            Err(_) => return Err("usbip attach 意外退出".into()),
                        }
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| Err("等待 USB 设备接入超时".into()));
        match result {
            Ok(()) => {
                info!("usb: remote attach ready ({busid})");
                if self.is_current(generation) {
                    crate::trace::line("usb", format!("host gen {generation} ready"));
                    self.emit(generation, UsbForwardState::Ready, None);
                }
            }
            Err(e) => {
                if e != "已取消" {
                    warn!("usb: remote attach failed: {e}");
                    self.fail_now(generation, e);
                }
            }
        }
    }

    /// 远程导出本机 USB 设备：共享并连接本机 usbipd，等控制端来 attach。
    async fn export_local(self: Arc<Self>, generation: u32, busid: String) {
        info!("usb: bind remote device {busid}");
        let b = busid.clone();
        let bound = tokio::task::spawn_blocking(move || run_bind(&b)).await;
        match bound {
            Ok(Ok(())) => {
                let still = {
                    let mut m = self.inner.lock().unwrap();
                    if let Some(t) = m.get_mut(&generation) {
                        t.bound_busid = Some(busid.clone());
                        true
                    } else {
                        false
                    }
                };
                if !still {
                    let _ = tokio::task::spawn_blocking(move || run_unbind(&busid)).await;
                    return;
                }
            }
            Ok(Err(e)) => {
                warn!("usb: remote bind failed: {e}");
                self.fail_now(generation, e);
                return;
            }
            Err(e) => {
                self.fail_now(generation, e.to_string());
                return;
            }
        }
        let stream = match connect_usbipd().await {
            Ok(s) => s,
            Err(e) => {
                self.fail_now(generation, e);
                return;
            }
        };
        if self.is_current(generation) && self.install_bridge(stream, generation) {
            crate::trace::line("usb", format!("host gen {generation} ready"));
            self.emit(generation, UsbForwardState::Ready, None);
        }
    }

    fn install_bridge(self: &Arc<Self>, stream: TcpStream, generation: u32) -> bool {
        let (mut rd, mut wr) = stream.into_split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let out = self.out.clone();
        let me = self.clone();
        let task = self.rt.spawn(async move {
            let mut buf = vec![0u8; CHUNK];
            loop {
                tokio::select! {
                    r = rd.read(&mut buf) => {
                        match r {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                crate::trace::line(
                                    "usb",
                                    format!("host gen {generation} usbip -> controller {n}B"),
                                );
                                if !send_host_data(&out, generation, &buf[..n]).await {
                                    break;
                                }
                            }
                        }
                    }
                    d = rx.recv() => {
                        match d {
                            Some(d) => {
                                crate::trace::line(
                                    "usb",
                                    format!("host gen {generation} controller -> usbip {}B", d.len()),
                                );
                                if wr.write_all(&d).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
            me.bridge_closed(generation);
        });
        let mut m = self.inner.lock().unwrap();
        let Some(t) = m.get_mut(&generation) else {
            task.abort();
            return false;
        };
        if let Some(old) = t.task.replace(task.abort_handle()) {
            old.abort();
        }
        let pending = std::mem::take(&mut t.pending);
        if !pending.is_empty() {
            crate::trace::line(
                "usb",
                format!(
                    "host gen {generation} flush {} early chunk(s), {}B",
                    pending.len(),
                    pending.iter().map(Vec::len).sum::<usize>()
                ),
            );
        }
        for d in &pending {
            let _ = tx.send(d.clone());
        }
        t.tx = Some(tx);
        true
    }

    fn bridge_closed(&self, generation: u32) {
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(mut t) = removed else { return };
        t.task = None;
        let HostTunnel { task, start_task, bound_busid, .. } = t;
        self.release(task, start_task, bound_busid);
        crate::trace::line("usb", format!("host gen {generation} bridge closed"));
        self.emit(
            generation,
            UsbForwardState::Failed,
            Some("USB 设备连接已断开".into()),
        );
    }

    pub fn data(&self, generation: u32, data: Vec<u8>) {
        let (tx, has, full) = {
            let mut m = self.inner.lock().unwrap();
            match m.get_mut(&generation) {
                Some(t) => match &t.tx {
                    Some(tx) => (Some(tx.clone()), true, false),
                    None => {
                        let full = t.pending.len() >= 128;
                        if !full {
                            t.pending.push(data.clone());
                        }
                        (None, true, full)
                    }
                },
                None => (None, false, false),
            }
        };
        crate::trace::line(
            "usb",
            format!(
                "host gen {generation} rx data {}B tunnel={has} bridge={}{}",
                data.len(),
                tx.is_some(),
                if tx.is_none() && has && !full { " (buffered)" }
                else if full { " (dropped: early buffer full)" }
                else { "" }
            ),
        );
        if let Some(tx) = tx {
            let _ = tx.send(data);
        }
    }

    /// 停止某一条隧道（generation 为 0 时停止全部）。
    pub fn stop_generation(&self, generation: u32, emit: bool) {
        if generation == 0 {
            self.stop(emit);
            return;
        }
        let removed = {
            let mut m = self.inner.lock().unwrap();
            m.remove(&generation)
        };
        let Some(t) = removed else { return };
        let HostTunnel { task, start_task, bound_busid, .. } = t;
        self.release(task, start_task, bound_busid);
        crate::trace::line("usb", format!("host gen {generation} stopped"));
        if emit {
            self.emit(generation, UsbForwardState::Stopped, None);
        }
    }

    /// 停止全部重定向。
    pub fn stop(&self, emit: bool) {
        let all = {
            let mut m = self.inner.lock().unwrap();
            std::mem::take(&mut *m)
        };
        for (generation, t) in all {
            let HostTunnel { task, start_task, bound_busid, .. } = t;
            self.release(task, start_task, bound_busid);
            if emit && generation != 0 {
                self.emit(generation, UsbForwardState::Stopped, None);
            }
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
