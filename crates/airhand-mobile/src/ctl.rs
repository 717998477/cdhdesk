//! 控制端：在 [`airhand_link::controller::ControllerService`] 外面包一层给手机界面（Kotlin / Swift）用的接口。
//!
//! * 服务事件（与服务器的连接状态、等待的被控端上线了）：JSON 字符串，[`Ctl::poll_event`] 取：
//!   `{"type":"server","state":ServerState}`、`{"type":"hostOnline","code":123456}`、`devicePresence` 快照（和网页控制台一样）；
//! * 会话数据：每个会话一个队列，[`Ctl::poll_session`] 取。画面 / 光标 / 声音是媒体包
//!   （`airhand_proto::media`，第一个字节是类型 1 / 2 / 3），会话事件是 JSON（第一个字节是 `{`）；
//! * 命令：JSON（[`Cmd`]：`connect` 加上和桌面版、网页版一样的 [`Command`]），[`Ctl::call`] 执行。
//!   画面的确认走单独的 [`Ctl::ack`]（每帧一次，不经过 JSON）。
//!
//! 和网页控制台一样用 [`Frontend::Browser`]：画面在 Kotlin 那边确认；默认送进解码器后确认，
//! 音画同步时进入有界等待队列后确认，避免主动等待被当成网络拥塞。剪贴板也由 Kotlin 自己处理。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airhand_link::controller::{
    Command, ConnectOptions, ControllerService, Frontend, HostOnline, TerminalResume,
};
use airhand_link::net::{MemoryTrust, Report, TrustStore, format_fingerprint, parse_fingerprint};
use airhand_link::secure::{Identity, hex, unhex32};
use airhand_link::{LinkConfig, Problem, ServerState};
use airhand_proto::handshake::DeviceAction;
use airhand_proto::signal::{ResumeToken, WatchedDevice};
use airhand_proto::terminal::TermSize;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use crate::queue::Queue;
use crate::rt::rt;
use crate::session_queue::SessionQueue;

/// 连接服务器用的配置（Kotlin 传来的 JSON）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkSettings {
    pub server: String,
    /// 设置里填的证书指纹；空字符串表示第一次连上时记下（见 `airhand_link::net`）
    #[serde(default)]
    pub fingerprint: String,
    /// 设置里填的接入令牌；空字符串表示用程序内置的默认令牌
    #[serde(default)]
    pub token: String,
    /// 之前第一次连上服务器时记下的指纹（Kotlin 保存在设置里，见 [`TRUST_EVENT`]）
    #[serde(default)]
    pub trust: Option<Learned>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub os: String,
    /// 本机的端到端加密身份：64 位十六进制的私钥（Kotlin 保存在应用的私有目录里）。
    /// 没有时生成一个，用 [`IDENTITY_EVENT`] 交给 Kotlin 保存。做被控端和做控制端用的是同一个
    #[serde(default)]
    pub identity: Option<String>,
}

/// 本机还没有身份、刚生成了一个：`{"type":"identity","key":"64 位十六进制的私钥"}`，
/// Kotlin 保存下来，下次启动时放在 [`LinkSettings::identity`] 里传回来
pub const IDENTITY_EVENT: &str = "identity";

/// 第一次连上服务器时记下的指纹
#[derive(Debug, Deserialize)]
pub struct Learned {
    pub server: String,
    pub fp: String,
}

/// 第一次连上服务器时发给 Kotlin 的事件：`{"type":"serverTrust","server":"...","fp":"64 位十六进制"}`，
/// Kotlin 保存下来，下次启动时放在 [`LinkSettings::trust`] 里传回来
pub const TRUST_EVENT: &str = "serverTrust";

/// 记下的指纹先放在内存里，同时交给 Kotlin 保存
struct EventTrust {
    mem: MemoryTrust,
    events: Arc<Queue<String>>,
}

impl TrustStore for EventTrust {
    fn load(&self, server: &str) -> Option<[u8; 32]> {
        self.mem.load(server)
    }

    fn save(&self, server: &str, fp: [u8; 32]) {
        self.mem.save(server, fp);
        self.events.push(
            json!({ "type": TRUST_EVENT, "server": server, "fp": format_fingerprint(&fp) })
                .to_string(),
        );
    }
}

impl LinkSettings {
    /// 本机的身份（见 [`LinkSettings::identity`]）。没有就生成一个，把它作为事件（[`IDENTITY_EVENT`]）放进 `events`
    pub fn identity(&self, events: &Queue<String>) -> Identity {
        if let Some(k) = self.identity.as_deref().and_then(unhex32) {
            return Identity::from_private(k);
        }
        let id = Identity::generate();
        events.push(json!({ "type": IDENTITY_EVENT, "key": hex(id.private()) }).to_string());
        id
    }

