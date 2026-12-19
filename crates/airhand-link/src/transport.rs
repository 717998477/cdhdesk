//! 会话通道的收发，两端共用：[`write_lane`] 把排好队的帧加密后写进本端的一条通道（控制通道在直连通着时也从直连发一份，
//! 见 [`crate::paths`]），[`next_msg`] 从一条消息通道上取下一条消息，[`open_datagram`] 解开一个控制数据报。
//!
//! 各端自己的在别处：被控端的画面、声音写任务在 `host::write`，控制端的接收端在 [`crate::controller::HostReceiver`]；
//! 通道和数据报从哪里来在 [`crate::lanes`]，几条路上的帧怎么合并在 [`crate::merge`]。
//!
//! 每条通道一条 QUIC 流，有自己的流量控制和丢包重传：画面堵住不影响控制消息，1 MiB 的剪贴板也不挡输入
//! （整条连接的拥塞控制还是共用的）。声音和控制数据报走 QUIC 数据报：不重传，也不排在丢了的包、流里别的消息后面等，
//! 在 QUIC 包里排在所有流的前面。
use crate::merge::{Frame, Merge};
use crate::paths::Paths;
use airhand_proto::SessionLane;
use airhand_proto::datagram;
use airhand_proto::framing::{self, Decoded};
use airhand_proto::handshake::SEAL_OVERHEAD;
use airhand_proto::minicbor::Decode;
use airhand_proto::session::{ControllerMsg, HostMsg};
use anyhow::{Context, Result};
use bytes::Bytes;
use quinn::SendStream;
use std::future::Future;
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::debug;

use crate::secure::{Opener, Sealer};

/// 加密一帧（`u32 长度 | 明文`）。编码时多留了加密开销的位置，通常不用重新分配（[`framing::encode_with_spare`]、
/// `airhand_proto::media::frame`）；同一份数据发给几个会话时（例如 Android 的广播）这里拷贝一次，每个会话的密钥不一样
pub fn seal(frame: Bytes, sealer: &mut Sealer) -> Result<Bytes> {
    let mut v = Vec::from(frame);
    v.reserve(SEAL_OVERHEAD);
    sealer.seal_frame(&mut v)?;
    Ok(Bytes::from(v))
}

/// 写任务从哪里取下一帧（明文，已经带长度前缀）：消息通道是 `crate::queue` 的队列，大块通道也可以是普通的 `mpsc`
pub trait Frames: Send {
    /// 下一帧；`None` 表示发完了，正常结束这条流
    fn next(&mut self) -> impl Future<Output = Option<Bytes>> + Send;
}

impl Frames for mpsc::Receiver<Bytes> {
    async fn next(&mut self) -> Option<Bytes> {
        self.recv().await
    }
}

/// 十秒钟写不进去一帧算对方失联
pub(crate) const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// 往中转上的一条流写一帧密文：写不进去是错误（会话结束）
pub(crate) async fn write_sealed(send: &mut SendStream, sealed: Bytes) -> Result<()> {
    tokio::time::timeout(WRITE_TIMEOUT, send.write_chunk(sealed))
        .await
        .context("session writer stalled")??;
    Ok(())
}

/// 把 `rx` 里排好队的帧（明文，已经带长度前缀）加密后依次写进本端的一条通道，`rx` 发完后正常结束这条流。
/// `mirror`：控制通道在直连通着时每一帧也从直连发一份（中转上照样是完整的一份，见 [`Paths::mirror`]）
pub async fn write_lane(
    mut send: SendStream,
    mut rx: impl Frames,
    mut sealer: Sealer,
    mirror: Option<Paths>,
) -> Result<()> {
    while let Some(bytes) = rx.next().await {
        let sealed = seal(bytes, &mut sealer)?;
        if let Some(p) = &mirror {
            p.mirror(&sealed);
        }
        let len = sealed.len() as u64;
        let started = std::time::Instant::now();
        write_sealed(&mut send, sealed).await?;
        let ms = started.elapsed().as_millis() as u64;
        crate::probe::WR_FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        crate::probe::WR_BYTES.fetch_add(len, std::sync::atomic::Ordering::Relaxed);
        crate::probe::WR_MS.fetch_add(ms, std::sync::atomic::Ordering::Relaxed);
        crate::probe::WR_MAX_MS.fetch_max(ms, std::sync::atomic::Ordering::Relaxed);
    }
    send.finish()?;
    Ok(())
}

