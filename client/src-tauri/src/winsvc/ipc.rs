//! 托盘 ⇄ 系统服务里的被控端：命名管道，每行一条 JSON 消息。
//!
//! * 管道名带会话编号（`\\.\pipe\airhand-host-<会话>`），每个会话的托盘只连自己会话里的被控端；
//!   被控端还会核对连上来的进程是不是同一会话里的这份 Airhand；
//! * 关掉开机自动启动时，托盘的这条连接也是运行被控端的条件（见 [`Listener`]）；
//! * 只有交互登录的用户（和 SYSTEM、管理员）能连接，而且不能另开同名管道冒充被控端（见 [`PIPE_SDDL`]）；
//!   托盘还会核对管道的所有者是 SYSTEM（或管理员），普通用户的程序抢先开了同名管道也骗不了托盘；
//! * 被控端 → 托盘：[`AgentStatus`]，连上时发一次，之后有变化就发；终端输出只回答请求它的托盘；
//! * 托盘 → 被控端：[`ToAgent`]。

use std::os::windows::io::AsRawHandle;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tracing::{debug, info, warn};
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_SHARE_NONE, FILE_WRITE_DATA,
    OPEN_EXISTING,
};
use windows::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeClientSessionId};
use windows::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::core::HSTRING;

use crate::host::gate::DesktopGate;
use crate::host::terminal::{self, TerminalChunk};
use crate::host::{HostCmd, WantCode};
use crate::status::{HostStatus, ServiceStatus, StatusHub};

/// 管道的访问权限：SYSTEM、管理员和创建者（OW，所有者）完全控制；交互登录的用户（IU）可以读写，
/// 但没有 `FILE_CREATE_PIPE_INSTANCE`（0x12019b = 读 + 写数据，不含 FILE_APPEND_DATA），不能再开一个同名的
/// 管道实例冒充被控端
const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12019b;;;IU)";

/// 本进程所在的会话
pub(super) fn my_session() -> u32 {
    let mut s = 0;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
    }
    s
}

fn pipe_name(session: u32) -> String {
    format!(r"\\.\pipe\airhand-host-{session}")
}

/// 被控端 → 托盘
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub host: HostStatus,
    pub autostart: bool,
    /// 被控端现在用的中转服务器设置。托盘的控制台跟着它：控制台里改了服务器设置，被控端写进配置文件、换好了，
    /// 托盘这边再换（见 [`ToAgent::SetServer`]）
    #[serde(default)]
    pub server: Option<crate::config::ServerChoice>,
    #[serde(default)]
    pub relays: Vec<crate::config::relays::Relay>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum FromAgent {
    Status(Box<AgentStatus>),
    Terminal { output: Option<TerminalChunk> },
}

/// 托盘 → 被控端
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToAgent {
    KickAll,
    NewCode,
    SetAutostart {
        on: bool,
    },
    /// 控制台的"我的设备"：整个列表写进 config.toml（托盘没有写安装目录的权限）。
    /// 已经由托盘整理好、`code` 用那个用户的 DPAPI 加密过（见 [`crate::devices::for_file`]）
    SaveDevices {
        devices: Vec<crate::devices::Device>,
    },
    /// 换一个配对码（暂停了的配对随之恢复）
    NewPairingCode,
    /// 控制台里指定的配对码（6 位数字，暂停了的配对随之恢复）
    SetPairingCode {
        code: String,
    },
    /// 控制台里指定的自定义控制码（`null`：让服务器随机分配）
    SetCustomCode {
        code: Option<u32>,
    },
    /// 忘掉所有配对过的控制端
    ForgetPaired,
    /// 控制台的身份（那个用户的 DPAPI 加密过，见 [`crate::config::controller_identity`]）写进 config.toml
    SaveControllerKey {
        key: String,
    },
    /// 托盘菜单、控制台里选的界面语言：写进 config.toml，被控端自己也换成它（它写进配置文件的说明按这个语言写）
    SetLanguage {
        lang: crate::i18n::Lang,
    },
    /// 主窗口的设置里选的外观（见 `crate::theme`）：写进 config.toml，窗口由托盘自己换
    SetTheme {
        theme: crate::theme::Theme,
    },
    /// 控制端的软件光标偏好，只写进 config.toml，不改变被控端的光标采集。
    SetSoftwareCursor {
        on: bool,
    },
    /// 仅控制本机作为控制端时的默认播放行为。
    SetPlayRemoteSound {
        on: bool,
    },
    /// 主窗口的设置里的"结束远程后锁屏"（见 `crate::host::ending`）：写进 config.toml，马上生效
    SetLockOnEnd {
        on: bool,
    },
    /// 托盘菜单里的"允许远程终端"（见 `crate::host::terminal`）：写进 config.toml，马上生效
    SetRemoteTerminal {
        on: bool,
    },
    /// 设置里的"软件编码线程数"：托盘的安装目录没有写权限，由服务里的被控端写进 config.toml
    SetSoftwareThreads {
        threads: u16,
    },
    /// 设置里的"总是使用 Airhand 的虚拟显示器"（见 `crate::host::virtual_display`）：写进 config.toml，马上生效
    SetAlwaysVirtual {
        on: bool,
    },
    /// 设置里的"使用虚拟声卡"（见 `crate::host::audio::virtual_sound`）：写进 config.toml，
    /// 开着时装上、关掉时删掉
    SetVirtualSound {
        on: bool,
    },
    SetViewOnly {
        on: bool,
    },
    ReadTerminal {
        number: u32,
        offset: u64,
    },
    EndTerminal {
        number: u32,
    },
    SetUsbKeyboardMouse {
        on: bool,
    },
    /// 虚拟显示器渲染显卡。被控端核对名称并保存后，通过 HostStatus 通知托盘。
    SetVirtualDisplayGpu {
        gpu: String,
    },
    SetPrivacySettings {
        change: crate::host::virtual_display::settings::Change,
    },
    /// 控制台里的更新通道、加速源和自动检查（见 `crate::update`）：写进 config.toml。
    /// 检查和安装由托盘做，服务里的被控端只管记下来
    SetUpdate {
        channel: crate::update::Channel,
        check: bool,
        #[serde(default)]
        proxy: Option<String>,
    },
    /// 控制台里改的中转服务器设置：写进 config.toml，被控端马上用新的设置重新连接，
    /// 然后在 [`AgentStatus::server`] 里告诉托盘（托盘的控制台随之换过去）。被控端自己再检查一遍
    SetServer {
        server: String,
        fingerprint: String,
        #[serde(default)]
        token: String,
    },
    SaveRelays {
        relays: Vec<crate::config::relays::Relay>,
    },
    RememberRelay {
        server: String,
        fingerprint: [u8; 32],
    },
}

