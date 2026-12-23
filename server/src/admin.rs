//! 后台管理端口（只在设了 `AIRHAND_ADMIN_LISTEN` 时开）：给网页控制台的"管理"页用。
//!
//! 为什么单独一个小 HTTP 服务：控制台是另一个容器里的进程，说话只能是 TCP；这里只开两个接口，
//! 自己解析一行请求就够，不必再拉一个 HTTP 框架进来（中继对依赖大小敏感）。
//!
//! * `GET  /codes`            现在绑定着的控制码和最后露面的时候（`[{"code":"ZJWSZJ","last_seen":1796816134}]`）
//! * `POST /release {"code":"ZJWSZJ"}`  立即释放一个控制码（断开在线的那个、删掉绑定，马上能给别人用）
//! * `GET  /access-token`     现在的接入令牌（`{"token":"..."}`，空字符串表示不检查）
//! * `POST /access-token {"token":"..."}`  改接入令牌（写进 `AIRHAND_ACCESS_TOKEN_FILE`，重启后还是新的）
//! * `POST /certificate/regenerate`  重新生成中继服务器证书并立即让新连接使用（返回新的 SHA-256 指纹）
//!
//! 鉴权：请求头 `x-admin-token` 必须等于 `AIRHAND_ADMIN_TOKEN`。两个都不设就不开这个端口；
//! 只设了监听地址没设口令时拒绝启动（不能开一个谁都能释放控制码的端口）。

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use crate::broker::Broker;

/// 请求行长度的上限：这里只有几十个字节
const MAX_HEAD: usize = 4 * 1024;
/// 请求体的上限
const MAX_BODY: usize = 1024;

/// 需要由持有 QUIC endpoint 的主循环执行的运维操作。
pub enum Control {
    /// 重新生成证书、替换 TLS 配置，返回新指纹或错误说明。
    RegenerateCertificate(oneshot::Sender<Result<String, String>>),
}

pub fn spawn(broker: Arc<Broker>, control: mpsc::Sender<Control>) {
    let listen = match std::env::var("AIRHAND_ADMIN_LISTEN") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => return,
    };
    let token = match std::env::var("AIRHAND_ADMIN_TOKEN") {
        Ok(v) if !v.trim().is_empty() => v.trim().to_string(),
        _ => {
            warn!(
                "AIRHAND_ADMIN_LISTEN is set but AIRHAND_ADMIN_TOKEN is not: admin port stays closed"
            );
            return;
        }
    };
    tokio::spawn(async move {
        if let Err(e) = serve(&listen, token, broker, control).await {
            warn!("admin port: {e:#}");
        }
    });
}