/// 大块通道（剪贴板、共享磁盘）：有直连就走直连，没有（或者直连上写不进去）才走中转。
///
/// 挂载盘读一个 256KiB 块要一个来回：走中转是公网往返（实测 44~600ms、5.5MB/s 封顶，占的是被控端上行），
/// 走直连是局域网（2~4ms）。直连那条流在连上直连的时候就开好了（[`crate::paths::Paths::attach`]），
/// 这里只是把帧交给它；它不在了（直连断了、没开成）就回中转，下一帧再看。
pub(crate) async fn write_bulk_lane(
    mut relay: SendStream,
    mut rx: impl Frames,
    mut sealer: Sealer,
    paths: Option<Paths>,
    session_id: u64,
) -> Result<()> {
    // 直连上这条大块流由这个任务独占：没有中间队列，写失败就知道是哪一帧没出去，
    // 可以原样改走中转——不会在计数上留洞（留一个洞对方的合并就永远等下去）
    let mut direct: Option<SendStream> = None;
    let mut retry = tokio::time::Instant::now();
    while let Some(bytes) = rx.next().await {
        let sealed = seal(bytes, &mut sealer)?;
        if direct.is_none()
            && let Some(p) = &paths
            && tokio::time::Instant::now() >= retry
        {
            retry = tokio::time::Instant::now() + Duration::from_secs(2);
            match p.direct() {
                Some(conn) => match crate::lanes::open_lane(&conn, session_id, SessionLane::Bulk)
                    .await
                {
                    Ok(s) => {
                        direct = Some(s);
                        crate::paths::set_bulk_note("大块流已开（直连）");
                    }
                    Err(e) => crate::paths::set_bulk_note(format!("直连在，但开大块流失败：{e:#}")),
                },
                None => crate::paths::set_bulk_note("直连没通，大块仍走中转"),
            }
        }
        if let Some(mut stream) = direct.take() {
            let t0 = tokio::time::Instant::now();
            let r = stream.write_chunk(sealed.clone()).await;
            crate::paths::note_bulk_write(t0.elapsed().as_millis());
            match r {
                Ok(()) => {
                    direct = Some(stream);
                    crate::paths::bulk_count_direct();
                    continue;
                }
                Err(e) => {
                    // 这条流断了：这一帧原样走中转，2s 后再试开一条
                    debug!("the direct bulk stream broke ({e:#}), falling back to the relay");
                    crate::paths::set_bulk_note(format!("直连大块流断了：{e:#}"));
                    retry = tokio::time::Instant::now();
                }
            }
        }
        crate::paths::bulk_count_relay();
        write_sealed(&mut relay, sealed).await?;
    }
    if let Some(mut stream) = direct {
        let _ = stream.finish();
    }
    relay.finish()?;
    Ok(())
}

/// 解开一个数据报（整个数据报：会话 ID、种类、密封单元）里的消息。解不开（被改过、重放的、另一条路上后到的那一份）、
/// 不认识（对方版本新增的）的都是 `None`：数据报本来就会丢
pub(crate) fn open_datagram<T: for<'b> Decode<'b, ()>>(opener: &mut Opener, d: &[u8]) -> Option<T> {
    if datagram::kind(d) != Some(datagram::CONTROL) {
        return None;
    }
    let body = d.get(datagram::HEADER..)?;
    let mut buf = [0; datagram::MAX - datagram::HEADER];
    let sealed = buf.get_mut(..body.len())?;
    sealed.copy_from_slice(body);
    match framing::decode(opener.open_in_place(sealed).ok()?) {
        Ok(Decoded::Msg(m)) => Some(m),
        _ => None,
    }
}

/// 一条消息通道（控制、大块）上的消息：解码、检查通道；对方版本新增的消息跳过。通道结束时为 `None`。
/// 被控端和控制端共用（`M` 是对方发来的消息）。可以放在 `select!` 里（取消不丢消息）
pub(crate) async fn next_msg<M>(merge: &mut Merge, lane: SessionLane) -> Result<Option<M>>
where
    M: for<'b> Decode<'b, ()> + LaneOf,
{
    loop {
        let Some(Frame { data, .. }) = merge.next().await? else {
            return Ok(None);
        };
        match framing::decode::<M>(&data)? {
            Decoded::Msg(m) => {
                anyhow::ensure!(m.lane() == lane, "a message on the wrong lane");
                return Ok(Some(m));
            }
            Decoded::Unknown(variant) => debug!(variant, "skipping a message from a newer peer"),
        }
    }
}

/// 消息走哪条通道（[`next_msg`] 检查用）
pub(crate) trait LaneOf {
    fn lane(&self) -> SessionLane;
}

impl LaneOf for HostMsg {
    fn lane(&self) -> SessionLane {
        HostMsg::lane(self)
    }
}

impl LaneOf for ControllerMsg {
    fn lane(&self) -> SessionLane {
        ControllerMsg::lane(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airhand_proto::session::ControllerDatagram;

    #[test]
    fn control_datagrams_are_bounded_authenticated_and_deduplicated() {
        let (mut sealer, mut opener) = crate::secure::test_lane(false);
        let msg = ControllerDatagram::Ack {
            seq: 8,
            arrived: 19,
            stream: 2,
        };
        let packet = sealer.seal_control(5, &msg).unwrap();
        assert_eq!(datagram::session(&packet), Some(5));
        for n in 0..packet.len() {
            assert!(open_datagram::<ControllerDatagram>(&mut opener, &packet[..n]).is_none());
        }
        let mut tampered = packet.clone();
        tampered[datagram::HEADER] ^= 1;
        assert!(open_datagram::<ControllerDatagram>(&mut opener, &tampered).is_none());
        tampered.resize(datagram::MAX + 1, 0);
        assert!(open_datagram::<ControllerDatagram>(&mut opener, &tampered).is_none());
        assert!(matches!(
            open_datagram(&mut opener, &packet),
            Some(ControllerDatagram::Ack {
                seq: 8,
                arrived: 19,
                stream: 2
            })
        ));
        assert!(open_datagram::<ControllerDatagram>(&mut opener, &packet).is_none());
    }
}