async fn send_line<W: AsyncWrite + Unpin>(w: &mut W, msg: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(msg)?;
    line.push(b'\n');
    w.write_all(&line).await?;
    Ok(())
}

// ───────────────────────────── 被控端一侧 ─────────────────────────────

/// 管道的安全属性（整个进程期间都要用，不释放）
struct Attrs(SECURITY_ATTRIBUTES);
unsafe impl Send for Attrs {}
unsafe impl Sync for Attrs {}

fn attrs() -> Result<&'static Attrs> {
    static ATTRS: std::sync::OnceLock<Attrs> = std::sync::OnceLock::new();
    if let Some(a) = ATTRS.get() {
        return Ok(a);
    }
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(PIPE_SDDL),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .context("ConvertStringSecurityDescriptorToSecurityDescriptor")?;
    Ok(ATTRS.get_or_init(|| {
        Attrs(SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        })
    }))
}

pub(super) fn create(name: &str, first: bool) -> Result<NamedPipeServer> {
    let attrs = attrs()?;
    let server = unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, &attrs.0 as *const _ as *mut _)
    }
    .with_context(|| format!("can't create {name}"))?;
    Ok(server)
}

/// 被控端那一侧：发给被控端的命令、开机自动启动的设置、配对
#[derive(Clone)]
pub struct Agent {
    pub cmds: mpsc::UnboundedSender<HostCmd>,
    pub autostart: Arc<watch::Sender<bool>>,
    pub gate: Arc<DesktopGate>,
    /// 本机用户自定义的控制码（控制台里改，写进 config.toml 之后让被控端重新注册）
    pub want: WantCode,
}

/// Windows 快速启动会注销用户，但可能保留系统服务。不开机自动启动时必须先等到本会话的
/// 托盘，才能启动 HostService；不能先上线再等托盘，否则在登录界面也有一段时间能连上。
pub(super) struct Listener {
    name: String,
    server: NamedPipeServer,
    first: Option<NamedPipeServer>,
}

impl Listener {
    pub(super) async fn listen(autostart: bool) -> Result<Self> {
        Self::listen_on(pipe_name(my_session()), autostart).await
    }

    async fn listen_on(name: String, autostart: bool) -> Result<Self> {
        let server = create(&name, true)?;
        info!("listening on {name}");
        let mut listener = Self {
            name,
            server,
            first: None,
        };
        if !autostart {
            // 托盘每 500 ms 重试一次。服务被单独启动、或者注销时被控端被系统结束又被服务拉起，
            // 都不能无限等下去。等待期间只监听本地管道。
            listener.first = Some(
                tokio::time::timeout(Duration::from_secs(5), listener.accept())
                    .await
                    .context("no Airhand tray in this session")?,
            );
        }
        Ok(listener)
    }

