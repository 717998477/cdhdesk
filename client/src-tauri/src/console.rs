//! 控制台窗口（WebView）和控制端服务之间的 WebSocket。
//!
//! 协议和网页版一样（见 `airhand_link::console`）：默认由 Worker 接收、解码和绘制。macOS 主窗口
//! 可把压缩视频包直接交给本机播放器（见 `metal`），不经过 WebView。
//! 命令按顺序到达，都不经过 Tauri 的 IPC（它的命令和 Channel 都要在主线程上来回，画面多了会挡住输入和确认）。
//!
//! * 只监听 127.0.0.1，控制台第一次要地址（`console_url` 命令）时才开始监听；
//! * 地址里带着随机的令牌，只有控制台页面拿得到；还只接受控制台页面的 Origin：本机的其它程序、浏览器里的网页都连不上来；
//! * 每条连接就是一个控制台，有自己的控制端服务和到中转服务器的连接（控制台自己显示它的状态）；关掉控制台时一起断开。
//!   本机的被控端不受影响，一直运行；
//! * 每台中转服务器一条 WebSocket。只允许选择配置中已有的服务器，证书设置由 Rust 读取。
//!   其他服务器的会话、二进制通道和会话编号互不影响。

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use airhand_link::console::{self, MAX_MESSAGE, Setup, WsMessage};
use futures_util::{SinkExt, StreamExt, future};
use tauri::{AppHandle, Manager};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::http::header::ORIGIN;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tracing::{info, warn};

use crate::{AppState, clipboard, config};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// 打包进程序的控制台页面的 Origin：Tauri 的自定义协议（Windows 上是 `http://tauri.localhost`，
/// macOS / Linux 上是 `tauri://localhost`）
const CONSOLE_ORIGINS: [&str; 3] = [
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
];

fn dev_origin(app: &AppHandle) -> Option<String> {
    cfg!(debug_assertions)
        .then(|| app.config().build.dev_url.as_ref())
        .flatten()
        .map(|u| u.origin().ascii_serialization())
}

fn is_console_origin(origin: &str, dev_origin: Option<&str>) -> bool {
    CONSOLE_ORIGINS.contains(&origin) || dev_origin == Some(origin)
}

/// 主窗口如果导航到了其他页面，不能沿用控制台的摄像头和麦克风权限。
pub fn is_console_page(view: &tauri::Webview) -> bool {
    view.url()
        .is_ok_and(|url| is_console_url(&url, dev_origin(view.app_handle()).as_deref()))
}

fn is_console_url(url: &tauri::Url, dev_origin: Option<&str>) -> bool {
    // `tauri://localhost` 的 Url::origin() 是不透明的，改用根 URL 比较，保留协议和端口。
    url.join("/")
        .is_ok_and(|root| is_console_origin(root.as_str().trim_end_matches('/'), dev_origin))
}

/// 谁能连上来
struct Gate {
    /// 地址里的随机令牌
    token: String,
    /// 调试构建：Vite 开发服务器的 Origin（tauri.conf.json 的 `devUrl`）
    dev_origin: Option<String>,
}

impl Gate {
    /// 握手请求是控制台页面发来的：地址里的令牌对，Origin 是控制台页面的
    fn allows(&self, req: &Request) -> bool {
        let token_ok = req
            .uri()
            .path()
            .strip_prefix('/')
            .is_some_and(|t| same(t.as_bytes(), self.token.as_bytes()));
        let origin = req.headers().get(ORIGIN).and_then(|o| o.to_str().ok());
        token_ok && origin.is_some_and(|o| is_console_origin(o, self.dev_origin.as_deref()))
    }
}

/// 不带参数是主服务器。指定了附加服务器时，任何解析错误都不能回退到主服务器。
fn target(req: &Request) -> Result<Option<String>, ()> {
    let Some(query) = req.uri().query() else {
        return Ok(None);
    };
    let url = tauri::Url::parse(&format!("ws://localhost/?{query}")).map_err(|_| ())?;
    let mut pairs = url.query_pairs();
    match pairs.next() {
        Some((key, server)) if key == "relay" && !server.is_empty() && pairs.next().is_none() => {
            Ok(Some(server.into_owned()))
        }
        _ => Err(()),
    }
}

