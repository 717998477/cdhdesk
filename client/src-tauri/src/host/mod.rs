//! 被控端服务：保持与服务器的连接（自动重连、取回原控制码），并为每个控制端请求启动会话。

mod annotation;
#[cfg(windows)]
mod application;
pub(crate) mod audio;
pub(crate) mod camera;
pub mod capture;
pub(crate) mod clock;
mod cursor;
#[cfg(windows)]
pub(crate) mod desktop;
mod device_action;
#[cfg(any(windows, target_os = "linux"))]
pub(crate) mod dock;
pub mod encoder;
pub(crate) mod ending;
pub(crate) mod gamepad;
pub mod gate;
mod input;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
pub(crate) mod mic;
mod pace;
mod pipeline;
mod power;
#[cfg(target_os = "macos")]
pub(crate) mod sck;
mod session;
pub(crate) mod terminal;
#[cfg(windows)]
mod user_process;
pub mod virtual_display;
#[cfg(windows)]
pub(crate) mod vitals;
#[cfg(target_os = "linux")]
pub(crate) mod wayland;
#[cfg(target_os = "linux")]
pub(crate) mod x11;

use std::sync::{Arc, Mutex, MutexGuard};

use airhand_link::ServerState;
use airhand_link::files::LocalFs;
use airhand_link::host::HostEvents;
use airhand_proto::signal::Reclaim;

use gate::DesktopGate;
use tauri::async_runtime::JoinHandle;
use tokio::sync::mpsc;
use tracing::{info, warn};

pub use airhand_link::host::{HostCmd, WantCode};

use crate::config;
use crate::status::StatusHub;

/// 在"每显示器 DPI 感知"上下文中执行（线程级）。
///
/// DXGI 返回的是物理像素坐标，而 DPI 未感知的线程调用 `GetSystemMetrics` 等 API 会得到
/// 缩放后的逻辑坐标，两者混用会导致鼠标位置错位。所有涉及坐标的调用都包在这里面。
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn dpi_aware<T>(f: impl FnOnce() -> T) -> T {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let r = f();
        if !old.is_invalid() {
            SetThreadDpiAwarenessContext(old);
        }
        r
    }
    #[cfg(not(windows))]
    f()
}

/// 整个被控端缺少的系统权限：`(屏幕与系统录音, 辅助功能)`，true = 缺少。Wayland 的授权是每会话独立的。
pub(crate) fn missing_permissions() -> (bool, bool) {
    #[cfg(target_os = "macos")]
    {
        let p = macos::permissions();
        (!p.screen, !p.input)
    }
    #[cfg(not(target_os = "macos"))]
    {
        (false, false)
    }
}

/// 走 Wi-Fi、AWDL 开着（只有 macOS 看，见 `crate::awdl::hint`）：告诉控制端画面可能周期性地卡顿
pub(crate) fn awdl_hint() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::awdl::hint()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// 本机复制的文件交给谁读（公告给控制端，它粘贴时来取）：一般是本进程直接读（[`LocalFs`]）；
/// Windows 服务里的被控端是 SYSTEM，交给托盘以登录的用户的身份读（见 `winsvc::clip`），没有托盘就不公告。
/// 一个都不在了（剪贴板里的路径都没了）时也不公告
pub(crate) async fn clip_provider(
    paths: Vec<std::path::PathBuf>,
) -> Option<Arc<dyn airhand_link::files::Provider>> {
    #[cfg(windows)]
    if crate::winsvc::is_agent() {
        return crate::winsvc::clip::provider(paths).await;
    }
    let local = tokio::task::spawn_blocking(move || LocalFs::new(&paths))
        .await
        .ok()?;
    (!local.is_empty()).then(|| Arc::new(local) as Arc<dyn airhand_link::files::Provider>)
}

/// 双栏下载：对面点开本机目录、要这些路径时，按本机读法建一组文件（见 `airhand_link::files::Roots`）。
/// 路径的规矩和落盘那边一样（`C:/Users/x` 才认），不合规矩的整条跳过；一条都没有就报错，对面会看到失败
pub(crate) struct DesktopRoots;

impl airhand_link::files::Roots for DesktopRoots {
    fn provider(
        &self,
        paths: Vec<Vec<String>>,
    ) -> Result<Arc<dyn airhand_link::files::Provider>, airhand_link::files::FileError> {
        let mut roots = Vec::new();
        for segs in paths {
            match crate::autorecv::root_of(&segs) {
                Some(p) => roots.push(p),
                None => warn!(?segs, "双栏：对面要的路径不对劲，跳过"),
            }
        }
        if roots.is_empty() {
            return Err(airhand_link::files::FileError::Invalid);
        }
        let local = LocalFs::new(&roots);
        if local.is_empty() {
            return Err(airhand_link::files::FileError::NotFound);
        }
        Ok(Arc::new(local))
    }
}