    async fn accept(&mut self) -> NamedPipeServer {
        loop {
            if let Err(e) = self.server.connect().await {
                warn!("pipe connect failed: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            // 先开好下一个实例给后面的托盘，再处理这一个
            let next = loop {
                match create(&self.name, false) {
                    Ok(s) => break s,
                    Err(e) => {
                        warn!("{e:#}");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            };
            let client = std::mem::replace(&mut self.server, next);
            if is_tray(&client) {
                return client;
            }
            warn!("rejected a pipe client that isn't this session's Airhand tray");
        }
    }

    /// 最后一个托盘断开时看最新的开关，而不是进程启动时的 config::settings()。
    /// 锁屏、睡眠和关掉主窗口不会断开管道；注销、快速关机和托盘进程崩溃会。
    pub(super) async fn serve(mut self, hub: StatusHub, agent: Agent) {
        let mut trays = JoinSet::new();
        let mut next = self.first.take();
        loop {
            if let Some(client) = next.take() {
                trays.spawn(serve_tray(client, hub.clone(), agent.clone()));
            }
            if trays.is_empty() && !*agent.autostart.borrow() {
                return;
            }
            tokio::select! {
                result = trays.join_next(), if !trays.is_empty() => {
                    if let Some(Ok(Err(e))) = result {
                        debug!("tray disconnected: {e:#}");
                    }
                }
                client = self.accept() => next = Some(client),
            }
        }
    }
}

/// 不能让任意打开管道的本地程序代替托盘维持远程访问。会话和进程号都向系统查询。
fn is_tray(client: &NamedPipeServer) -> bool {
    let pipe = HANDLE(client.as_raw_handle());
    let mut session = u32::MAX;
    let mut pid = 0;
    if unsafe { GetNamedPipeClientSessionId(pipe, &mut session) }.is_err()
        || session != my_session()
        || unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.is_err()
    {
        return false;
    }
    // 两边都用系统报告的进程映像路径，不以 SYSTEM 身份打开客户端路径指向的文件。
    match (
        super::process_path(pid),
        super::process_path(std::process::id()),
    ) {
        (Some(client), Some(me)) => client.as_os_str().eq_ignore_ascii_case(me.as_os_str()),
        _ => false,
    }
}

async fn serve_tray(pipe: NamedPipeServer, hub: StatusHub, agent: Agent) -> Result<()> {
    let (r, mut w) = tokio::io::split(pipe);
    let mut lines = BufReader::new(r).lines();
    let mut hub_rx = hub.subscribe();
    let mut auto_rx = agent.autostart.subscribe();
    let mut link_rx = crate::config::watch_link();
    let mut relay_rx = crate::config::relays::watch();
    let mut last: Option<AgentStatus> = None;
    loop {
        let status = AgentStatus {
            host: hub_rx.borrow_and_update().host.clone(),
            autostart: *auto_rx.borrow_and_update(),
            server: Some(crate::config::ServerChoice::of(
                &link_rx.borrow_and_update(),
            )),
            relays: relay_rx.borrow_and_update().clone(),
        };
        if last.as_ref() != Some(&status) {
            send_line(&mut w, &status).await?;
            last = Some(status);
        }
        tokio::select! {
            r = hub_rx.changed() => r?,
            r = auto_rx.changed() => r?,
            r = link_rx.changed() => r?,
            r = relay_rx.changed() => r?,
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) };
                match serde_json::from_str::<ToAgent>(&line) {
                    Ok(msg) => {
                        if let Some(reply) = handle(msg, &agent, &hub).await {
                            send_line(&mut w, &reply).await?;
                        }
                    }
                    Err(e) => warn!("invalid message from the tray: {e}"),
                }
            }
        }
    }
}

async fn handle(msg: ToAgent, agent: &Agent, hub: &StatusHub) -> Option<FromAgent> {
    let (cmds, autostart) = (&agent.cmds, &agent.autostart);
    match msg {
        ToAgent::KickAll => {
            let _ = cmds.send(HostCmd::KickAll);
        }
        ToAgent::NewCode => {
            let _ = cmds.send(HostCmd::NewCode);
        }
        ToAgent::NewPairingCode => {
            let gate = agent.gate.clone();
            let _ = tokio::task::spawn_blocking(move || gate.new_pairing_code()).await;
        }
        ToAgent::SetPairingCode { code } => {
            let gate = agent.gate.clone();
            let _ = tokio::task::spawn_blocking(move || {
                gate.set_pairing_code(&code);
            })
            .await;
        }
        ToAgent::SetCustomCode { code } => {
            match tokio::task::spawn_blocking(move || crate::config::save_custom_code(code)).await {
                Ok(Ok(())) => info!(?code, "custom control code saved"),
                Ok(Err(e)) => warn!("can't save the custom control code: {e:#}"),
                Err(e) => warn!("can't save the custom control code: {e}"),
            }
            *agent.want.lock().unwrap_or_else(|e| e.into_inner()) = code;
            // 已经是当前码：只保存，不能让服务器先 Release 再重新申请（刚作废的码 7 天内会被拒绝）
            let current = hub.borrow().host.code;
            if code.is_some() && code == current {
                info!(?code, "custom control code is already in use; keeping it");
                return None;
            }
            let _ = cmds.send(HostCmd::NewCode);
        }
        ToAgent::ForgetPaired => {
            let gate = agent.gate.clone();
            let _ = tokio::task::spawn_blocking(move || gate.forget_paired()).await;
        }
        ToAgent::SaveControllerKey { key } => {
            let r =
                tokio::task::spawn_blocking(move || crate::config::save_controller_key(&key)).await;
            match r {
                Ok(Ok(())) => debug!("saved a console identity"),
                Ok(Err(e)) => warn!("can't save the console identity: {e:#}"),
                Err(e) => warn!("can't save the console identity: {e}"),
            }
        }
        ToAgent::SetLanguage { lang } => {
            crate::i18n::set(lang);
            let r = tokio::task::spawn_blocking(move || crate::config::save_language(lang)).await;
            match r {
                Ok(Ok(())) => info!(?lang, "UI language saved"),
                Ok(Err(e)) => warn!("can't save the UI language: {e:#}"),
                Err(e) => warn!("can't save the UI language: {e}"),
            }
        }
        ToAgent::SetTheme { theme } => {
            let r = tokio::task::spawn_blocking(move || crate::config::save_theme(theme)).await;
            match r {
                Ok(Ok(())) => info!(theme = theme.code(), "theme saved"),
                Ok(Err(e)) => warn!("can't save the theme: {e:#}"),
                Err(e) => warn!("can't save the theme: {e}"),
            }
        }
        ToAgent::SetSoftwareCursor { on } => {
            let r =
                tokio::task::spawn_blocking(move || crate::config::save_software_cursor(on)).await;
            match r {
                Ok(Ok(())) => debug!(on, "software cursor setting saved"),
                Ok(Err(e)) => warn!("can't save the software cursor setting: {e:#}"),
                Err(e) => warn!("can't save the software cursor setting: {e}"),
            }
        }
        ToAgent::SetPlayRemoteSound { on } => {
            let r = tokio::task::spawn_blocking(move || crate::config::save_play_remote_sound(on))
                .await;
            match r {
                Ok(Ok(())) => debug!(on, "remote sound preference saved"),
                Ok(Err(e)) => warn!("can't save the remote sound preference: {e:#}"),
                Err(e) => warn!("can't save the remote sound preference: {e}"),
            }
        }
        ToAgent::SetLockOnEnd { on } => {
            let hub = hub.clone();
            let _ =
                tokio::task::spawn_blocking(move || crate::host::set_lock_on_end(&hub, on)).await;
        }
        ToAgent::SetVirtualSound { on } => {
            let hub = hub.clone();
            let _ =
                tokio::task::spawn_blocking(move || crate::host::set_virtual_sound(&hub, on)).await;
        }
        ToAgent::SetAlwaysVirtual { on } => {
            let hub = hub.clone();
            let _ = tokio::task::spawn_blocking(move || crate::host::set_always_virtual(&hub, on))
                .await;
        }
        ToAgent::SetViewOnly { on } => {
            let gate = agent.gate.clone();
            let _ = tokio::task::spawn_blocking(move || gate.set_view_only(on)).await;
        }
        ToAgent::SetRemoteTerminal { on } => {
            let hub = hub.clone();
            let _ =
                tokio::task::spawn_blocking(move || crate::host::terminal::save_allowed(&hub, on))
                    .await;
        }
        ToAgent::SetSoftwareThreads { threads } => {
            let hub = hub.clone();
            let _ = tokio::task::spawn_blocking(move || {
                crate::host::set_software_threads(&hub, threads)
            })
            .await;
        }
        ToAgent::ReadTerminal { number, offset } => {
            return Some(FromAgent::Terminal {
                output: terminal::read(number, offset),
            });
        }
        ToAgent::EndTerminal { number } => terminal::host().terminate(number),
        ToAgent::SetUsbKeyboardMouse { on } => {
            let hub = hub.clone();
            let _ =
                tokio::task::spawn_blocking(move || crate::host::set_usb_keyboard_mouse(&hub, on))
                    .await;
        }
        ToAgent::SetVirtualDisplayGpu { gpu } => {
            let hub = hub.clone();
            let _ = tokio::task::spawn_blocking(move || {
                crate::host::virtual_display::gpu::set(&hub, gpu)
            })
            .await;
        }
        ToAgent::SetPrivacySettings { change } => {
            let hub = hub.clone();
            let _ = tokio::task::spawn_blocking(move || {
                crate::host::virtual_display::settings::set(&hub, change)
            })
            .await;
        }
        ToAgent::SetUpdate {
            channel,
            check,
            proxy,
        } => {
            let r = tokio::task::spawn_blocking(move || {
                crate::config::save_update(channel, check, proxy.as_deref())
            })
            .await;
            match r {
                Ok(Ok(())) => info!(channel = channel.code(), check, "update settings saved"),
                Ok(Err(e)) => warn!("can't save the update settings: {e:#}"),
                Err(e) => warn!("can't save the update settings: {e}"),
            }
        }
        ToAgent::SetServer {
            server,
            fingerprint,
            token,
        } => {
            // 写进配置文件、换好了之后，状态里的服务器设置跟着变（serve_tray 看着它），托盘随之换过去
            let r = tokio::task::spawn_blocking(move || {
                let choice = crate::config::ServerChoice::new(&server, &fingerprint)?
                    .with_token(&token)?;
                crate::config::set_server(&choice)
            })
            .await;
            match r {
                Ok(Ok(())) => {}
                Ok(Err(e)) => warn!("can't change the relay server: {e:#}"),
                Err(e) => warn!("can't change the relay server: {e}"),
            }
        }
        ToAgent::SaveRelays { relays } => {
            if let Err(e) = tokio::task::spawn_blocking(move || crate::config::relays::save(relays))
                .await
                .unwrap_or_else(|e| Err(e.into()))
            {
                warn!("can't save controller relays: {e:#}");
            }
        }
        ToAgent::RememberRelay {
            server,
            fingerprint,
        } => {
            if let Err(e) = tokio::task::spawn_blocking(move || {
                crate::config::relays::remember(&server, &fingerprint)
            })
            .await
            .unwrap_or_else(|e| Err(e.into()))
            {
                warn!("can't save controller relay certificate: {e:#}");
            }
        }
        ToAgent::SetAutostart { on } => {
            let r = tokio::task::spawn_blocking(move || {
                super::choose_autostart(on)?;
                crate::config::save_autostart(on)
            })
            .await;
            match r {
                Ok(Ok(())) => {
                    info!(on, "autostart changed");
                    autostart.send_replace(on);
                }
                Ok(Err(e)) => warn!("can't change autostart: {e:#}"),
                Err(e) => warn!("can't change autostart: {e}"),
            }
        }
        ToAgent::SaveDevices { devices } => {
            // 只改 [[device]]，每一项写之前再检查一遍（见 devices::to_table）
            let n = devices.len();
            let r =
                tokio::task::spawn_blocking(move || crate::config::save_devices(&devices)).await;
            match r {
                Ok(Ok(())) => debug!(n, "saved the devices"),
                Ok(Err(e)) => warn!("can't save the devices: {e:#}"),
                Err(e) => warn!("can't save the devices: {e}"),
            }
        }
    }
    None
}

// ───────────────────────────── 托盘一侧 ─────────────────────────────

/// 托盘到服务里被控端的连接：断了自动重连，状态写进 [`AppStatus`](crate::status::AppStatus)
pub struct AgentLink {
    tx: mpsc::UnboundedSender<ToAgent>,
    reads: mpsc::Sender<TerminalRead>,
    task: JoinHandle<()>,
}

struct TerminalRead {
    number: u32,
    offset: u64,
    reply: oneshot::Sender<Option<TerminalChunk>>,
}

impl AgentLink {
    /// `on_stopped`：服务运行过、后来停止了（托盘"退出"、卸载、升级）时调用，托盘随之退出
    pub fn start(hub: StatusHub, on_stopped: impl FnOnce() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let (reads, requests) = mpsc::channel(2);
        let task = tauri::async_runtime::spawn(run(hub, rx, requests, on_stopped));
        Self { tx, reads, task }
    }