fn remember_relay(app: &AppHandle, server: &str, fingerprint: [u8; 32]) {
    #[cfg(windows)]
    {
        let state = app.state::<AppState>();
        if state.service_mode {
            if let Err(e) = state.send_to_service(crate::winsvc::ipc::ToAgent::RememberRelay {
                server: server.to_string(),
                fingerprint,
            }) {
                warn!("can't send the relay certificate to the service: {e:?}");
            }
            return;
        }
    }
    #[cfg(not(windows))]
    let _ = app;
    if let Err(e) = config::relays::remember(server, &fingerprint) {
        warn!("can't remember the relay certificate: {e:#}");
    }
}

/// 开始监听，返回控制台连过来的地址 `ws://127.0.0.1:端口/令牌`
pub async fn listen(app: AppHandle) -> std::io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let gate = Arc::new(Gate {
        token: rand::random::<[u8; 16]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        dev_origin: dev_origin(&app),
    });
    let url = format!("ws://{}/{}", listener.local_addr()?, gate.token);
    tauri::async_runtime::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((tcp, _)) => {
                    tauri::async_runtime::spawn(connection(tcp, gate.clone(), app.clone()));
                }
                Err(e) => {
                    warn!("accepting a console connection failed: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });
    Ok(url)
}

async fn connection(tcp: TcpStream, gate: Arc<Gate>, app: AppHandle) {
    // 输入事件、画面确认都是小消息，不能被 Nagle 算法攒着（本机回环也一样）
    let _ = tcp.set_nodelay(true);
    let mut relay = None;
    #[cfg(any(windows, target_os = "linux"))]
    let mut screen = None;
    // 拒绝时的回应是 tungstenite 定的类型
    #[allow(clippy::result_large_err)]
    let check = |req: &Request, res: Response| {
        if gate.allows(req) {
            #[cfg(any(windows, target_os = "linux"))]
            if let Some(size) = screen_size(req) {
                screen = Some(size);
                return Ok(res);
            }
            if let Ok(selected) = target(req) {
                relay = selected;
                return Ok(res);
            }
        }
        warn!(origin = ?req.headers().get(ORIGIN), "rejected a console connection");
        let mut forbidden = ErrorResponse::new(None);
        *forbidden.status_mut() = StatusCode::FORBIDDEN;
        Err(forbidden)
    };
    // tungstenite 在读到请求地址之前就要设置上限。仅屏幕回传允许大于普通控制台消息的 RGBA 帧。
    let config = WebSocketConfig::default().max_message_size(Some(1 + 1920 * 1080 * 4));
    let accepted = tokio_tungstenite::accept_hdr_async_with_config(tcp, check, Some(config));
    let Ok(Ok(ws)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, accepted).await else {
        return;
    };

    let state = app.state::<AppState>();
    // 控制台开着时才有控制台的身份（见 set_console_service）
    let Some(identity) = state.services.lock().unwrap().controller.clone() else {
        return;
    };
    let mut status = state.hub.subscribe();
    // 原始像素只走这个经过同样 Origin + 令牌校验的独立本机连接，不进入中转或控制队列。
    #[cfg(any(windows, target_os = "linux"))]
    if let Some((w, h)) = screen {
        tokio::select! {
            _ = screen_camera(ws, w, h) => {}
            _ = status.wait_for(|s| !s.console) => {}
        }
        return;
    }
    let mut links = config::watch_link();
    let mut relays = config::relays::watch();
    let link = if let Some(server) = &relay {
        let handle = app.clone();
        let Some(link) = config::relays::link(&relays.borrow_and_update(), server, move |s, fp| {
            remember_relay(&handle, s, fp)
        }) else {
            return;
        };
        link
    } else {
        links.borrow_and_update().clone()
    };
    let choice = config::ServerChoice::of(&link);
    let mut info = crate::app_info();
    info.server.clone_from(&choice.server);
    info.pinned = link.pinned();
    let setup = Setup {
        link,
        identity,
        info: serde_json::to_value(info).unwrap_or_default(),
        // 控制台自己显示和服务器的连接，托盘只显示被控端的
        report: None,
        clipboard: Some(|| Box::new(clipboard::ClipSync::new())),
        session: session_guard(),
        // Windows：把对方的盘挂成本机的盘符（WinFsp）
        mount: crate::mount::mounter(),
        #[cfg(target_os = "macos")]
        video: crate::metal::output(&app),
        #[cfg(not(target_os = "macos"))]
        video: None,
        local_decode: Some(console::LocalDecode {
            codec: airhand_proto::session::Codec::Riv,
            open: riv_decoder,
        }),
    };
    let socket = ws
        .with(|m| future::ready(Ok::<_, tungstenite::Error>(to_tungstenite(m))))
        .map(|m| m.map(from_tungstenite));
    info!("console connected");
    ui_lag_probe(app.clone());
    tokio::select! {
        r = console::serve(socket, setup) => match r {
            Ok(()) => info!("console disconnected"),
            Err(e) => info!("console disconnected: {e:#}"),
        },
        // 关掉了控制台：控制端服务和它的会话马上停下
        _ = status.wait_for(|s| !s.console) => {}
        _ = links.changed(), if relay.is_none() => info!("the primary relay changed"),
        // 重命名、记下证书、编辑其他服务器都不需要重连。
        _ = relays.wait_for(|list| !list.iter().any(|r| r.server == choice.server && r.fingerprint == choice.fingerprint)),
            if relay.is_some() => info!("the selected relay changed"),
    }
}

/// 探针（0.6.26）：量界面线程（tao 的消息循环、WebView2 的宿主线程，`run_on_main_thread` 的闭包都在这跑）
/// 有没有被堵住：每 100 ms 往主线程丢一个闭包，记从丢出到真正执行的间隔，最大值进
/// `airhand_link::probe::CTL_UI_LAG_MAX`，随下一条控制端 `ctlw:` 行打出来。每条控制台连接一个。
fn ui_lag_probe(app: AppHandle) {
    use std::sync::atomic::Ordering::Relaxed;
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let issued = airhand_link::probe::unix_ms();
            let _ = app.run_on_main_thread(move || {
                let waited = airhand_link::probe::unix_ms().saturating_sub(issued);
                if waited < 600_000 {
                    airhand_link::probe::CTL_UI_LAG_MAX.fetch_max(waited, Relaxed);
                }
            });
        }
    });
}

