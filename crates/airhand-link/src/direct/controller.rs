//! 控制端的直连（见 [`super`] 的模块说明）：被控端发来一轮候选地址和它的证书指纹（`HostMsg::Direct`），回答本端的
//! 地址和本端证书的指纹，从连中转的 endpoint 往它的每个地址发起 QUIC 连接（先连上的胜出，TLS 只认被控端给的指纹）；
//! 通了之后接到会话的 [`Paths`] 上（控制通道、Ping / 确认也从直连发一份），直连上被控端发来的流、数据报交给会话。
//! 被控端的探测由会话的接收端从同一条路弹回去（[`crate::controller::HostReceiver`]）。
//!
//! 好几个地址可能通到同一个被控端（同一台电脑的不同地址、局域网的 IPv4 和 IPv6……），两边都会连上好几条：
//! 用哪一条由这边决定，选中之后马上在上面开控制通道、其余的关掉，被控端认的是先开了流的那一条（见 [`super::host`]）。

use std::net::SocketAddr;
use std::time::Duration;

use airhand_proto::SessionLane;
use airhand_proto::session::DirectOffer;
use anyhow::Result;
use quinn::{Connection, Endpoint};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tracing::{debug, info, warn};

use super::tls::{Cert, SERVER_NAME, client_config};
use super::{Paths, Punch, candidates, usable};
use crate::lanes::{Feed, accept_direct, open_lane};

/// 最多花这么久连被控端的直连（被控端那边也在等这么久）
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// 控制端会话的直连任务要的东西
pub(crate) struct Session {
    pub endpoint: Endpoint,
    pub punch: Punch,
    pub session_id: u64,
    /// 服务器看到的本机地址（`SessionGrant::observed`）
    pub observed: SocketAddr,
    /// 会话的两条路：直连通了接上去、断了拿下来
    pub paths: Paths,
    /// 直连上来的流、数据报交给这个会话
    pub feed: Feed,
    /// 被控端发来的候选地址（会话的读任务转过来的）
    pub offers: mpsc::Receiver<DirectOffer>,
    /// 回答被控端（`ControllerMsg::Direct`，排进命令队列）
    pub answer: Box<dyn Fn(DirectOffer) + Send + Sync>,
}

/// 会话的直连任务（见模块说明）。被控端不再发候选地址（会话结束）时返回
pub(crate) async fn run(s: Session) {
    let Session {
        endpoint,
        punch,
        session_id,
        observed,
        paths,
        feed,
        mut offers,
        answer,
    } = s;
    let cert = match Cert::generate() {
        Ok(c) => c,
        Err(e) => {
            warn!(session_id, "direct paths are unavailable: {e:#}");
            return;
        }
    };
    let mut next: Option<DirectOffer> = None;
    loop {
        let offer = match next.take() {
            Some(o) => o,
            None => match offers.recv().await {
                Some(o) => o,
                None => return,
            },
        };
        let ours = candidates(&endpoint, paths.relay(), observed, offer.round).await;
        debug!(session_id, round = offer.round, ?ours, theirs = ?offer.addrs, "the host offers a direct path");
        let addrs = usable(&offer.addrs, &endpoint);
        let conn = {
            let mut listening = punch.listen(&addrs);
            answer(DirectOffer {
                round: offer.round,
                addrs: ours,
                cert: cert.fingerprint,
                punch: Some(listening.token),
            });
            tokio::select! {
                c = connect(&endpoint, &cert, offer.cert, &addrs, &mut listening.learned) => c,
                // 被控端已经开始下一轮了
                o = offers.recv() => {
                    next = o;
                    if next.is_none() { return; }
                    continue;
                }
            }
        };
        let conn = match conn {
            Ok(c) => c,
            Err(e) => {
                debug!(session_id, "no direct path this round: {e:#}");
                continue;
            }
        };
        // 被控端用的是这边开了控制通道的那一条：开不了就用不上
        let send = match open_lane(&conn, session_id, SessionLane::Control).await {
            Ok(s) => s,
            Err(e) => {
                debug!(session_id, "can't open the direct lanes: {e:#}");
                conn.close(0u32.into(), b"lanes");
                continue;
            }
        };
        // 大块通道（剪贴板、共享磁盘）也在这条直连上开一条：开不成只是继续走中转
        let bulk = match open_lane(&conn, session_id, SessionLane::Bulk).await {
            Ok(s) => Some(s),
            Err(e) => {
                debug!(session_id, "can't open the bulk lane on the direct path: {e:#}");
                crate::paths::set_bulk_note(format!("直连上开大块流失败：{e:#}"));
                None
            }
        };
        if bulk.is_some() {
            crate::paths::set_bulk_note("直连上大块流已开");
        }
        info!(session_id, peer = %conn.remote_address(), direct_bulk = bulk.is_some(), "direct connection established, media path not yet selected");
        let mut tasks = JoinSet::new();
        tasks.spawn(accept_direct(conn.clone(), session_id, feed.clone(), None));
        tasks.spawn(paths.attach(conn.clone(), send, bulk));
        tokio::select! {
            e = conn.closed() => info!(session_id, "direct path closed: {e}"),
            o = offers.recv() => next = o,
        }
        paths.detach();
        drop(tasks);
        conn.close(0u32.into(), b"closed");
        if next.is_none() && offers.is_closed() {
            return;
        }
    }
}