/// 设置里的"软件编码线程数"：写进 config.toml，被控端编码管线每秒重读配置，改完马上生效。
/// 要写文件：不在主线程、异步任务里调用
pub(crate) fn set_software_threads(hub: &StatusHub, threads: u16) {
    match config::save_software_threads(threads) {
        Ok(()) => {
            info!(threads, "software encoder threads changed");
            hub.send_modify(|s| s.host.software_threads = Some(threads));
        }
        Err(e) => warn!("can't save software_threads: {e:#}"),
    }
}

/// 托盘菜单里切换"结束远程后锁屏"（见 [`ending`]）：写进 config.toml，马上生效，托盘里跟着变。
/// 写不进去就不改（不然重新启动之后又变回去，和菜单里看到的不一样）。要写文件：不在主线程、异步任务里调用
pub(crate) fn set_lock_on_end(hub: &StatusHub, on: bool) {
    match config::save_lock_on_end(on) {
        Ok(()) => {
            ending::set_lock_on_end(on);
            info!(
                on,
                "locking the screen when the remote control ends: changed"
            );
        }
        Err(e) => warn!("can't change locking the screen when the remote control ends: {e:#}"),
    }
    // 勾选项被点击时系统已经翻转了勾选状态：没改成也要按现在的刷新一次
    let on = ending::lock_on_end();
    hub.send_modify(|s| s.host.lock_on_end = Some(on));
}

/// 同时控制桌面的会话共用键鼠。只在创建新的一套时读取，不在改设置时插拔设备。
#[cfg(windows)]
static USB_KEYBOARD_MOUSE: std::sync::LazyLock<Mutex<bool>> =
    std::sync::LazyLock::new(|| Mutex::new(config::settings().usb_keyboard_mouse));

#[cfg(windows)]
fn usb_keyboard_mouse() -> bool {
    *USB_KEYBOARD_MOUSE.lock().unwrap()
}

#[cfg(windows)]
pub(crate) fn set_usb_keyboard_mouse(hub: &StatusHub, on: bool) {
    // 多个托盘可以同时修改：按保存顺序更新偏好和界面。
    let mut preference = USB_KEYBOARD_MOUSE.lock().unwrap();
    if let Err(e) = config::save_usb_keyboard_mouse(on) {
        warn!("can't save the USB keyboard and mouse setting: {e:#}");
        return;
    }
    *preference = on;
    hub.send_modify(|s| s.host.usb_keyboard_mouse = Some(on));
}

/// 菜单栏图标的菜单里切换"不自动睡眠"（macOS，见 [`power`]）：写进 config.toml，马上生效，菜单里跟着变。
/// 设置里切换"使用虚拟声卡"（见 `audio::virtual_sound`）。开着时装（没有权限时弹 UAC），关掉时删掉。
/// 写不进去就不改
pub(crate) fn set_virtual_sound(hub: &StatusHub, on: bool) {
    if !cfg!(windows) {
        return;
    }
    match config::save_virtual_sound(on) {
        Ok(()) => {
            hub.send_modify(|s| s.host.virtual_sound = Some(on));
            // 装驱动、删设备都慢，不在这里等
            let hub2 = hub.clone();
            std::thread::spawn(move || {
                let r = if on {
                    audio::virtual_sound::switch_on()
                } else {
                    audio::virtual_sound::switch_off()
                };
                match r {
                    Ok(()) => hub2.send_modify(|s| {
                        s.host.virtual_sound_problem = audio::virtual_sound::problem()
                    }),
                    Err(e) => {
                        warn!("virtual sound card: {e:#}");
                        hub2.send_modify(|s| {
                            s.host.virtual_sound_problem = audio::virtual_sound::problem()
                        });
                    }
                }
            });
        }
        Err(e) => warn!("can't change using the virtual sound card: {e:#}"),
    }
}

/// 设置里切换"总是使用 Airhand 的虚拟显示器"（见 `host::virtual_display`）。写不进去就不改
pub(crate) fn set_always_virtual(hub: &StatusHub, on: bool) {
    if !cfg!(windows) {
        return;
    }
    match config::save_always_virtual(on) {
        Ok(()) => virtual_display::set_always_virtual(on),
        Err(e) => warn!("can't change always using the virtual display: {e:#}"),
    }
    let on = virtual_display::always_virtual();
    hub.send_modify(|s| s.host.always_virtual = Some(on));
}