/// RIV 原生解无损层。关键帧保留原会话头，让 WebView 和 Wasm 用同一字段选择视频解码器。
pub(crate) fn riv_decoder() -> console::DecodeFrame {
    use riv_hybrid::{CanvasDecoder, HEADER, Session, Size};
    use std::io::ErrorKind;
    let decoder = std::sync::Mutex::new(None::<CanvasDecoder>);
    Arc::new(move |header, packet, out| {
        let (w, h) = (usize::from(header.width), usize::from(header.height));
        if w > 3840 || w * h > 3840 * 2160 {
            return;
        }
        let start = out.len();
        let result = Size::new(w, h).and_then(|size| {
            let mut decoder = decoder.lock().unwrap();
            if header.key {
                let prefix = packet.get(..HEADER).ok_or(ErrorKind::UnexpectedEof)?;
                let mut next = CanvasDecoder::new(Session::parse(prefix)?.video());
                out.extend_from_slice(prefix);
                next.decode_into(true, size, packet, out)?;
                *decoder = Some(next);
                Ok(())
            } else {
                decoder
                    .as_mut()
                    .ok_or(ErrorKind::InvalidData)?
                    .decode_into(false, size, packet, out)
            }
        });
        if let Err(err) = result {
            out.truncate(start);
            tracing::debug!(?err, "rejected RIV packet");
        }
    })
}

#[cfg(any(windows, target_os = "linux"))]
fn screen_size(req: &Request) -> Option<(u16, u16)> {
    let (w, h) = req
        .uri()
        .query()?
        .strip_prefix("screen=")?
        .split_once('x')?;
    let (w, h) = (w.parse::<u16>().ok()?, h.parse::<u16>().ok()?);
    let valid = |n| (16..=1920).contains(&n) && n % 2 == 0;
    (valid(w) && valid(h) && u32::from(w) * u32::from(h) <= 1920 * 1080).then_some((w, h))
}

#[cfg(any(windows, target_os = "linux"))]
async fn screen_camera(
    mut ws: tokio_tungstenite::WebSocketStream<TcpStream>,
    w: u16,
    h: u16,
) -> Result<(), tungstenite::Error> {
    use crate::host::camera::Camera;
    use airhand_proto::session::CameraState;

    let max = 1 + usize::from(w) * usize::from(h) * 4;
    let status = |s: CameraState| Message::Text(serde_json::to_string(&s).unwrap().into());
    let mut camera = match Camera::screen(w, h) {
        Ok(c) => c,
        Err(e) => return ws.send(status(e)).await,
    };
    loop {
        tokio::select! {
            state = camera.changed() => {
                ws.send(status(state)).await?;
                if !matches!(state, CameraState::Ready | CameraState::Streaming) {
                    break;
                }
            }
            m = ws.next() => match m {
                Some(Ok(Message::Binary(frame))) if frame.len() <= max => camera.push(frame),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => break,
            }
        }
    }
    Ok(())
}