/// 先试公告的地址。打洞包来自不同端口时，立即把实际来源也加入竞速（借鉴 ICE 的 peer-reflexive
/// candidate 和 triggered check，RFC 8445 §7.3.1.3–4）。所有候选共用一个截止时间和同一份证书校验。
/// 先连上的胜出，其他连接随之取消（上面一条流也没开过，被控端不会选它们）。
async fn connect(
    endpoint: &Endpoint,
    cert: &Cert,
    host: [u8; 32],
    addrs: &[SocketAddr],
    learned: &mut mpsc::Receiver<SocketAddr>,
) -> Result<Connection> {
    anyhow::ensure!(!addrs.is_empty(), "the host has no usable address");
    let config = client_config(cert, host)?;
    let mut attempts = JoinSet::new();
    let dial = |addr| {
        let connecting = endpoint.connect_with(config.clone(), addr, SERVER_NAME);
        async move { anyhow::Ok(connecting?.await?) }
    };
    for &addr in addrs {
        attempts.spawn(dial(addr));
    }
    let deadline = tokio::time::sleep(CONNECT_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            // 原候选都已失败也继续等打洞包，不能因某个地址立即报错就取消其他尝试。
            Some(addr) = learned.recv() => {
                debug!(%addr, "trying the observed direct peer port");
                attempts.spawn(dial(addr));
            }
            Some(done) = attempts.join_next() => match done {
                Ok(Ok(conn)) => return Ok(conn),
                Ok(Err(e)) => debug!("direct candidate failed: {e:#}"),
                Err(e) => debug!("direct candidate task failed: {e}"),
            },
            _ = &mut deadline => anyhow::bail!("timed out connecting the direct path"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{bind, canonical, tls};
    use quinn::EndpointConfig;

    /// 模拟被控端连中转和连控制端时 NAT 映射到不同端口：唯一公告的端口不应答，
    /// 必须从同一个 UDP socket 读出打洞包的来源，才能用真正的 QUIC 双向认证连上。
    #[tokio::test]
    async fn connects_to_the_port_observed_on_the_punch() {
        let localhost = SocketAddr::from(([127, 0, 0, 1], 0));
        let endpoint = |config| {
            let (socket, punch, runtime) = bind(localhost).unwrap();
            let ep = Endpoint::new_with_abstract_socket(
                EndpointConfig::default(),
                config,
                socket,
                runtime,
            )
            .unwrap();
            let addr = SocketAddr::new(localhost.ip(), ep.local_addr().unwrap().port());
            (ep, punch, addr)
        };
        let host_cert = Cert::generate().unwrap();
        let cert = Cert::generate().unwrap();
        let (host, sender, actual) = endpoint(Some(tls::server_config(&host_cert).unwrap()));
        let (controller, punch, to) = endpoint(None);
        let stale = tokio::net::UdpSocket::bind(localhost).await.unwrap();
        let advertised = [stale.local_addr().unwrap()];
        let mut listening = punch.listen(&advertised);
        let token = listening.token;
        let dial = connect(
            &controller,
            &cert,
            host_cert.fingerprint,
            &advertised,
            &mut listening.learned,
        );
        let accept = async {
            let mut buf = [0; 1500];
            stale.recv_from(&mut buf).await.unwrap();
            sender.send(to, Some(token));
            host.accept().await.unwrap().await.unwrap()
        };
        let (conn, peer) =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(dial, accept) })
                .await
                .expect("the learned port was not tried");
        assert_eq!(canonical(conn.unwrap().remote_address()), actual);
        assert_eq!(tls::peer_fingerprint(&peer), Some(cert.fingerprint));
    }
}