/// 写不进去就不改（理由同 [`set_lock_on_end`]）。要写文件：不在主线程、异步任务里调用
pub(crate) fn set_prevent_sleep(hub: &StatusHub, on: bool) {
    match config::save_prevent_sleep(on) {
        Ok(()) => {
            power::set_prevent_sleep(on);
            info!(on, "preventing automatic sleep: changed");
        }
        Err(e) => warn!("can't change preventing automatic sleep: {e:#}"),
    }
    let on = power::prevent_sleep();
    hub.send_modify(|s| s.host.prevent_sleep = Some(on));
}

/// 采集失败是不是因为缺少系统权限（这种情况由会话用 `Notice::MissingPermissions` 单独说明）。
pub(crate) fn missing_permission(e: &anyhow::Error) -> bool {
    #[cfg(target_os = "macos")]
    {
        e.chain().any(|c| c.is::<macos::PermissionDenied>())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = e;
        false
    }
}

/// 本机的控制码和取回它用的密钥（服务器分配的，固定不变，见 `airhand_proto::signal` 的"固定控制码"）。克隆出来的是同一份。
///
/// 同一个进程里被控端停下再启动时（托盘进程里被控端一直运行，现在只有测试这样做；以前 macOS / Linux 打开控制台时
/// 被控端会停下）要接着用现在的控制码，所以服务器分配、更换控制码、换密钥时都记在这里，
/// 不能再从 [`config::settings`] 拿：那是进程启动时读到的内容，之后的变化都不在里面——拿着它去取回，
/// 刚装好（还没有控制码）时每次都会领到一个新的，更换过控制码时又会把换掉的旧控制码取回来。
/// 只在内存里：配置文件写不进去时，这次运行里也不会丢
#[derive(Clone, Default)]
pub struct HostCode {
    saved: Arc<Mutex<Option<Option<Reclaim>>>>,
    /// 本机用户自定义的控制码（`None`：让服务器随机分配），注册时带上
    want: WantCode,
}

impl HostCode {
    /// 现在的控制码，`None`：还没有（让服务器分配一个）。第一次用时从配置文件读。不在创建时读：
    /// Windows 安装版的托盘也有一份但用不到，它解不开服务保存的密钥
    fn current(&self) -> Option<Reclaim> {
        *self.lock().get_or_insert_with(|| config::settings().code())
    }

    fn set(&self, code: Option<Reclaim>) {
        *self.lock() = Some(code);
    }