/// 每个会话拿着的：macOS 在远程控制期间暂停 AWDL（本机控制别人也算，见 `awdl`）
fn session_guard() -> Option<fn() -> console::SessionGuard> {
    #[cfg(target_os = "macos")]
    return Some(|| Box::new(crate::awdl::session()));
    #[cfg(not(target_os = "macos"))]
    None
}

/// 比较令牌：花的时间和哪个字节不同无关
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn from_tungstenite(m: Message) -> WsMessage {
    if m.len() > MAX_MESSAGE {
        return WsMessage::Close;
    }
    match m {
        Message::Text(t) => WsMessage::Text(t.as_str().to_owned()),
        Message::Binary(b) => WsMessage::Binary(b),
        Message::Close(_) => WsMessage::Close,
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => WsMessage::Ping,
    }
}

fn to_tungstenite(m: WsMessage) -> Message {
    match m {
        WsMessage::Text(t) => Message::Text(t.into()),
        WsMessage::Binary(b) => Message::Binary(b),
        WsMessage::Ping => Message::Ping(Default::default()),
        WsMessage::Close => Message::Close(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riv_native_decoder_emits_a_patch_and_keeps_bad_records_out_of_the_webview() {
        use airhand_proto::{media::VideoHeader, session::Codec};
        use base64::{Engine, engine::general_purpose::STANDARD};
        // 与 client/tests/riv.test.ts 共用的两条记录：独立黑屏、需要视频窗口的增量。
        let key = STANDARD
            .decode(
                "AAAAAAAAAAcBQAEAAB4EmnXZUAAAAAEAAAAAAQAAAAEDADSfOSUEox2zxgEAAAAEf6nbgQEAAABamkfB",
            )
            .unwrap();
        let edit = STANDARD.decode("AAAAAwAAAAEGAMAAgACAAIAAAAACAQAAACgAAAACAQAE7+X+GQr4X4OC5cEhEQAADALA6VnQ9K+HxBGE+xPfyLQCNDZQtQ==").unwrap();
        let mut h = VideoHeader {
            codec: Codec::Riv,
            width: 320,
            height: 256,
            key: true,
            ..Default::default()
        };
        let decode = riv_decoder();
        let mut out = vec![42];
        decode(&h, &key, &mut out);
        let offset = 1 + riv_hybrid::HEADER;
        assert_eq!(
            out.len(),
            offset + riv_hybrid::CANVAS_HEADER + 320 * 256 * 4
        );
        assert_eq!(&out[1..offset], &key[..riv_hybrid::HEADER]);
        assert_eq!(&out[offset..offset + 8], &[0, 0, 0, 0, 64, 1, 0, 1]);
        assert_eq!(&out[out.len() - 4..], &[0, 0, 0, 255]);
        out.truncate(1);
        decode(&h, &key[..key.len() - 1], &mut out);
        assert_eq!(out, [42]);
        h.key = false;
        decode(&h, &edit, &mut out);
        assert_eq!(out, [42]);
    }

    #[test]
    fn token_comparison() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"abcd"));
        assert!(!same(b"", b"a"));
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn raw_screen_socket_is_bounded_and_separate_from_relays() {
        let parse = |query: &str| {
            let req = Request::builder()
                .uri(format!("/token?{query}"))
                .body(())
                .unwrap();
            (screen_size(&req), target(&req))
        };
        assert_eq!(parse("screen=1920x1080"), (Some((1920, 1080)), Err(())));
        assert_eq!(parse("screen=1920x1920").0, None);
        assert_eq!(parse("screen=1919x1080").0, None);
        assert_eq!(parse("screen=640x360&relay=other"), (None, Err(())));
    }

    /// 只打开 Airhand Screen，验证静态桌面的一帧经过本机 WebSocket、USB 和 DirectShow 后会原样重复。
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs usbip-win2 and FFmpeg"]
    async fn screen_camera_directshow() {
        use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (server, _) = listener.accept().await.unwrap();
        let server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
        let mut worker = WebSocketStream::from_raw_socket(tcp, Role::Client, None).await;
        let task = tokio::spawn(screen_camera(server, 1920, 1080));
        let test = async {
            let ready = worker.next().await.unwrap().unwrap();
            assert_eq!(ready.to_text().unwrap(), "\"ready\"");
            let mut pixels = vec![0; 1 + 1920 * 1080 * 3 / 2];
            for (i, p) in pixels[1..].iter_mut().enumerate() {
                *p = (i % 251) as u8;
            }
            let capture = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    let out = tokio::process::Command::new("ffmpeg")
                        .kill_on_drop(true)
                        .args([
                            "-nostdin",
                            "-v",
                            "error",
                            "-f",
                            "dshow",
                            "-pixel_format",
                            "nv12",
                            "-i",
                            "video=Airhand Screen",
                            "-frames:v",
                            "3",
                            "-c:v",
                            "copy",
                            "-f",
                            "rawvideo",
                            "-",
                        ])
                        .output()
                        .await
                        .unwrap();
                    if out.status.success() {
                        return out.stdout;
                    }
                }
            };
            let feed = async {
                let state = worker.next().await.unwrap().unwrap();
                assert_eq!(state.to_text().unwrap(), "\"streaming\"");
                worker
                    .send(Message::Binary(pixels.clone().into()))
                    .await
                    .unwrap();
            };
            let (video, ()) = tokio::join!(capture, feed);
            assert_eq!(video.len(), 3 * (pixels.len() - 1));
            assert!(
                video
                    .chunks_exact(pixels.len() - 1)
                    .all(|frame| frame == &pixels[1..])
            );
            worker.close(None).await.unwrap();
            task.await.unwrap().unwrap();
        };
        tokio::time::timeout(Duration::from_secs(20), test)
            .await
            .unwrap();
    }

    #[test]
    fn relay_selection_never_falls_back_on_malformed_queries() {
        let parse = |path: &str| target(&Request::builder().uri(path).body(()).unwrap());
        assert_eq!(parse("/token"), Ok(None));
        assert_eq!(
            parse("/token?relay=%5B%3A%3A1%5D%3A4433"),
            Ok(Some("[::1]:4433".into()))
        );
        assert!(parse("/token?relay=").is_err());
        assert!(parse("/token?relay=a&relay=b").is_err());
        assert!(parse("/token?server=a").is_err());
    }

    #[test]
    fn media_permissions_only_apply_to_console_urls() {
        let trusted = |url: &str, dev| is_console_url(&tauri::Url::parse(url).unwrap(), dev);
        for origin in CONSOLE_ORIGINS {
            assert!(trusted(&format!("{origin}/index.html#session"), None));
        }
        assert!(!trusted("about:blank#popout-1", None));
        assert!(!trusted("https://tauri.localhost.example/", None));
        assert!(!trusted("http://tauri.localhost:1420/", None));
        let dev = "http://localhost:1420";
        assert!(!trusted(dev, None));
        assert!(trusted(dev, Some(dev)));
    }

    /// 只有带着令牌、从控制台页面发来的握手才接受
    #[test]
    fn only_the_console_page_gets_in() {
        let gate = Gate {
            token: "0123abcd".into(),
            dev_origin: Some("http://localhost:1420".into()),
        };
        let req = |path: &str, origin: Option<&str>| {
            let mut b = Request::builder().uri(path);
            if let Some(o) = origin {
                b = b.header(ORIGIN, o);
            }
            b.body(()).unwrap()
        };
        for origin in CONSOLE_ORIGINS.into_iter().chain(["http://localhost:1420"]) {
            assert!(gate.allows(&req("/0123abcd", Some(origin))), "{origin}");
        }
        // 令牌不对
        assert!(!gate.allows(&req("/0123abce", Some("tauri://localhost"))));
        assert!(!gate.allows(&req("/", Some("tauri://localhost"))));
        assert!(!gate.allows(&req("/0123abcd/x", Some("tauri://localhost"))));
        // 别的网页、不带 Origin 的（不是浏览器）
        assert!(!gate.allows(&req("/0123abcd", Some("https://evil.example"))));
        assert!(!gate.allows(&req("/0123abcd", Some("null"))));
        assert!(!gate.allows(&req("/0123abcd", None)));
        // 发布版没有开发服务器
        let release = Gate {
            dev_origin: None,
            ..gate
        };
        assert!(!release.allows(&req("/0123abcd", Some("http://localhost:1420"))));
    }

    #[test]
    fn message_conversion() {
        for m in [
            WsMessage::Text("{}".into()),
            WsMessage::Binary(vec![1, 2].into()),
            WsMessage::Ping,
            WsMessage::Close,
        ] {
            assert_eq!(from_tungstenite(to_tungstenite(m.clone())), m);
        }
    }
}