    /// `events`：第一次连上服务器时把记下的指纹作为事件（[`TRUST_EVENT`]）放进这里
    pub fn link(&self, events: Arc<Queue<String>>) -> Result<LinkConfig> {
        let learned = self.trust.as_ref().and_then(|t| {
            let fp = parse_fingerprint(&t.fp).ok()??;
            Some((t.server.trim(), fp))
        });
        let mem = match learned {
            Some((server, fp)) => MemoryTrust::with(server, Some(fp)),
            None => MemoryTrust::default(),
        };
        let mut cfg = LinkConfig::new(
            self.server.trim(),
            &self.fingerprint,
            self.name.clone(),
            self.os.clone(),
        )?;
        if !self.token.trim().is_empty() {
            cfg = cfg.with_token(self.token.trim());
        }
        Ok(cfg.with_store(Arc::new(EventTrust { mem, events })))
    }
}

/// 协议里的路径一律用 `/` 分隔；界面上可能给的是 Windows 的反斜杠（`G:\Download`），换成 `/` 再发
fn wire_path(path: String) -> String {
    path.replace('\\', "/")
}

/// Kotlin 发来的命令
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Cmd {
    /// 只替换列表，不等网络；快照由 `poll_event` 取。
    WatchDevices {
        generation: u32,
        devices: Vec<WatchedDevice>,
    },
    /// 连接被控端（阻塞到有结果），回复 `SessionInfo`。`code` 加上 [`ConnectOptions`] 的字段：重连凭证、
    /// 记下的对方公钥、配对码、开始时的画质和声音（和桌面版、网页版一样）
    Connect {
        code: String,
        #[serde(flatten)]
        opts: ConnectOptions,
    },
    /// 已保存设备的一次性请求。必须指定对方公钥，不能在这里配对。
    DeviceAction {
        code: String,
        host_key: String,
        resume: Option<ResumeToken>,
        action: DeviceAction,
    },
    /// 被控端复制的文件（会话事件 `clipboardFiles` 的 `clip`）：回复给 Kotlin 用的 `key`（见 crate::files）
    RemoteFiles { sid: u32, clip: u32 },
    /// 手机上分享给 Airhand 的文件（打开着的文件描述符）：公告给被控端，它粘贴时才来取（见 crate::files）
    OfferFiles {
        sid: u32,
        files: Vec<crate::files::FdFile>,
    },
    /// 被控端共享了哪些盘（Android：浏览电脑的文件，见 [`DiskList`](Cmd::DiskList)）
    DiskRoots { sid: u32 },
    /// 列一个目录（`path` 是 `"C:\\Users"` 这样）：回复 `{"ok":{"entries":[...],"more":false}}`，
    /// 每项是 `DiskEntry`（`name`/`dir`/`size`/`mtime`）
    DiskList { sid: u32, path: String },
    /// 把一个文件取到手机上的 `dest`（应用自己的目录，绝对路径）：回复 `{"ok":{"bytes":N}}`
    DiskGet {
        sid: u32,
        path: String,
        dest: String,
    },
    /// 把手机上的 `src` 放到电脑的 `path`（对面完整路径，双栏互传的「手机 → 电脑」）：
    /// 回复 `{"ok":{"bytes":N}}`
    DiskPut {
        sid: u32,
        path: String,
        src: String,
    },
    /// 查看电脑上一项文件/目录的详情：回复 `{"ok": DiskEntry}`
    DiskStat { sid: u32, path: String },
    /// 重命名/移动电脑上的文件或目录：回复 `{"ok": DiskEntry}`（或 `{"ok": null}`）
    DiskRename {
        sid: u32,
        from: String,
        to: String,
        #[serde(default)]
        replace: bool,
    },
    /// 删除电脑上的文件或空目录：回复 `{"ok": DiskEntry}`（或 `{"ok": null}`）
    DiskRemove {
        sid: u32,
        path: String,
        #[serde(default)]
        dir: bool,
    },
    /// 在电脑上新建目录：回复 `{"ok": DiskEntry}`（或 `{"ok": null}`）
    DiskMkdir { sid: u32, path: String },
    /// 手机这头的复制：暂停 / 继续（`pause=true` 停）。插队的命令，不用等复制结束
    PaneStall { pause: bool },
    /// 取消手机这头的复制：正在飞的那几块收完就停，对面写到一半的文件删掉
    PaneStop,
    /// Bind before sending Open: even the first prompt goes to the local emulator.
    OpenScreen {
        sid: u32,
        term: u32,
        screen: i64,
        size: TermSize,
        resume: Option<TerminalResume>,
    },
    /// 对会话的操作
    #[serde(untagged)]
    Session(Command),
}