    /// 自定义控制码的存放处（本机用户在设置里改，系统服务里的被控端经命名管道收到）
    pub fn want(&self) -> WantCode {
        self.want.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Option<Reclaim>>> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct HostService {
    task: JoinHandle<()>,
    cmd: mpsc::UnboundedSender<HostCmd>,
    gate: Arc<DesktopGate>,
    /// 现在的控制码和取回它用的密钥（用来判断自定义控制码是不是已经是当前码）
    code: HostCode,
    /// 本机用户自定义的控制码（见 [`HostCode::want`]）
    want: WantCode,
    /// 被控端运行期间按"不自动睡眠"不让电脑空闲睡眠（macOS，见 [`power`]）
    _hosting: power::Hosting,
}

impl HostService {
    /// 启动被控端，状态写进 `hub` 的 [`AppStatus::host`](crate::status::AppStatus::host)。
    /// `code`：取回哪个控制码；同一个进程里停下再启动的被控端要用同一个 [`HostCode`]
    pub fn start(hub: StatusHub, code: HostCode) -> Self {
        clock::init();
        // 对方（控制端）共享了它的盘：挂成本机的盘符（见 mount::attach_reverse）
        airhand_link::host::on_remote_disk(crate::mount::attach_reverse);
        let lock_on_end = Some(ending::lock_on_end());
        // 不自动睡眠只有 macOS 有（菜单里只在知道现在的设置时显示）
        let prevent_sleep = cfg!(target_os = "macos").then(power::prevent_sleep);
        let remote_terminal = Some(terminal::allowed());
        // 总是使用虚拟显示器（Windows 才有虚拟显示器）；别的平台没有这一项，设置里不显示
        let always_virtual = cfg!(windows).then(virtual_display::always_virtual);
        // 使用虚拟声卡（同上，只有 Windows 有）
        let virtual_sound = cfg!(windows).then(|| crate::config::settings().virtual_sound);
        #[cfg(windows)]
        let usb_keyboard_mouse = Some(usb_keyboard_mouse());
        #[cfg(not(windows))]
        let usb_keyboard_mouse = None;
        #[cfg(windows)]
        let virtual_display_gpu =
            virtual_display::available().then(virtual_display::gpu::preference);
        #[cfg(not(windows))]
        let virtual_display_gpu = None;
        #[cfg(any(windows, target_os = "macos"))]
        let privacy_settings = Some(virtual_display::settings::current());
        #[cfg(not(any(windows, target_os = "macos")))]
        let privacy_settings = None;
        let software_threads = Some(crate::config::settings().software_threads);
        hub.send_if_modified(|s| {
            let changed = s.host.lock_on_end != lock_on_end
                || s.host.prevent_sleep != prevent_sleep
                || s.host.remote_terminal != remote_terminal
                || s.host.always_virtual != always_virtual
                || s.host.virtual_sound != virtual_sound
                || s.host.usb_keyboard_mouse != usb_keyboard_mouse
                || s.host.virtual_display_gpu != virtual_display_gpu
                || s.host.privacy_settings != privacy_settings
                || s.host.software_threads != software_threads;
            s.host.lock_on_end = lock_on_end;
            s.host.prevent_sleep = prevent_sleep;
            s.host.remote_terminal = remote_terminal;
            s.host.always_virtual = always_virtual;
            s.host.virtual_sound = virtual_sound;
            s.host.usb_keyboard_mouse = usb_keyboard_mouse;
            s.host.virtual_display_gpu = virtual_display_gpu;
            s.host.privacy_settings = privacy_settings;
            s.host.software_threads = software_threads;
            changed
        });
        let gate = DesktopGate::load(hub.clone());
        let want = code.want();
        let current = code.clone();
        let pairing = gate.pairing_code();
        let (cmd, rx) = mpsc::unbounded_channel();
        let task = tauri::async_runtime::spawn(run(hub, gate.clone(), code, pairing, rx));
        Self {
            task,
            cmd,
            gate,
            code: current,
            want,
            _hosting: power::hosting(),
        }
    }

    pub fn send(&self, c: HostCmd) {
        let _ = self.cmd.send(c);
    }

    /// 本机的身份、配对码、配对过的控制端（托盘菜单里换配对码、忘掉配对过的控制端）
    pub fn gate(&self) -> &Arc<DesktopGate> {
        &self.gate
    }

    /// 向被控端发命令的另一个入口（系统服务里的被控端经命名管道收到托盘的命令）
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn commands(&self) -> mpsc::UnboundedSender<HostCmd> {
        self.cmd.clone()
    }

    /// 设置自定义控制码（`None`：让服务器随机分配）：写进配置文件，并让被控端放弃旧控制码重新注册
    /// （旧控制码立即失效，配对过的控制端不用重新配对）。
    ///
    /// 想设的码已经是当前正在用的码时只保存下来，不重新注册：重新注册会先 `Release` 掉当前码，
    /// 服务器会把这个刚作废的码保留 7 天，再请求同一个码就只能拿到随机码。
    pub fn set_custom_code(&self, code: Option<u32>) {
        if let Err(e) = config::save_custom_code(code) {
            warn!("can't save the custom control code ({e:#}); it still applies to this run");
        }
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = code;
        let current = self.code.current().map(|c| c.code);
        if code.is_some() && code == current {
            info!(?code, "custom control code is already in use; keeping it");
            return;
        }
        let _ = self.cmd.send(HostCmd::NewCode);
    }

    /// 自定义控制码的存放处（系统服务里的被控端）
    pub fn want(&self) -> WantCode {
        self.want.clone()
    }
}

impl Drop for HostService {
    fn drop(&mut self) {
        // 中止任务会依次释放会话、QUIC 连接（自动向服务器发送关闭帧）
        self.task.abort();
        terminal::kill_all();
    }
}

async fn run(
    hub: StatusHub,
    gate: Arc<DesktopGate>,
    code: HostCode,
    pairing: tokio::sync::watch::Receiver<String>,
    mut cmds: mpsc::UnboundedReceiver<HostCmd>,
) {
    // 上次意外退出时虚拟显示器还启用着、防窥撤下的本机显示器还没放回来：先恢复，再接会话
    let _ = tokio::task::spawn_blocking(virtual_display::recover).await;
    let events = Arc::new(TrayStatus {
        hub,
        gate: gate.clone(),
        code: code.clone(),
    });
    let mut links = config::watch_link();
    let host_terms = terminal::host();
    let mut terminals = host_terms.subscribe();
    loop {
        let link = links.borrow_and_update().clone();
        {
            // 现在的控制码（第一次启动时是 config.toml 里保存的）：第一次连接就取回它
            let reclaim = code.current();
            // 换服务器时要把这一轮整个丢掉：命令经一个每轮新建的通道转过去
            let (tx, rx) = mpsc::unbounded_channel();
            let gate = gate.clone();
            let host = airhand_link::host::run(
                link,
                config::persistent(),
                reclaim,
                code.want(),
                pairing.clone(),
                events.clone(),
                move |inc| {
                    let gate = gate.clone();
                    async move {
                        let _ = session::run(inc, gate).await;
                    }
                },
                rx,
            );
            tokio::pin!(host);
            loop {
                tokio::select! {
                    // 不会结束（一直重连）
                    () = &mut host => break,
                    Ok(()) = terminals.changed() => {
                        let list = host_terms.list();
                        events.hub.send_if_modified(|s| {
                            if s.host.terminals == list {
                                return false;
                            }
                            s.host.terminals = list;
                            true
                        });
                    }
                    Some(cmd) = cmds.recv() => {
                        let _ = tx.send(cmd);
                    }
                    // 控制台里换了服务器设置（见 config::set_server）
                    Ok(()) = links.changed() => {
                        info!("the relay server settings changed, reconnecting the host");
                        break;
                    }
                }
            }
        }
        // 旧的连接和它上面的会话已经随着上面那一轮结束了：托盘里的控制码、正在控制本机的控制端都清掉，
        // 用新的设置重新连接（控制码照样先试着取回）
        events.offline();
    }
}

/// 被控端的状态写进托盘的 [`StatusHub`]，控制码记在 [`HostCode`] 里，并保存在 config.toml 里
struct TrayStatus {
    hub: StatusHub,
    gate: Arc<DesktopGate>,
    code: HostCode,
}

/// 保存控制码（找不到配置文件的位置时什么也不做）。写不进去只是下次启动时换一个控制码，不影响这次运行
async fn save_code(code: Option<Reclaim>) {
    let r = tokio::task::spawn_blocking(move || config::save_code(code)).await;
    if let Ok(Err(e)) = r {
        warn!("can't save the control code: {e:#}");
    }
}

impl HostEvents for TrayStatus {
    fn server(&self, state: ServerState) {
        self.hub.send_if_modified(|st| {
            let changed = st.host.server != state;
            st.host.server = state;
            changed
        });
    }

    async fn registered(&self, code: Reclaim, changed: bool) {
        // 先记下来再保存：保存的时候被控端被停下（任务在这里被中止）也不丢
        self.code.set(Some(code));
        if changed {
            save_code(Some(code)).await;
        }
        self.hub.send_modify(|s| s.host.code = Some(code.code));
    }

    async fn released(&self) {
        self.code.set(None);
        save_code(None).await;
    }

    fn ended(&self, session_id: u64) {
        self.hub
            .send_modify(|s| s.host.controllers.retain(|c| c.session_id != session_id));
    }

    fn offline(&self) {
        self.hub.send_modify(|s| {
            s.host.code = None;
            s.host.controllers.clear();
        });
    }

    fn kicked(&self, cmd: HostCmd) {
        // 包括已经断开的终端
        terminal::kill_all();
        // 更换控制码：配对码也换一个，配对过的控制端全部忘掉（被断开的人不能拿着旧的配对连回来）
        if cmd == HostCmd::NewCode {
            self.gate.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 服务器分配、换了密钥、放弃（更换控制码）都记进 [`HostCode`]：被控端停下再启动时取回的是现在的控制码，
    /// 不是进程启动时配置文件里的（测试里没有配置文件：一开始没有控制码）
    #[tokio::test]
    async fn restarted_host_reclaims_the_current_code() {
        let code = HostCode::default();
        assert_eq!(code.current(), None);
        let hub = crate::status::new_hub();
        let events = TrayStatus {
            hub: hub.clone(),
            gate: DesktopGate::load(hub.clone()),
            code: code.clone(),
        };
        // 托盘里只有一份，被控端每次启动拿的是它的克隆
        let next_start = code.clone();

        let first = Reclaim {
            code: 123_456,
            secret: [1; 16],
        };
        events.registered(first, true).await;
        assert_eq!(next_start.current(), Some(first));
        assert_eq!(hub.borrow().host.code, Some(123_456));

        // 断开所有控制端之后服务器换了密钥
        let rekeyed = Reclaim {
            secret: [2; 16],
            ..first
        };
        events.registered(rekeyed, true).await;
        assert_eq!(next_start.current(), Some(rekeyed));

        // 更换控制码：先放弃旧的（这时停下的话，再启动时领一个新的，不会取回旧的），再领到新的
        events.released().await;
        assert_eq!(next_start.current(), None);
        let second = Reclaim {
            code: 654_321,
            secret: [3; 16],
        };
        events.registered(second, true).await;
        assert_eq!(next_start.current(), Some(second));
    }
}
