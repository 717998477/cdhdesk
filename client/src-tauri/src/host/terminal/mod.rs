//! 远程终端（终端会话，见 `airhand_proto::terminal`）。协议层的事（流量控制、断线后留着终端等控制端接回来……）在
//! `airhand_link::host::terminal`，这里只管：
//!
//! * 开伪终端、跑登录的用户的 shell（[`DesktopShells`]）：
//!   * macOS / Linux：`openpty` + 登录 shell（argv[0] 前面加 `-`，和 login(1) 一样），见 [`unix`]；
//!   * Windows：ConPTY（[`conpty`]）。为所有用户安装时被控端是 SYSTEM：以登录的用户的身份开一个助手进程
//!     （`airhand.exe --terminal`），终端开在它里面，被控端经它的标准输入输出收发（见 [`helper`]）。ConPTY 的宿主和
//!     里面的程序得是同一个用户，SYSTEM 开的伪终端里跑不了用户的程序；
//! * 终端会话的平台部分（[`TerminalSession`]）：不采集、不编码，只发 Hello，控制端确认了握手就在托盘里显示它，
//!   会话期间电脑不因为空闲而睡眠（显示器照常熄灭）。
//!
//! 本机用户可以在托盘菜单里关掉"允许远程终端"（config.toml 的 `remote_terminal`，默认开着）：之后终端会话在握手里
//! 就被拒绝，开着的终端马上结束。用什么 shell 可以在 config.toml 里改（`terminal_shell`）。

#[cfg(windows)]
mod conpty;
#[cfg(windows)]
pub mod helper;
#[cfg(unix)]
mod unix;

use std::net::IpAddr;
use std::sync::{Arc, LazyLock, OnceLock};

use airhand_link::host::{
    Acks, Admitted, Outbox, Platform, Pty, Request, Senders, Shells, SpawnError, Start, TermHost,
};
use airhand_proto::session::{ByeReason, HostHello, HostMsg};
use airhand_proto::terminal::{TermError, TermSize};
use anyhow::{Result, bail};
use base64::Engine;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::info;

use super::gate::DesktopGate;
use super::power;
use crate::config;
use crate::status::StatusHub;

/// 终端里用的 `TERM`（xterm.js 和常见的终端一样认 xterm 的控制序列）
#[cfg_attr(windows, allow(dead_code))]
const TERM: &str = "xterm-256color";

/// 允许远程终端：启动时按 config.toml 的 `remote_terminal`，托盘菜单里切换的马上生效（[`set_allowed`]）。
/// 终端会话看着它：关掉时会话结束
static ALLOWED: LazyLock<watch::Sender<bool>> =
    LazyLock::new(|| watch::Sender::new(config::settings().remote_terminal));

/// 现在允不允许远程终端（[`DesktopGate`] 据此让不让终端会话进来）
pub fn allowed() -> bool {
    *ALLOWED.borrow()
}

/// 允许 / 不允许远程终端（保存进 config.toml 的是调用的一方，见 [`save_allowed`]）。
/// 不允许了：开着的、断线后留着的终端马上结束，终端会话也结束（控制端重连时在握手里就被拒绝）
pub fn set_allowed(on: bool) {
    ALLOWED.send_replace(on);
    if !on {
        kill_all();
    }
}

/// 被控端所有的终端（整个进程一份）
pub fn host() -> Arc<TermHost> {
    static HOST: OnceLock<Arc<TermHost>> = OnceLock::new();
    HOST.get_or_init(|| TermHost::new(Arc::new(DesktopShells)))
        .clone()
}

/// 结束所有终端（本机用户断开所有控制端、更换控制码、关掉了远程终端）
pub fn kill_all() {
    host().kill_all();
}

/// 只在本机查看时按需读取。原始字节交给 xterm 解码，UTF-8 字符和转义序列可能跨块。
#[derive(Serialize, Deserialize)]
pub(crate) struct TerminalChunk {
    pub size: TermSize,
    pub offset: u64,
    pub data: String,
    pub more: bool,
}

pub(crate) fn read(number: u32, offset: u64) -> Option<TerminalChunk> {
    let output = host().read(number, offset)?;
    Some(TerminalChunk {
        size: output.size,
        offset: output.offset,
        data: base64::engine::general_purpose::STANDARD.encode(output.data),
        more: output.more,
    })
}

/// 用什么 shell：config.toml 的 `terminal_shell`（没写就是 `None`：用登录的用户平时用的）
fn configured_shell() -> Option<String> {
    config::settings()
        .terminal_shell
        .clone()
        .filter(|s| !s.trim().is_empty())
}

/// 开伪终端、跑登录的用户的 shell（见模块说明）
struct DesktopShells;