    /// 发给被控端（没连上时丢弃）
    pub fn send(&self, msg: ToAgent) {
        let _ = self.tx.send(msg);
    }

    pub fn read_terminal(
        &self,
        number: u32,
        offset: u64,
    ) -> oneshot::Receiver<Option<TerminalChunk>> {
        let (reply, rx) = oneshot::channel();
        let _ = self.reads.try_send(TerminalRead {
            number,
            offset,
            reply,
        });
        rx
    }
}

impl Drop for AgentLink {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(
    hub: StatusHub,
    mut rx: mpsc::UnboundedReceiver<ToAgent>,
    mut reads: mpsc::Receiver<TerminalRead>,
    on_stopped: impl FnOnce() + Send + 'static,
) {
    let name = pipe_name(my_session());
    let mut seen_running = false;
    // 断开期间选的界面和更新偏好：连上之后先发，不然就没记进配置文件
    let mut lang = None;
    let mut theme = None;
    let mut software_cursor = None;
    let mut play_remote_sound = None;
    let mut update = None;
    loop {
        match open(&name) {
            Ok(pipe) => {
                let first = [
                    lang.take(),
                    theme.take(),
                    software_cursor.take(),
                    play_remote_sound.take(),
                    update.take(),
                ];
                if let Err(e) =
                    talk(pipe, &hub, &mut rx, &mut reads, &mut seen_running, first).await
                {
                    debug!("lost the connection to the host: {e:#}");
                }
                hub.send_modify(|s| {
                    s.host = HostStatus::default();
                    if let Some(svc) = &mut s.service {
                        svc.connected = false;
                    }
                });
            }
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            Err(_) => {}
        }
        // 断开期间的命令作废，上面这些偏好除外（只留最后一次）
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ToAgent::SetLanguage { .. } => lang = Some(msg),
                ToAgent::SetTheme { .. } => theme = Some(msg),
                ToAgent::SetSoftwareCursor { .. } => software_cursor = Some(msg),
                ToAgent::SetPlayRemoteSound { .. } => play_remote_sound = Some(msg),
                ToAgent::SetUpdate { .. } => update = Some(msg),
                _ => {}
            }
        }
        let (state, console) = tokio::task::spawn_blocking(|| {
            (super::state(), unsafe { WTSGetActiveConsoleSessionId() })
        })
        .await
        .unwrap_or((super::State::Running, my_session()));
        if seen_running
            && matches!(state, super::State::Missing | super::State::Stopped)
            && !super::QUITTING.load(std::sync::atomic::Ordering::Acquire)
        {
            info!(?state, "the Airhand service stopped");
            on_stopped();
            return;
        }
        let running = matches!(state, super::State::Running | super::State::Starting);
        hub.send_if_modified(|s| {
            let Some(svc) = &mut s.service else {
                return false;
            };
            let before = *svc;
            if state != super::State::Unknown {
                svc.running = running;
            }
            // 被控端跑在本会话里（无头虚拟机、只用远程桌面进来的机器）就不算"在另一个用户那里"
            svc.elsewhere = console != my_session() && !svc.connected;
            *svc != before
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// 管道的所有者是不是 SYSTEM 或管理员（被控端以 SYSTEM 运行；普通用户开的管道属于这个用户）
fn owned_by_system(handle: HANDLE) -> bool {
    unsafe {
        let mut owner = PSID::default();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let r = GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut sd),
        );
        if r.is_err() {
            return false;
        }
        let ok = IsWellKnownSid(owner, WinLocalSystemSid).as_bool()
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool();
        LocalFree(Some(HLOCAL(sd.0)));
        ok
    }
}

/// 连接被控端的管道。只要读和写数据的权限（`GENERIC_WRITE` 里还有管道没有给的 `FILE_CREATE_PIPE_INSTANCE`），
/// 并核对管道的所有者
fn open(name: &str) -> std::io::Result<NamedPipeClient> {
    open_pipe(name, true)
}

pub(super) fn open_pipe(name: &str, check_owner: bool) -> std::io::Result<NamedPipeClient> {
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(name),
            FILE_GENERIC_READ.0 | FILE_WRITE_DATA.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            None,
        )
    }
    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))?;
    if check_owner && !owned_by_system(handle) {
        unsafe {
            let _ = CloseHandle(handle);
        }
        warn!("{name} isn't served by Airhand, ignoring it");
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    }
    unsafe { NamedPipeClient::from_raw_handle(handle.0) }
}

