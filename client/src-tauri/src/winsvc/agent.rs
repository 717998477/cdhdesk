//! `--agent`：系统服务在控制台会话里以 SYSTEM 身份启动的被控端（见 [`super::service`]）。
//!
//! 和直接运行时进程内的被控端是同一套代码（[`HostService`]），区别只是没有托盘：
//! 状态和命令经命名管道交给各个托盘（[`super::ipc`]）。服务通过继承来的事件通知它退出；
//! 服务进程意外退出时它也退出。关掉开机自动启动时，托盘不在就不运行被控端（见 [`super::ipc::Listener`]）。

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tracing::{info, warn};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForMultipleObjects,
};
use windows::core::w;

use crate::host::{HostCode, HostService};
use crate::{config, status};

/// 没有托盘，不允许无人值守。服务也应正常停止，不当成被控端崩溃重启。
pub(super) const NO_TRAY: i32 = 2;

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

pub fn run(args: &[String]) -> i32 {
    super::init_debug_logging();
    crate::enable_dpi_awareness();
    // 双显卡电脑上桌面复制要找对显卡：在用到 DXGI 之前
    crate::host::capture::ignore_gpu_preference();

    // 同一时刻只能有一个被控端（服务保证这一点；这里防止手动运行的 --agent 和服务里的同时注册）
    let _single = unsafe {
        match CreateMutexW(None, true, w!("Global\\Airhand.Host")) {
            Ok(h) if GetLastError() != ERROR_ALREADY_EXISTS => h,
            _ => {
                warn!("another Airhand host is already running");
                return 1;
            }
        }
    };

    // 服务给的退出事件、服务进程本身：任何一个有信号就退出。HANDLE 不能跨线程，传值给等待线程。
    let mut handles = Vec::new();
    if let Some(h) = arg(args, "--stop-event").and_then(|v| v.parse::<usize>().ok()) {
        handles.push(h);
    }
    if let Some(pid) = arg(args, "--parent").and_then(|v| v.parse::<u32>().ok()) {
        match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            Ok(h) => handles.push(h.0 as usize),
            Err(e) => {
                warn!("the service process is gone ({e}), exiting");
                return 1;
            }
        }
    }

    // 安装版的配置文件由这里维护：不存在时按默认配置生成，运行中被删掉了也会重新生成（控制码、我的设备不丢）
    if let Err(e) = config::ensure_file() {
        warn!("can't create config.toml: {e:#}");
    }
    config::keep_file();
    let code = tauri::async_runtime::block_on(async {
        // 服务要求停止时，即使还在等托盘也马上退出。取消 hosting 会 drop HostService：
        // 断开所有会话、关闭到服务器的连接，再做下面的锁屏和显示器恢复。
        tokio::select! {
            biased;
            () = service_stopped(handles) => 0,
            code = hosting() => code,
        }
    });
    info!(code, "stopping the host");
    // 还有远程控制（连着的、断线了在等的）就当它结束了：先锁屏，再恢复本机的显示器（见 host::ending）
    crate::host::ending::shutdown();
    // 虚拟显示器恢复原样：停用它，防窥撤下的本机显示器放回去（服务最多等 5 秒，这里最多等 5 秒）
    crate::host::virtual_display::shutdown();
    std::thread::sleep(Duration::from_millis(300));
    code
}

async fn hosting() -> i32 {
    let autostart = config::settings().autostart;
    let listener = match super::ipc::Listener::listen(autostart).await {
        Ok(listener) => listener,
        Err(e) => {
            warn!("the tray can't reach the host: {e:#}");
            return if autostart { 1 } else { NO_TRAY };
        }
    };
    info!(version = config::VERSION, "host started");
    // 把本机的盘共享给控制端（远程磁盘）：被控端跑在这个进程里（服务模式），
    // 所以要在起 HostService 之前做，之后盯着配置文件跟着变（设置界面在托盘的进程里）
    if let Err(e) = crate::share_disks() {
        warn!("can't share the local disks: {e:#}");
    }
    crate::watch_shared_disks();
    // 反向共享：本机的盘给控制端挂（这台机器也可能被当成控制端用）
    crate::share_local_disks();
    let hub = status::new_hub();
    let host = HostService::start(hub.clone(), HostCode::default());
    // 电脑刚开机、还在登录界面（或者锁屏）时，托盘没起来，同账号的设备列表里这台会显示"离线"。
    // 所以服务里的被控端自己报心跳：账号信息取登录用户的（见 account::attach_console_user），
    // 控制码取运行中的被控端（它才是真正在用的那个）
    #[cfg(windows)]
    if crate::account::attach_console_user() {
        let beat = hub.clone();
        crate::account::provide_host(move || {
            let view = status::HostView::of(&beat.borrow(), true);
            let code = view.code?;
            Some(crate::account::HostInfo {
                code,
                pairing: view.pairing,
            })
        });
        crate::account::start_heartbeat();
    }
    let agent = super::ipc::Agent {
        cmds: host.commands(),
        autostart: Arc::new(watch::Sender::new(autostart)),
        gate: host.gate().clone(),
        want: host.want(),
    };
    // 剪贴板里的文件交给托盘（见 super::clip）
    tauri::async_runtime::spawn(super::clip::serve());
    listener.serve(hub, agent).await;
    NO_TRAY
}

async fn service_stopped(raw: Vec<usize>) {
    if raw.is_empty() {
        // 手动运行（调试）：没有服务进程
        return std::future::pending().await;
    }
    // 两个句柄由等待线程独占，托盘先退出时这个线程随 --agent 进程结束。
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || unsafe {
        let handles: Vec<_> = raw.into_iter().map(|h| HANDLE(h as _)).collect();
        WaitForMultipleObjects(&handles, false, INFINITE);
        for h in handles {
            let _ = CloseHandle(h);
        }
        let _ = tx.send(());
    });
    let _ = rx.await;
}
