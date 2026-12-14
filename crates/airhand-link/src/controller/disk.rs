//! 控制端的共享磁盘：把 [`DiskMsg`] 请求交给会话，等它回答。
//!
//! 挂成盘符的那一层（Windows 的 WinFsp 回调）在一个自己的线程上同步地调用 [`DiskClient::call_blocking`]：
//! 它把请求排进会话（控制通道 / 大块通道由 [`DiskMsg::lane`] 决定），等着会话把回答交回来。
//! 会话断了、被控端不回：等到超时返回 `None`，调用方据此告诉 Explorer 出错了。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airhand_proto::disk::DiskMsg;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

/// 控制端要共享给被控端的本机盘（反向：被控端把控制端的盘挂成盘符）
static LOCAL: std::sync::RwLock<Vec<crate::disk::ShareRoot>> = std::sync::RwLock::new(Vec::new());

/// 设成控制端现在愿意共享的本机盘（空：不共享）
pub fn share_local(roots: Vec<crate::disk::ShareRoot>) {
    *LOCAL.write().unwrap() = roots;
}

/// 控制端现在共享的本机盘
pub fn shared_local() -> Vec<crate::disk::ShareRoot> {
    LOCAL.read().unwrap().clone()
}

/// 一次请求最多等多久（网络断了、被控端卡住了：不能让 Explorer 一直转圈）
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// 一次请求没成的原因：通道断了（会话结束/没连上），或者等太久对方没回答
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallFail {
    /// 发不出去：这条会话的发送任务已经不在了
    Closed,
    /// 发出去了，但对方在 [`CALL_TIMEOUT`] 里没回答
    Timeout,
}

#[derive(Clone)]
pub struct DiskClient {
    tx: mpsc::Sender<DiskMsg>,
    pending: Arc<Mutex<HashMap<u32, oneshot::Sender<DiskMsg>>>>,
    next: Arc<AtomicU32>,
    rt: tokio::runtime::Handle,
}

impl DiskClient {
    pub fn new(cap: usize, rt: tokio::runtime::Handle) -> (Self, mpsc::Receiver<DiskMsg>) {
        let (tx, rx) = mpsc::channel(cap);
        (
            Self {
                tx,
                pending: Arc::default(),
                next: Arc::new(AtomicU32::new(1)),
                rt,
            },
            rx,
        )
    }

    /// 关掉一个句柄（不等回答，WinFsp 关文件时不能等）
    pub fn close_handle(&self, id: u32) {
        let _ = self.tx.try_send(DiskMsg::Close { id });
    }

    /// 被控端的回答：交给等着的那个请求（没有人在等的丢掉）
    pub fn handle(&self, msg: DiskMsg) {
        let req = msg.req();
        let tx = self.pending.lock().unwrap().remove(&req);
        if let Some(tx) = tx {
            let _ = tx.send(msg);
        }
    }

    /// 发一个请求、等回答。`None`：会话没了、或者等太久了
    pub async fn call(&self, msg: DiskMsg) -> Option<DiskMsg> {
        self.call_reason(msg).await.ok()
    }

    /// 同 [`Self::call`]，但说清楚是发不出去还是没人回答（诊断日志要）
    pub async fn call_reason(&self, mut msg: DiskMsg) -> Result<DiskMsg, CallFail> {
        let req = self.next.fetch_add(1, Ordering::Relaxed);
        msg = match msg {
            DiskMsg::Roots { .. } => DiskMsg::Roots { req },
            DiskMsg::Stat { path, .. } => DiskMsg::Stat { req, path },
            DiskMsg::List { path, .. } => DiskMsg::List { req, path },
            DiskMsg::Open {
                path,
                write,
                create,
                dir,
                truncate,
                ..
            } => DiskMsg::Open {
                req,
                path,
                write,
                create,
                dir,
                truncate,
            },
            DiskMsg::Read {
                id, offset, len, ..
            } => DiskMsg::Read {
                req,
                id,
                offset,
                len,
            },
            DiskMsg::Write {
                id, offset, data, ..
            } => DiskMsg::Write {
                req,
                id,
                offset,
                data,
            },
            DiskMsg::Truncate { id, size, .. } => DiskMsg::Truncate { req, id, size },
            DiskMsg::Rename {
                from, to, replace, ..
            } => DiskMsg::Rename {
                req,
                from,
                to,
                replace,
            },
            DiskMsg::Remove { path, dir, .. } => DiskMsg::Remove { req, path, dir },
            DiskMsg::Mkdir { path, .. } => DiskMsg::Mkdir { req, path },
            other => other,
        };
        if matches!(msg, DiskMsg::Close { .. }) {
            // 关闭不等回答
            let _ = self.tx.try_send(msg);
            return Err(CallFail::Closed);
        }
        let (otx, orx) = oneshot::channel();
        self.pending.lock().unwrap().insert(req, otx);
        if self.tx.send(msg).await.is_err() {
            self.pending.lock().unwrap().remove(&req);
            return Err(CallFail::Closed);
        }
        match timeout(CALL_TIMEOUT, orx).await.ok().and_then(Result::ok) {
            Some(m) => Ok(m),
            None => {
                self.pending.lock().unwrap().remove(&req);
                Err(CallFail::Timeout)
            }
        }
    }

    /// 同步地调（WinFsp 的回调在自己的线程上，不在 tokio 的线程里）
    pub fn call_blocking(&self, msg: DiskMsg) -> Option<DiskMsg> {
        self.rt.block_on(self.call(msg))
    }

    /// 同 [`Self::call_blocking`]，但失败时说是哪一种失败（反向共享的日志要）
    pub fn call_blocking_reason(&self, msg: DiskMsg) -> Result<DiskMsg, CallFail> {
        self.rt.block_on(self.call_reason(msg))
    }

    /// 一次发好几条、一起等（顺序和传进来的一样）。挂成盘符后读写大文件时用：一条来回要等十几毫秒，
    /// 一条一条地发只能跑到十几 MB/s，同时发几个才能填满网卡
    pub fn call_batch_blocking(&self, msgs: Vec<DiskMsg>) -> Vec<Result<DiskMsg, CallFail>> {
        let n = msgs.len();
        if n <= 1 {
            return msgs
                .into_iter()
                .map(|m| self.call_blocking_reason(m))
                .collect();
        }
        self.rt.block_on(async move {
            let mut set = tokio::task::JoinSet::new();
            for (i, m) in msgs.into_iter().enumerate() {
                let me = self.clone();
                set.spawn(async move { (i, me.call_reason(m).await) });
            }
            let mut out: Vec<Option<Result<DiskMsg, CallFail>>> = vec![None; n];
            while let Some(r) = set.join_next().await {
                let (i, answer) = r.unwrap_or((0, Err(CallFail::Closed)));
                if let Some(slot) = out.get_mut(i) {
                    *slot = Some(answer);
                }
            }
            out.into_iter()
                .map(|o| o.unwrap_or(Err(CallFail::Closed)))
                .collect()
        })
    }

    /// 会话结束：挂着的请求全部放弃，之后也不再发
    pub fn close(&self) {
        self.pending.lock().unwrap().clear();
    }
}