async fn serve(
    listen: &str,
    token: String,
    broker: Arc<Broker>,
    control: mpsc::Sender<Control>,
) -> Result<()> {
    let addr: SocketAddr = listen
        .parse()
        .with_context(|| format!("invalid AIRHAND_ADMIN_LISTEN: {listen:?}"))?;
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("can't listen on {listen}"))?;
    info!("admin port on http://{listen} (only for the web console)");
    loop {
        let (stream, _peer) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                warn!("admin port accept failed: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let broker = broker.clone();
        let token = token.clone();
        let control = control.clone();
        tokio::spawn(async move {
            if let Err(e) = handle(stream, &token, broker, control).await {
                warn!("admin request: {e:#}");
            }
        });
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

async fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buf = Vec::new();
    let mut body_len = 0usize;
    // 先把头和体都收进来（请求很小）
    loop {
        let mut chunk = [0u8; 1024];
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut chunk))
            .await
            .context("client too slow")??;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_HEAD + MAX_BODY {
            bail!("request too large");
        }
        if let Some(split) = find_head_end(&buf) {
            if body_len == 0 {
                // 头齐了，看看要不要继续读体
                let head = String::from_utf8_lossy(&buf[..split]).to_string();
                body_len = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                if body_len > MAX_BODY {
                    bail!("body too large");
                }
            }
            if buf.len() >= split + 4 + body_len {
                break;
            }
        }
    }
    let split = find_head_end(&buf).context("incomplete request")?;
    let head = String::from_utf8_lossy(&buf[..split]).to_string();
    let mut lines = head.lines();
    let first = lines.next().context("empty request")?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_ascii_uppercase();
    let path = parts.next().unwrap_or_default().to_string();
    let headers = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let body = String::from_utf8_lossy(&buf[split + 4..]).to_string();
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn respond(stream: &mut TcpStream, status: u16, reason: &str, body: &str) -> Result<()> {
    let out = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(out.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

async fn handle(
    mut stream: TcpStream,
    token: &str,
    broker: Arc<Broker>,
    control: mpsc::Sender<Control>,
) -> Result<()> {
    let req = match read_request(&mut stream).await {
        Ok(r) => r,
        Err(e) => {
            let _ = respond(
                &mut stream,
                400,
                "Bad Request",
                r#"{"error":"bad request"}"#,
            )
            .await;
            return Err(e);
        }
    };
    if req.header("x-admin-token") != Some(token) {
        let _ = respond(&mut stream, 401, "Unauthorized", r#"{"error":"token"}"#).await;
        return Ok(());
    }
    let path = req.path.split('?').next().unwrap_or_default();
    match (req.method.as_str(), path) {
        ("GET", "/codes") => {
            let list: Vec<serde_json::Value> = broker
                .bound_codes()
                .into_iter()
                .map(|(code, last_seen, pairing)| {
                    serde_json::json!({
                        "code": airhand_proto::code_chars(code),
                        "pairing": pairing,
                        "last_seen": last_seen,
                    })
                })
                .collect();
            respond(&mut stream, 200, "OK", &serde_json::to_string(&list)?).await?;
        }
        ("POST", "/release") => {
            #[derive(serde::Deserialize)]
            struct Release {
                code: String,
            }
            let r: Release = match serde_json::from_str(&req.body) {
                Ok(r) => r,
                Err(_) => {
                    respond(
                        &mut stream,
                        400,
                        "Bad Request",
                        r#"{"error":"invalid JSON"}"#,
                    )
                    .await?;
                    return Ok(());
                }
            };
            let Some(code) = airhand_proto::parse_code(&r.code) else {
                respond(
                    &mut stream,
                    400,
                    "Bad Request",
                    r#"{"error":"invalid code"}"#,
                )
                .await?;
                return Ok(());
            };
            let released = broker.forget_code(code);
            info!(code = %airhand_proto::code_chars(code), released, "control code released (admin)");
            respond(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({ "released": released }).to_string(),
            )
            .await?;
        }
        ("GET", "/access-token") => {
            let token = broker.access_token();
            respond(
                &mut stream,
                200,
                "OK",
                &serde_json::json!({ "token": token }).to_string(),
            )
            .await?;
        }
        ("POST", "/access-token") => {
            #[derive(serde::Deserialize)]
            struct Set {
                token: String,
            }
            let r: Set = match serde_json::from_str(&req.body) {
                Ok(r) => r,
                Err(_) => {
                    respond(
                        &mut stream,
                        400,
                        "Bad Request",
                        r#"{"error":"invalid JSON"}"#,
                    )
                    .await?;
                    return Ok(());
                }
            };
            let token = r.token.trim().to_string();
            if token.len() < 4 || token.len() > 128 {
                respond(
                    &mut stream,
                    400,
                    "Bad Request",
                    r#"{"error":"token must be 4-128 characters"}"#,
                )
                .await?;
                return Ok(());
            }
            match broker.set_access_token(&token) {
                Ok(()) => {
                    info!("access token changed (admin)");
                    respond(
                        &mut stream,
                        200,
                        "OK",
                        &serde_json::json!({ "token": token }).to_string(),
                    )
                    .await?;
                }
                Err(e) => {
                    respond(
                        &mut stream,
                        500,
                        "Internal Server Error",
                        &serde_json::json!({ "error": e }).to_string(),
                    )
                    .await?;
                }
            }
        }
        ("POST", "/certificate/regenerate") => {
            let (tx, rx) = oneshot::channel();
            if control
                .send(Control::RegenerateCertificate(tx))
                .await
                .is_err()
            {
                respond(
                    &mut stream,
                    503,
                    "Service Unavailable",
                    r#"{"error":"relay loop is unavailable"}"#,
                )
                .await?;
                return Ok(());
            }
            match tokio::time::timeout(Duration::from_secs(15), rx).await {
                Ok(Ok(Ok(fingerprint))) => {
                    info!(%fingerprint, "relay certificate regenerated (admin)");
                    respond(
                        &mut stream,
                        200,
                        "OK",
                        &serde_json::json!({ "fingerprint": fingerprint }).to_string(),
                    )
                    .await?;
                }
                Ok(Ok(Err(e))) => {
                    respond(
                        &mut stream,
                        500,
                        "Internal Server Error",
                        &serde_json::json!({ "error": e }).to_string(),
                    )
                    .await?;
                }
                _ => {
                    respond(
                        &mut stream,
                        504,
                        "Gateway Timeout",
                        r#"{"error":"certificate regeneration timed out"}"#,
                    )
                    .await?;
                }
            }
        }
        _ => {
            respond(&mut stream, 404, "Not Found", r#"{"error":"not found"}"#).await?;
        }
    }
    Ok(())
}