async fn talk(
    pipe: NamedPipeClient,
    hub: &StatusHub,
    rx: &mut mpsc::UnboundedReceiver<ToAgent>,
    reads: &mut mpsc::Receiver<TerminalRead>,
    seen_running: &mut bool,
    first: [Option<ToAgent>; 5],
) -> Result<()> {
    let (r, mut w) = tokio::io::split(pipe);
    let mut lines = BufReader::new(r).lines();
    for msg in first.into_iter().flatten() {
        send_line(&mut w, &msg).await?;
    }
    // 同时只发一个读取请求，断管时丢掉等待中的回复，不把输出混进全局状态。
    let mut pending: Option<oneshot::Sender<Option<TerminalChunk>>> = None;
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line? else { return Ok(()) };
                let st = match serde_json::from_str::<FromAgent>(&line)? {
                    FromAgent::Status(st) => *st,
                    FromAgent::Terminal { output } => {
                        if let Some(reply) = pending.take() {
                            let _ = reply.send(output);
                        }
                        continue;
                    }
                };
                *seen_running = true;
                // 控制台跟着被控端用同一个服务器（控制台里改了服务器设置时，被控端换好了才到这里）
                if let Some(server) = &st.server {
                    crate::config::apply_server(server);
                }
                crate::config::relays::apply(st.relays);
                hub.send_modify(|s| {
                    s.host = st.host;
                    s.service = Some(ServiceStatus {
                        connected: true,
                        running: true,
                        elsewhere: false,
                        autostart: st.autostart,
                    });
                });
            }
            msg = rx.recv() => {
                let Some(msg) = msg else { return Ok(()) };
                send_line(&mut w, &msg).await?;
            }
            Some(read) = reads.recv(), if pending.is_none() => {
                if !read.reply.is_closed() {
                    send_line(&mut w, &ToAgent::ReadTerminal { number: read.number, offset: read.offset }).await?;
                    pending = Some(read.reply);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status;

    fn pipe() -> String {
        format!(r"\\.\pipe\airhand-test-{:016x}", rand::random::<u64>())
    }

    fn test_agent(hub: &StatusHub, autostart: bool) -> Agent {
        Agent {
            cmds: mpsc::unbounded_channel().0,
            autostart: Arc::new(watch::Sender::new(autostart)),
            gate: DesktopGate::load(hub.clone()),
            want: Default::default(),
        }
    }

    type TestTray = tokio::io::Lines<BufReader<NamedPipeClient>>;

    fn tray(name: &str) -> TestTray {
        BufReader::new(open_pipe(name, false).unwrap()).lines()
    }

    async fn wait_autostart(tray: &mut TestTray, on: bool) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let line = tray.next_line().await.unwrap().unwrap();
                if serde_json::from_str::<AgentStatus>(&line)
                    .unwrap()
                    .autostart
                    == on
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
    }

    /// 快速启动恢复了服务，用户没有再打开 Airhand：等不到托盘就退出，不能留下空转的进程。
    #[tokio::test]
    async fn manual_host_without_a_tray_times_out() {
        let result =
            tokio::time::timeout(Duration::from_secs(8), Listener::listen_on(pipe(), false))
                .await
                .unwrap();
        assert!(result.is_err());
    }

    /// #105：即使服务已经在运行，没托盘时也不能走到 HostService::start。
    /// 真正的托盘接入后沿用第一条管道，断开后被控端应结束。
    #[tokio::test]
    async fn manual_host_requires_a_tray_before_and_during_hosting() {
        let name = pipe();
        let listen = Listener::listen_on(name.clone(), false);
        tokio::pin!(listen);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut listen)
                .await
                .is_err()
        );
        let mut tray = tray(&name);
        let listener = listen.await.unwrap();
        let hub = status::new_hub();
        let agent = test_agent(&hub, false);
        let serving = tokio::spawn(listener.serve(hub, agent));
        wait_autostart(&mut tray, false).await;
        assert!(!serving.is_finished());
        drop(tray);
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }

    /// 开机自动启动时没有托盘也能运行；运行中修改开关，最后一个托盘断开时按最新的选择。
    #[tokio::test]
    async fn last_tray_uses_the_current_autostart_setting() {
        let name = pipe();
        let listener = Listener::listen_on(name.clone(), true).await.unwrap();
        let hub = status::new_hub();
        let agent = test_agent(&hub, true);
        let autostart = agent.autostart.clone();
        let serving = tokio::spawn(listener.serve(hub, agent));
        let mut first = tray(&name);
        wait_autostart(&mut first, true).await;
        autostart.send_replace(false);
        wait_autostart(&mut first, false).await;
        autostart.send_replace(true);
        wait_autostart(&mut first, true).await;
        drop(first);
        tokio::time::timeout(Duration::from_secs(3), autostart.closed())
            .await
            .unwrap();
        assert!(!serving.is_finished());

        let mut second = tray(&name);
        wait_autostart(&mut second, true).await;
        let mut third = tray(&name);
        wait_autostart(&mut third, true).await;
        autostart.send_replace(false);
        wait_autostart(&mut second, false).await;
        drop(second);
        wait_autostart(&mut third, false).await;
        assert!(!serving.is_finished());
        drop(third);
        tokio::time::timeout(Duration::from_secs(3), serving)
            .await
            .unwrap()
            .unwrap();
    }

    /// 被控端一侧和托盘一侧的消息往返。管道的所有者是运行测试的用户：托盘本来会拒绝它（不是 SYSTEM），这里不检查
    #[tokio::test]
    async fn status_and_commands() {
        let name = pipe();
        let hub = status::new_hub();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let autostart = Arc::new(watch::Sender::new(true));
        let agent = Agent {
            cmds: cmd_tx,
            autostart,
            gate: DesktopGate::load(hub.clone()),
            want: Default::default(),
        };
        let listener = Listener::listen_on(name.clone(), true).await.unwrap();
        tokio::spawn(listener.serve(hub.clone(), agent));

        // 只用托盘的权限（读 + 写数据）就能收发消息
        let pipe = loop {
            match open_pipe(&name, false) {
                Ok(p) => break p,
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        let (r, mut w) = tokio::io::split(pipe);
        let mut lines = BufReader::new(r).lines();
        let mut next = async || -> AgentStatus {
            let line = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            serde_json::from_str(&line).unwrap()
        };
        let first = next().await;
        assert_eq!((first.host.code, first.host.controllers.len()), (None, 0));
        assert!(first.autostart);

        hub.send_modify(|s| s.host.code = Some(123_456));
        assert_eq!(next().await.host.code, Some(123_456));

        // 设置里打开"结束远程后锁屏"：被控端记下，托盘里跟着变
        send_line(&mut w, &ToAgent::SetLockOnEnd { on: true })
            .await
            .unwrap();
        assert_eq!(next().await.host.lock_on_end, Some(true));
        assert!(crate::host::ending::lock_on_end());
        crate::host::ending::set_lock_on_end(false);

        for on in [false, true] {
            send_line(&mut w, &ToAgent::SetUsbKeyboardMouse { on })
                .await
                .unwrap();
            assert_eq!(next().await.host.usb_keyboard_mouse, Some(on));
        }

        // 托盘和服务只交换策略、方式、有没有图片和保存结果，状态中没有图片内容。
        use crate::config::PrivacyPolicy;
        use crate::host::virtual_display::settings::Change;
        let privacy = status::PrivacySettings {
            policy: Some(PrivacyPolicy::Manual),
            saver: Some(true),
            saver_usb: Some(false),
            ..Default::default()
        };
        hub.send_modify(|s| s.host.privacy_settings = Some(privacy));
        assert_eq!(next().await.host.privacy_settings, Some(privacy));
        send_line(
            &mut w,
            &ToAgent::SetPrivacySettings {
                change: Change::Image(Some("invalid".into())),
            },
        )
        .await
        .unwrap();
        let saved = next().await.host.privacy_settings.unwrap();
        assert!(saved.failed && !saved.image);
        assert_eq!(saved.revision, 1);
        for on in [true, false] {
            send_line(
                &mut w,
                &ToAgent::SetPrivacySettings {
                    change: Change::SaverUsb(on),
                },
            )
            .await
            .unwrap();
            let saved = next().await.host.privacy_settings.unwrap();
            assert!(!saved.failed);
            assert_eq!(saved.saver_usb, Some(on));
            assert_eq!(saved.saver, privacy.saver);
            assert_eq!(saved.policy, privacy.policy);
        }
        for policy in [PrivacyPolicy::Automatic, PrivacyPolicy::Manual] {
            send_line(
                &mut w,
                &ToAgent::SetPrivacySettings {
                    change: Change::Policy(policy),
                },
            )
            .await
            .unwrap();
            let saved = next().await.host.privacy_settings.unwrap();
            assert!(!saved.failed);
            assert_eq!(saved.policy, Some(policy));
            assert_eq!(saved.saver, privacy.saver);
        }

        // 模拟装好了虚拟显示器。管道里发来的任意字符串不能写进配置；切回自动也要通知托盘。
        hub.send_modify(|s| s.host.virtual_display_gpu = Some(String::new()));
        assert_eq!(next().await.host.virtual_display_gpu.as_deref(), Some(""));
        for gpu in ["not a GPU\n[host]", "default", ""] {
            send_line(&mut w, &ToAgent::SetVirtualDisplayGpu { gpu: gpu.into() })
                .await
                .unwrap();
            if gpu == "default" || gpu.is_empty() {
                assert_eq!(next().await.host.virtual_display_gpu.as_deref(), Some(gpu));
                assert_eq!(crate::host::virtual_display::gpu::preference(), gpu);
            }
        }

        send_line(&mut w, &ToAgent::NewCode).await.unwrap();
        let cmd = tokio::time::timeout(Duration::from_secs(5), cmd_rx.recv())
            .await
            .unwrap();
        assert!(matches!(cmd, Some(HostCmd::NewCode)));

        // 控制台里改了服务器设置：被控端再检查一遍、换好，状态里的服务器设置跟着变（托盘据此换过去）。
        // 不对的设置不换
        let current = || crate::config::ServerChoice::of(&crate::config::link());
        let before = current();
        assert_eq!(first.server.as_ref(), Some(&before));
        send_line(
            &mut w,
            &ToAgent::SetServer {
                server: "no port".into(),
                fingerprint: String::new(),
                token: String::new(),
            },
        )
        .await
        .unwrap();
        send_line(
            &mut w,
            &ToAgent::SetServer {
                server: " relay.example.net:4433 ".into(),
                fingerprint: "AB".repeat(32),
                token: " relay-test-token ".into(),
            },
        )
        .await
        .unwrap();
        let changed = next().await.server.unwrap();
        assert_eq!(changed.server, "relay.example.net:4433");
        assert_eq!(changed.fingerprint, "ab".repeat(32));
        assert_eq!(changed.token, "relay-test-token");
        assert_eq!(current(), changed);
        crate::config::apply_server(&before);
        assert_eq!(next().await.server.as_ref(), Some(&before));

        // 附加服务器只影响控制端，不能改变被控端的注册链接，也不能覆盖已记住的证书。
        let primary = crate::config::watch_link();
        let mut relay = crate::config::relays::Relay {
            server: "secondary.example.org:4433".into(),
            name: "Secondary".into(),
            fingerprint: String::new(),
            token: String::new(),
            remembered: None,
        };
        send_line(
            &mut w,
            &ToAgent::SaveRelays {
                relays: vec![relay.clone()],
            },
        )
        .await
        .unwrap();
        assert_eq!(next().await.relays, vec![relay.clone()]);
        send_line(
            &mut w,
            &ToAgent::RememberRelay {
                server: relay.server.clone(),
                fingerprint: [0xcd; 32],
            },
        )
        .await
        .unwrap();
        assert_eq!(next().await.relays[0].remembered, Some("cd".repeat(32)));
        relay.name = "Renamed".into();
        send_line(
            &mut w,
            &ToAgent::SaveRelays {
                relays: vec![relay],
            },
        )
        .await
        .unwrap();
        assert_eq!(next().await.relays[0].remembered, Some("cd".repeat(32)));
        send_line(
            &mut w,
            &ToAgent::SaveRelays {
                relays: first.relays.clone(),
            },
        )
        .await
        .unwrap();
        assert_eq!(next().await.relays, first.relays);
        assert!(!primary.has_changed().unwrap());

        // 另一个托盘只拿到状态；读取终端的回复只给请求者，不会当作新状态。
        let pipe = open_pipe(&name, false).unwrap();
        let tray = status::new_hub();
        let (_tx, mut rx) = mpsc::unbounded_channel();
        let (reads, mut requests) = mpsc::channel(1);
        let mut seen = false;
        let link = talk(
            pipe,
            &tray,
            &mut rx,
            &mut requests,
            &mut seen,
            Default::default(),
        );
        let check = async {
            let (reply, answer) = oneshot::channel();
            reads
                .send(TerminalRead {
                    number: 0,
                    offset: 0,
                    reply,
                })
                .await
                .unwrap();
            assert!(answer.await.unwrap().is_none());
            assert_eq!(tray.borrow().host.code, Some(123_456));
            hub.send_modify(|s| s.host.code = Some(654_321));
            assert_eq!(next().await.host.code, Some(654_321));
        };
        tokio::select! {
            result = link => panic!("tray exited early: {result:?}"),
            result = tokio::time::timeout(Duration::from_secs(5), check) => result.unwrap(),
        }
    }
}