impl Shells for DesktopShells {
    fn spawn(&self, size: TermSize) -> Result<Pty, SpawnError> {
        // 会话进来之后本机用户才关掉的：会话马上就要结束了，不再开新的
        if !allowed() {
            return Err(SpawnError::new(TermError::Unavailable));
        }
        let shell = configured_shell();
        #[cfg(windows)]
        {
            if crate::winsvc::is_agent() {
                helper::spawn_as_user(size, shell.as_deref())
            } else {
                conpty::spawn(size, shell.as_deref())
            }
        }
        #[cfg(unix)]
        {
            unix::spawn(size, shell.as_deref())
        }
    }
}

/// 终端会话不发画面：没有画面确认
struct NoVideo;

impl Acks for NoVideo {
    fn ack(&self, _stream: u8, _seq: u32, _arrived: u64) {}
}

/// 终端会话的平台部分（见模块说明）
pub struct TerminalSession {
    session_id: u64,
    /// 双栏文件互传的会话（[`airhand_proto::handshake::SessionMode::Files`]）：不开终端、只看共享磁盘
    files: bool,
    out: Outbox,
    /// 双栏互传：能按对面给的本机路径建公告才报 true（Roots 由 host 在 Files 会话里装上）
    pane_ask: bool,
    /// 控制端确认了握手才在托盘里显示它（同 `Desktop::identity`）
    identity: Option<(Arc<DesktopGate>, IpAddr, Admitted)>,
    /// 本机用户关掉了"允许远程终端"：会话结束
    allowed: watch::Receiver<bool>,
    _up: Option<power::StayUp>,
}

impl TerminalSession {
    pub fn new(
        session_id: u64,
        senders: Senders,
        identity: (Arc<DesktopGate>, IpAddr, Admitted),
        files: bool,
    ) -> Self {
        Self {
            session_id,
            files,
            pane_ask: senders.files.as_ref().is_some_and(|f| f.can_serve_paths()),
            out: senders.out,
            identity: Some(identity),
            allowed: ALLOWED.subscribe(),
            _up: None,
        }
    }
}

impl Platform for TerminalSession {
    type Event = ();

    fn acks(&self) -> Arc<dyn Acks> {
        Arc::new(NoVideo)
    }

    fn confirmed(&mut self) {
        if let Some((gate, ip, admitted)) = self.identity.take() {
            gate.admitted(self.session_id, ip, &admitted);
        }
    }

    async fn start(&mut self, _start: Start) -> Result<()> {
        self._up = Some(power::stay_up());
        let (hostname, os) = crate::sysinfo::host_identity();
        info!(
            session_id = self.session_id,
            files = self.files,
            "a session without the screen is starting"
        );
        self.out.send(&HostMsg::Hello(HostHello {
            hostname,
            os,
            version: config::VERSION.to_string(),
            displays: Vec::new(),
            current_display: 0,
            codecs: Vec::new(),
            platform: super::session::PLATFORM,
            touch: false,
            actions: Vec::new(),
            shown: Vec::new(),
            streams: 0,
            // 文件互传的会话：能不能走文件通道下载（见 Desktop::start 的 pane_ask）
            pane_ask: self.pane_ask,
        }))?;
        Ok(())
    }

    /// 终端的请求不到这里（会话自己处理）；画面、输入这些终端会话用不上。
    /// 双栏互传复用 Files 会话：带目标目录的文件公告必须在这里接住并落盘，
    /// 不能只发 Hello / 提供下载，否则控制端上传会一直等被控端取文件。
    async fn request(&mut self, req: Request) -> Result<()> {
        if let Request::ClipboardFiles(offer) = req {
            let dest = offer.dest().map(<[String]>::to_vec);
            if let Some(dest) = dest {
                crate::autorecv::attach_into(offer, dest);
            }
        }
        Ok(())
    }

    /// 等本机用户关掉"允许远程终端"（文件互传不看这个开关：它跟着共享磁盘走）
    async fn next_event(&mut self) {
        if self.files {
            std::future::pending::<()>().await;
            return;
        }
        loop {
            if self.allowed.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            if !*self.allowed.borrow_and_update() {
                return;
            }
        }
    }

    async fn event(&mut self, _event: ()) -> Result<Option<ByeReason>> {
        bail!("remote terminals were turned off on this computer")
    }

    fn terminals(&self) -> Option<Arc<TermHost>> {
        (!self.files).then(host)
    }

    async fn stop(self) {}
}

/// 托盘菜单里切换"允许远程终端"：写进 config.toml，马上生效，托盘里跟着变。
/// 写不进去就不改（不然重新启动之后又变回去，和菜单里看到的不一样）。要写文件：不在主线程、异步任务里调用
pub(crate) fn save_allowed(hub: &StatusHub, on: bool) {
    match config::save_remote_terminal(on) {
        Ok(()) => {
            set_allowed(on);
            info!(on, "remote terminals: changed");
        }
        Err(e) => tracing::warn!("can't change whether remote terminals are allowed: {e:#}"),
    }
    let on = allowed();
    hub.send_modify(|s| s.host.remote_terminal = Some(on));
}