pub struct Ctl {
    svc: ControllerService,
    events: Arc<Queue<String>>,
    sessions: Mutex<HashMap<u32, Arc<SessionQueue>>>,
    /// 手机这头正在跑的复制：暂停 / 取消（见 [`Cmd::PaneStall`]、[`Cmd::PaneStop`]）
    stop: Arc<Stop>,
}

/// 手机这头复制的两个开关
#[derive(Default)]
pub struct Stop {
    paused: std::sync::atomic::AtomicBool,
    cancelled: std::sync::atomic::AtomicBool,
}

impl Stop {
    fn set_paused(&self, on: bool) {
        use std::sync::atomic::Ordering;
        self.paused.store(on, Ordering::Relaxed);
    }

    fn cancel(&self) {
        use std::sync::atomic::Ordering;
        self.cancelled.store(true, Ordering::Relaxed);
        // 暂停着也要能取消：放开暂停，让循环醒过来看到取消
        self.paused.store(false, Ordering::Relaxed);
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 取消标记只管这一次复制：开始新的一次之前清掉
    fn reset(&self) {
        use std::sync::atomic::Ordering;
        self.cancelled.store(false, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
    }

    /// 暂停着就在这里等，等不到（被取消）就返回 false
    async fn wait_if_paused(&self) -> bool {
        while self.paused.load(std::sync::atomic::Ordering::Relaxed) {
            if self.cancelled() {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        }
        !self.cancelled()
    }
}

impl Ctl {
    pub fn start(cfg: &LinkSettings) -> Result<Arc<Ctl>> {
        let events = Arc::new(Queue::new(256));
        let link = Arc::new(cfg.link(events.clone())?);
        let ev = events.clone();
        let report: Report = Arc::new(move |s: ServerState| {
            ev.push(json!({ "type": "server", "state": s }).to_string());
        });
        let ev = events.clone();
        let host_online: HostOnline = Arc::new(move |code: u32| {
            ev.push(json!({ "type": "hostOnline", "code": code }).to_string());
        });
        let identity = cfg.identity(&events);
        let svc =
            ControllerService::start(link, rt().handle().clone(), report, host_online, identity);
        Ok(Arc::new(Ctl {
            svc,
            events,
            sessions: Mutex::default(),
            stop: Arc::default(),
        }))
    }

    pub fn poll_event(&self, timeout: Duration) -> Option<String> {
        self.events.pop(timeout)
    }

    /// 这个会话的信箱还在（会话结束、断开之后就不在了）
    pub fn has_session(&self, sid: u32) -> bool {
        self.sessions.lock().unwrap().contains_key(&sid)
    }

    pub fn poll_session(&self, sid: u32, timeout: Duration) -> Option<Vec<u8>> {
        let q = self.sessions.lock().unwrap().get(&sid).cloned()?;
        q.pop(timeout)
    }

    /// 界面收到了这一帧。Android 只看一个显示器：都是第 0 路画面
    pub fn ack(&self, sid: u32, seq: u32) {
        let _ = self.svc.ack(sid, 0, seq);
    }

    /// 界面采集、编码好的一个麦克风声音包（`airhand_proto::media` 的声音包：头 + Opus）。
    /// 先用 `mic` 命令打开；没打开、包不对、网络跟不上时丢掉
    pub fn mic(&self, sid: u32, packet: &[u8]) {
        let _ = self.svc.mic(sid, bytes::Bytes::copy_from_slice(packet));
    }

    /// 本机摄像头的一帧 baseline JPEG。
    pub fn camera(&self, sid: u32, generation: u32, jpeg: &[u8]) {
        if jpeg.len() >= 4
            && jpeg.len() <= airhand_proto::session::MAX_CAMERA_JPEG
            && jpeg[0] == 0xFF
            && jpeg[1] == 0xD8
            && jpeg[jpeg.len() - 2] == 0xFF
            && jpeg[jpeg.len() - 1] == 0xD9
        {
            self.svc
                .camera(sid, generation, bytes::Bytes::copy_from_slice(jpeg));
        }
    }

    /// 执行命令，返回 JSON：`{"ok": ...}` 或 `{"err": Problem}`
    pub fn call(&self, json: &str) -> String {
        let cmd: Cmd = match serde_json::from_str(json) {
            Ok(c) => c,
            Err(e) => return err(Problem::failed(format!("bad command: {e}"))),
        };
        let r = match cmd {
            Cmd::WatchDevices {
                generation,
                devices,
            } => {
                let events = self.events.clone();
                self.svc
                    .watch_devices(generation, devices, move |snapshot| {
                        events.push(
                            json!({
                                "type": "devicePresence", "generation": snapshot.generation,
                                "online": snapshot.online, "offline": snapshot.offline,
                            })
                            .to_string(),
                        );
                    })
            }
            Cmd::Connect { code, opts } => return self.connect(&code, opts),
            Cmd::DeviceAction {
                code,
                host_key,
                resume,
                action,
            } => {
                return match rt().block_on(self.svc.device_action(&code, &host_key, resume, action))
                {
                    Ok(status) => json!({ "ok": status }).to_string(),
                    Err(p) => err(p),
                };
            }
            Cmd::OpenScreen {
                sid,
                term,
                screen,
                size,
                resume,
            } => {
                let Some(screen) = crate::terminal::lookup(screen) else {
                    return err(Problem::failed("terminal screen closed"));
                };
                let Some(queue) = self.sessions.lock().unwrap().get(&sid).cloned() else {
                    return err(Problem::NoSession);
                };
                queue.bind(term, &screen);
                self.svc.command(Command::TerminalOpen {
                    sid,
                    term,
                    size,
                    resume,
                })
            }
            Cmd::RemoteFiles { sid, clip } => {
                return match self.svc.remote_files(sid, clip) {
                    Ok(o) => json!({ "ok": crate::files::register(o) }).to_string(),
                    Err(p) => err(p),
                };
            }
            Cmd::OfferFiles { sid, files } => {
                let provider = crate::files::FdFiles::new(files);
                if provider.is_empty() {
                    Ok(())
                } else {
                    // 手机上的"发送文件"是用户主动发的：对方可以直接存下来
                    self.svc.offer_files(sid, Arc::new(provider), true)
                }
            }
            Cmd::DiskRoots { sid } => {
                return self.disk(sid, airhand_proto::disk::DiskMsg::Roots { req: 0 });
            }
            Cmd::DiskList { sid, path } => {
                return self.disk(
                    sid,
                    airhand_proto::disk::DiskMsg::List {
                        req: 0,
                        path: wire_path(path),
                    },
                );
            }
            Cmd::DiskGet { sid, path, dest } => return self.disk_get(sid, wire_path(path), dest),
            Cmd::DiskPut { sid, path, src } => return self.disk_put(sid, wire_path(path), src),
            Cmd::DiskStat { sid, path } => {
                return self.disk(
                    sid,
                    airhand_proto::disk::DiskMsg::Stat {
                        req: 0,
                        path: wire_path(path),
                    },
                );
            }
            Cmd::DiskRename {
                sid,
                from,
                to,
                replace,
            } => {
                return self.disk(
                    sid,
                    airhand_proto::disk::DiskMsg::Rename {
                        req: 0,
                        from: wire_path(from),
                        to: wire_path(to),
                        replace,
                    },
                );
            }
            Cmd::DiskRemove { sid, path, dir } => {
                return self.disk(
                    sid,
                    airhand_proto::disk::DiskMsg::Remove {
                        req: 0,
                        path: wire_path(path),
                        dir,
                    },
                );
            }
            Cmd::DiskMkdir { sid, path } => {
                return self.disk(
                    sid,
                    airhand_proto::disk::DiskMsg::Mkdir {
                        req: 0,
                        path: wire_path(path),
                    },
                );
            }
            Cmd::PaneStall { pause } => {
                self.stop.set_paused(pause);
                return json!({ "ok": null }).to_string();
            }
            Cmd::PaneStop => {
                self.stop.cancel();
                return json!({ "ok": null }).to_string();
            }
            Cmd::Session(c) => {
                if let Command::TerminalClose { sid, term } = c
                    && let Some(q) = self.sessions.lock().unwrap().get(&sid)
                {
                    q.unbind(term);
                }
                if let Command::Disconnect { sid } = c
                    && let Some(q) = self.sessions.lock().unwrap().remove(&sid)
                {
                    q.close();
                }
                self.svc.command(c)
            }
        };
        match r {
            Ok(()) => json!({ "ok": null }).to_string(),
            Err(p) => err(p),
        }
    }

    /// 会话的共享磁盘：发一条请求、等回答（Android 浏览电脑文件用，见 [`Cmd::DiskList`])
    fn disk(&self, sid: u32, msg: airhand_proto::disk::DiskMsg) -> String {
        use airhand_proto::disk::DiskMsg;
        let Some(disk) = self.svc.disk(sid) else {
            return err(Problem::NoSession);
        };
        let answer = rt().block_on(disk.call(msg));
        match answer {
            Some(DiskMsg::RootsReply { roots, error, .. }) => match error {
                Some(e) => err(Problem::failed(disk_error_text(e, "列盘符失败"))),
                None => json!({ "ok": roots }).to_string(),
            },
            Some(DiskMsg::ListReply {
                entries,
                more,
                error,
                ..
            }) => match error {
                Some(e) => err(Problem::failed(disk_error_text(e, "列目录失败"))),
                None => json!({ "ok": { "entries": entries, "more": more } }).to_string(),
            },
            Some(DiskMsg::StatReply { entry, error, .. }) => match error {
                Some(e) => err(Problem::failed(disk_error_text(e, "找不到"))),
                None => json!({ "ok": entry }).to_string(),
            },
            Some(DiskMsg::Reply { entry, error, .. }) => match error {
                Some(e) => err(Problem::failed(disk_error_text(e, "操作失败"))),
                None => json!({ "ok": entry }).to_string(),
            },
            Some(other) => err(Problem::failed(format!("对方答的不是要的：{other:?}"))),
            None => err(Problem::failed(
                "对方没有回答（磁盘没共享、会话断了或者超时）",
            )),
        }
    }

    /// 把一个文件从电脑取到手机上（见 [`Cmd::DiskGet`]）：流水线读，写进 `dest`
    fn disk_get(&self, sid: u32, path: String, dest: String) -> String {
        use airhand_proto::disk::DiskMsg;

        let Some(disk) = self.svc.disk(sid) else {
            return err(Problem::NoSession);
        };
        self.stop.reset();
        let opened = rt().block_on(disk.call(DiskMsg::Open {
            req: 0,
            path: path.clone(),
            write: false,
            create: false,
            dir: false,
            truncate: false,
        }));
        let (id, size) = match opened {
            Some(DiskMsg::OpenReply {
                id, entry, error, ..
            }) => {
                if let Some(e) = error {
                    return err(Problem::failed(disk_error_text(e, &format!("打不开 {path}"))));
                }
                match id {
                    Some(id) => (id, entry.map(|e| e.size).unwrap_or(0)),
                    None => return err(Problem::failed(format!("打不开 {path}"))),
                }
            }
            Some(other) => return err(Problem::failed(format!("对方答的不是要的：{other:?}"))),
            None => return err(Problem::failed("对方没有回答")),
        };
        let r = rt().block_on(pump_down(&disk, id, size, &dest, &self.stop));
        disk.close_handle(id);
        match r {
            Ok((bytes, false)) => json!({ "ok": { "bytes": bytes } }).to_string(),
            Ok((bytes, true)) => json!({ "ok": { "bytes": bytes, "cancelled": true } }).to_string(),
            Err(e) => err(Problem::failed(format!("{e}"))),
        }
    }

    /// 把手机上的一个文件放到电脑上（见 [`Cmd::DiskPut`]）：流水线写，写完关句柄
    fn disk_put(&self, sid: u32, path: String, src: String) -> String {
        use airhand_proto::disk::DiskMsg;

        let Some(disk) = self.svc.disk(sid) else {
            return err(Problem::NoSession);
        };
        // 先看本地的：打不开就别去对面建个空文件
        let input = match std::fs::File::open(&src) {
            Ok(f) => f,
            Err(e) => return err(Problem::failed(format!("打不开 {src}：{e}"))),
        };
        self.stop.reset();
        let opened = rt().block_on(disk.call(DiskMsg::Open {
            req: 0,
            path: path.clone(),
            write: true,
            create: true,
            dir: false,
            truncate: true,
        }));
        let id = match opened {
            Some(DiskMsg::OpenReply {
                id, entry, error, ..
            }) => {
                if let Some(e) = error {
                    return err(Problem::failed(disk_error_text(e, &format!("打不开 {path}"))));
                }
                let _ = entry;
                match id {
                    Some(id) => id,
                    None => return err(Problem::failed(format!("打不开 {path}"))),
                }
            }
            Some(other) => return err(Problem::failed(format!("对方答的不是要的：{other:?}"))),
            None => return err(Problem::failed("对方没有回答")),
        };
        let r = rt().block_on(pump_up(&disk, id, input, &self.stop));
        disk.close_handle(id);
        match r {
            Ok((bytes, false)) => json!({ "ok": { "bytes": bytes } }).to_string(),
            Ok((bytes, true)) => {
                // 取消了：对面那个写了一半的文件删掉，别留个残废在那儿
                let gone = rt().block_on(disk.call(DiskMsg::Remove {
                    req: 0,
                    path: path.clone(),
                    dir: false,
                }));
                let _ = gone;
                json!({ "ok": { "bytes": bytes, "cancelled": true } }).to_string()
            }
            Err(e) => err(Problem::failed(format!("{e}"))),
        }
    }

    fn connect(&self, code: &str, opts: ConnectOptions) -> String {
        let queue = Arc::new(SessionQueue::default());
        let result = rt().block_on(
            self.svc
                .connect(code, opts, queue.clone(), Frontend::Browser),
        );
        match result {
            Ok(info) => {
                self.sessions.lock().unwrap().insert(info.sid, queue);
                json!({ "ok": info }).to_string()
            }
            Err(p) => err(p),
        }
    }
}

/// 共享磁盘错误转成人能看懂的话；Android 被控端最常见的 Denied 是没开“所有文件访问权限”
fn disk_error_text(e: airhand_proto::disk::DiskError, what: &str) -> String {
    if e == airhand_proto::disk::DiskError::Denied {
        format!("{what}：拒绝访问（请确认被控端有权限；Android 被控手机需在 Airhand“共享本机”页开启“所有文件访问权限”）")
    } else {
        format!("{what}：{e:?}")
    }
}

/// 流水线上最多几块在飞：8 块 1MiB。以前一块一个来回，高延迟链路上一趟只带回 1MiB，
/// 双栏就比挂载盘慢一截；现在一条来回能并排带 8 块。
const WINDOW: usize = 8;

/// 从电脑流水线读一个文件下来：8 块同时在飞，回来按偏移顺序落盘（乱序写会写错位置）
async fn pump_down(
    disk: &airhand_link::controller::disk::DiskClient,
    id: u32,
    size: u64,
    dest: &str,
    stop: &Stop,
) -> std::io::Result<(u64, bool)> {
    use airhand_proto::disk::DiskMsg;
    use std::collections::BTreeMap;
    use std::io::Write;

    let mut out = std::io::BufWriter::new(std::fs::File::create(dest)?);
    let max = airhand_proto::disk::READ_MAX as u64;
    let mut next = 0u64;
    let mut flushed = 0u64;
    let mut pending: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut set: tokio::task::JoinSet<(u64, Result<Vec<u8>, String>)> = tokio::task::JoinSet::new();

    loop {
        while next < size && set.len() < WINDOW {
            let d = disk.clone();
            let off = next;
            set.spawn(async move {
                let a = d
                    .call(DiskMsg::Read {
                        req: 0,
                        id,
                        offset: off,
                        len: max as u32,
                    })
                    .await;
                let r = match a {
                    Some(DiskMsg::ReadReply { data, error, .. }) => match error {
                        Some(e) => Err(format!("读失败：{e:?}")),
                        None => Ok(data),
                    },
                    Some(other) => Err(format!("对方答的不是要的：{other:?}")),
                    None => Err("对方没有回答".to_string()),
                };
                (off, r)
            });
            next += max;
        }
        if set.is_empty() {
            break;
        }
        if !stop.wait_if_paused().await {
            set.abort_all();
            return Ok((flushed, true));
        }
        let Some(joined) = set.join_next().await else {
            break;
        };
        match joined {
            Ok((off, Ok(data))) => {
                if data.is_empty() {
                    // 对面说没有了，可它说好有 size 这么多：这是坏文件，不能当成功
                    set.abort_all();
                    return Err(std::io::Error::other(format!(
                        "对面只给到 {off} 字节（说好 {size} 字节）"
                    )));
                }
                pending.insert(off, data);
            }
            Ok((off, Err(e))) => {
                set.abort_all();
                return Err(std::io::Error::other(format!("{e}（偏移 {off}）")));
            }
            Err(e) => {
                set.abort_all();
                return Err(std::io::Error::other(format!("{e}")));
            }
        }
        // 按偏移顺序落地
        while let Some(chunk) = pending.remove(&flushed) {
            out.write_all(&chunk)?;
            flushed += chunk.len() as u64;
        }
    }
    while let Some(chunk) = pending.remove(&flushed) {
        out.write_all(&chunk)?;
        flushed += chunk.len() as u64;
    }
    out.flush()?;
    if flushed < size {
        return Err(std::io::Error::other(format!(
            "只收到 {flushed}/{size} 字节，文件不完整"
        )));
    }
    Ok((flushed, false))
}

/// 往电脑流水线写一个文件：边读边发，同样 8 块在飞
async fn pump_up(
    disk: &airhand_link::controller::disk::DiskClient,
    id: u32,
    mut input: std::fs::File,
    stop: &Stop,
) -> std::io::Result<(u64, bool)> {
    use airhand_proto::disk::DiskMsg;
    use std::io::Read;

    let max = airhand_proto::disk::WRITE_MAX as usize;
    let mut set: tokio::task::JoinSet<Result<usize, String>> = tokio::task::JoinSet::new();
    let mut buf = vec![0u8; max];
    let mut offset = 0u64;
    let mut written = 0u64;
    let mut eof = false;

    loop {
        while !eof && set.len() < WINDOW {
            let n = input.read(&mut buf)?;
            if n == 0 {
                eof = true;
                break;
            }
            let data = buf[..n].to_vec();
            let d = disk.clone();
            let off = offset;
            set.spawn(async move {
                let a = d
                    .call(DiskMsg::Write {
                        req: 0,
                        id,
                        offset: off,
                        data,
                    })
                    .await;
                match a {
                    Some(DiskMsg::WriteReply { written, error, .. }) => {
                        let w = written as usize;
                        match error {
                            Some(e) => Err(format!("写失败：{e:?}")),
                            None if w != n => Err(format!("对面只写了 {w}/{n} 字节")),
                            None => Ok(w),
                        }
                    }
                    Some(other) => Err(format!("对方答的不是要的：{other:?}")),
                    None => Err("对方没有回答".to_string()),
                }
            });
            offset += n as u64;
        }
        if set.is_empty() {
            break;
        }
        if !stop.wait_if_paused().await {
            set.abort_all();
            return Ok((written, true));
        }
        match set.join_next().await {
            Some(Ok(Ok(w))) => written += w as u64,
            Some(Ok(Err(e))) => {
                set.abort_all();
                return Err(std::io::Error::other(e));
            }
            Some(Err(e)) => {
                set.abort_all();
                return Err(std::io::Error::other(format!("{e}")));
            }
            None => break,
        }
    }
    Ok((written, false))
}

impl Drop for Ctl {
    fn drop(&mut self) {
        self.events.close();
        for (_, q) in self.sessions.lock().unwrap().drain() {
            q.close();
        }
    }
}

fn err(p: Problem) -> String {
    json!({ "err": p }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse() {
        // 和桌面版、网页版共用的命令样例（crates/airhand-link/tests/protocol.json）
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../airhand-link/tests/protocol.json")).unwrap();
        for c in fixture["commands"].as_array().unwrap() {
            let parsed: Cmd =
                serde_json::from_value(c.clone()).unwrap_or_else(|e| panic!("{c}: {e}"));
            assert!(matches!(parsed, Cmd::Session(_)), "{c}");
        }

        // connect：`code` 加上共用的连接选项（同一个样例）
        let mut connect = fixture["connectOptions"].clone();
        connect["cmd"] = json!("connect");
        connect["code"] = json!("123 456");
        let Cmd::Connect { code, opts } = serde_json::from_value(connect).unwrap() else {
            panic!("not a connect");
        };
        assert_eq!(code, "123 456");
        assert_eq!(
            opts,
            serde_json::from_value::<ConnectOptions>(fixture["connectOptions"].clone()).unwrap()
        );
        assert!(opts.audio && opts.resume.is_some_and(|r| r[15] == 16));
        // 第一次连：只有控制码
        let c: Cmd = serde_json::from_str(r#"{"cmd":"connect","code":"123456"}"#).unwrap();
        assert!(matches!(c, Cmd::Connect { opts, .. } if opts == ConnectOptions::default()));
    }

    #[test]
    fn watching_devices_requires_full_tokens() {
        let mut cmd = json!({
            "cmd": "watchDevices", "generation": 9,
            "devices": [{"code": 123456, "resume": vec![7; 16]}],
        });
        assert!(
            matches!(serde_json::from_value::<Cmd>(cmd.clone()).unwrap(),
            Cmd::WatchDevices { generation: 9, devices }
            if devices == [WatchedDevice { code: 123456, resume: [7; 16] }])
        );
        cmd["devices"][0]["resume"] = json!(null);
        assert!(serde_json::from_value::<Cmd>(cmd).is_err());
    }

    #[test]
    fn device_actions_are_typed_and_require_a_host_key() {
        let mut cmd = json!({
            "cmd": "deviceAction", "code": "123456", "hostKey": "ab".repeat(32), "action": "lockScreen",
        });
        assert!(matches!(
            serde_json::from_value::<Cmd>(cmd.clone()).unwrap(),
            Cmd::DeviceAction {
                action: DeviceAction::LockScreen,
                resume: None,
                ..
            }
        ));
        cmd["action"] = json!("unknown");
        assert!(serde_json::from_value::<Cmd>(cmd.clone()).is_err());
        cmd["action"] = json!("shutdown");
        cmd["hostKey"] = json!(null);
        assert!(serde_json::from_value::<Cmd>(cmd).is_err());
    }

    #[test]
    fn bad_config_is_an_error() {
        let cfg = LinkSettings {
            server: "127.0.0.1:4433".into(),
            fingerprint: "zz".into(),
            token: String::new(),
            trust: None,
            name: String::new(),
            os: String::new(),
            identity: None,
        };
        assert!(cfg.link(Arc::new(Queue::new(4))).is_err());
    }

    /// 第一次连上时记下的指纹：Kotlin 传回来的按服务器地址认，新记下的作为事件交给 Kotlin
    #[test]
    fn learned_fingerprint_roundtrip() {
        let cfg: LinkSettings = serde_json::from_str(&format!(
            r#"{{"server":" relay:4433 ","fingerprint":"","trust":{{"server":"relay:4433","fp":"{}"}}}}"#,
            "ab".repeat(32)
        ))
        .unwrap();
        let events = Arc::new(Queue::new(4));
        let link = cfg.link(events.clone()).unwrap();
        assert!(!link.pinned());
        let airhand_link::net::Trust::FirstUse(store) = &link.trust else {
            panic!("expected trust on first use");
        };
        assert_eq!(store.load("relay:4433"), Some([0xab; 32]));
        assert_eq!(store.load("other:4433"), None);
        store.save("other:4433", [1; 32]);
        let e: serde_json::Value =
            serde_json::from_str(&events.pop(Duration::ZERO).unwrap()).unwrap();
        assert_eq!(
            e,
            json!({ "type": "serverTrust", "server": "other:4433", "fp": "01".repeat(32) })
        );
        // 没有 trust 字段（之前的版本存的设置）也能用
        let old: LinkSettings =
            serde_json::from_str(r#"{"server":"relay:4433","fingerprint":""}"#).unwrap();
        assert!(old.trust.is_none());
        assert!(old.token.is_empty());
        // 自定义接入令牌会随 LinkConfig 一起带给服务器
        let custom: LinkSettings =
            serde_json::from_str(r#"{"server":"relay:4433","fingerprint":"","token":" my-relay-token "}"#)
                .unwrap();
        assert_eq!(custom.token.trim(), "my-relay-token");
        assert_eq!(custom.link(Arc::new(Queue::new(1))).unwrap().token, "my-relay-token");
    }

    #[test]
    fn invalid_code() {
        let ctl = Ctl::start(&LinkSettings {
            server: "127.0.0.1:1".into(),
            fingerprint: String::new(),
            token: String::new(),
            trust: None,
            name: "test".into(),
            os: "test".into(),
            identity: Some("11".repeat(32)),
        })
        .unwrap();
        let r: serde_json::Value = serde_json::from_str(&ctl.call(
            r#"{"cmd":"connect","code":"12","resume":null,"settings":{"fps":30,"bitrateKbps":4000,"maxShort":1080,"adaptive":true,"codec":"h264"},"audio":false}"#,
        ))
        .unwrap();
        assert_eq!(r, json!({ "err": { "kind": "invalidCode" } }));
        // 没有这个会话
        let r: serde_json::Value =
            serde_json::from_str(&ctl.call(r#"{"cmd":"keyframe","sid":9}"#)).unwrap();
        assert_eq!(r, json!({ "err": { "kind": "noSession" } }));
        // 第一个事件是"正在连接服务器"
        let e: serde_json::Value =
            serde_json::from_str(&ctl.poll_event(Duration::from_secs(5)).unwrap()).unwrap();
        assert_eq!(
            e,
            json!({ "type": "server", "state": { "state": "connecting" } })
        );
    }
}
