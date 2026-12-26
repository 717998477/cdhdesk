//! 管理虚拟显示器的线程（Windows）：每一轮看一眼现在的样子，按 [`Plan`] 走一步（见 `super::plan`）。
//!
//! 有会话的时候第一个会话加入时启动，进程退出时（[`super::shutdown`]）恢复原样再结束。改显示设置、启用停用设备
//! 都要几百毫秒到几秒，放在自己的线程上，不挡会话的任务；改完了告诉会话（`Hub::displays`），
//! 会话马上重新列出显示器，不等定时检查。

use std::time::{Duration, Instant};

use airhand_proto::session::{
    VirtualDisplaySettings as Settings, VirtualDisplayState as State,
    VirtualDisplayStatus as Status, VirtualLayoutStatus, VirtualMonitor,
};
use tracing::{info, warn};

use super::block::Blocker;
use super::plan::{Capture, Plan, Step, Wants};
use super::{
    ExtensionLayout, ExtensionResolution, HUB, Mode, device, displays_changed as bump, fail, gpu,
    saver, topology,
};
use crate::host::{capture, desktop, dpi_aware};

/// 有事的时候多久看一次（启用之后等它出来、改完设置之后看结果）
const BUSY: Duration = Duration::from_millis(500);
/// 有会话的时候多久看一次（发现显示器关了电源）
const WATCH: Duration = Duration::from_secs(1);
/// 没事的时候多久看一次（有会话加入、开关防窥都会马上叫醒它）
const IDLE: Duration = Duration::from_secs(30);
/// 启用之后这么久虚拟显示器还没出来，防窥就算失败
const APPEAR: Duration = Duration::from_secs(15);
/// 查不到显示设置时，先这么多次每 [`BUSY`] 再看一次，之后每 5 秒
const LOOK_TRIES: u32 = 10;
/// 连着这么多轮都要"只留虚拟显示器"（改不成，或者改完了又被放回去），防窥就算失败
const MAX_FAILURES: u32 = 4;

pub(super) fn spawn() -> bool {
    if let Err(e) = std::thread::Builder::new()
        .name("airhand-virtual-display".into())
        .spawn(run)
    {
        warn!("can't start the virtual display manager: {e}");
        return false;
    }
    true
}

fn note(msg: impl AsRef<str>) {
    airhand_link::trace::line("vdd", msg);
}

fn run() {
    info!("virtual display manager started");
    // 26.x 驱动在 Win10 会因为 INF 主版本号被 dxgkrnl 拒绝启动：先修版本号；如果设备
    // 已经启用着（旧版本留下），停用一次，让下一轮按新版本重新启动。
    if device::ensure_compat() && device::enabled().is_ok_and(|on| on) {
        if let Err(e) = device::set_enabled(false) {
            warn!("can't restart the patched virtual display: {e:#}");
        }
    }
    note(format!(
        "manager start: usable={} layout={} version={:?} was_isolated={} enabled={:?} gpu_pref={:?}",
        device::usable(),
        device::supports_layout(),
        device::version(),
        device::was_isolated(),
        device::enabled(),
        if gpu::preference().is_empty() {
            "(auto)".to_owned()
        } else {
            gpu::preference()
        }
    ));
    let mut plan = Plan::new(device::was_isolated());
    let mut blocker: Option<Blocker> = None;
    let mut enabled_at: Option<Instant> = None;
    // 为了换自定义分辨率而停用设备的时刻；停用后必须重新启用，不能被残留伪屏卡死。
    let mut rebuilding_at: Option<Instant> = None;
    let mut failures = 0u32;
    // 连着几次查不到显示设置了
    let mut look_failures = 0u32;
    // 最近看到的本机主显示器的分辨率：虚拟显示器用一样的
    let mut mode = Mode::default();
    let mut primary_scale = None;
    // 这次启用之后已经把虚拟显示器换成了 `mode`
    let mut mode_set = false;
    // 驱动只在启用时读配置。快速换分辨率重连时，上一块虚拟屏可能还没撤掉。
    let mut configured: Option<device::Profile> = None;
    let mut layout_wait = None;
    let mut had_local = false;
    // 只在状态变化时写 stream.log，避免每秒刷屏；布局错误每次不同都记下来。
    let mut last_state = String::new();
    let mut last_layout_error = String::new();
    loop {
        let now = Instant::now();
        let (
            wants,
            stopping,
            layout,
            placement_pending,
            screen,
            usable,
            live,
            settings,
            applied,
            manual,
        ) = {
            let mut w = HUB.wants.lock().unwrap();
            if !w.privacy(now)
                && w.controls
                    .layout
                    .as_ref()
                    .is_some_and(|s| s.monitors.is_empty())
            {
                w.controls.layout = None;
                bump();
            }
            let manual = w.controls.layout.clone();
            // 总是使用虚拟显示器时也要保留手动布局请求的屏幕数量（第一块算主虚拟屏）。
            let extra = manual
                .as_ref()
                .filter(|s| !s.monitors.is_empty() && s.state != State::Failed)
                .map_or(0, |s| s.monitors.len().saturating_sub(1));
            let wants = Wants {
                privacy: w.privacy(now) && !w.active_saver,
                extend: w.extending(),
                layout: manual
                    .as_ref()
                    .is_some_and(|s| !s.monitors.is_empty() && s.state != State::Failed),
                sessions: w.sessions(now),
                always: w.always,
                capture: w.capture(now),
                extra,
            };
            let settings = w.controls.settings(wants.extend);
            let applied = w.controls.result.is_some_and(|(ext, result)| {
                ext == wants.extend
                    && result.settings == settings
                    && result.state != State::Applying
            });
            (
                wants,
                w.stopping,
                w.extension_layout,
                w.placement_pending,
                w.wants_saver(now),
                w.usable,
                // 只剩观看者或普通桌面正等重连时，保留已有布局，不继续建屏。
                if manual.is_some() {
                    !w.controls.desktops.is_empty()
                } else {
                    !w.sessions.is_empty()
                },
                settings,
                applied,
                manual,
            )
        };
        // 要退出了：什么都不要了，恢复原样
        let mut wants = if stopping { Wants::default() } else { wants };
        let requested = manual.as_ref().filter(|_| wants.layout);
        let monitors = requested.map_or(&[][..], |s| s.monitors.as_slice());
        if requested.is_none() || !live {
            layout_wait = None;
        }
        if !wants.privacy || !usable {
            blocker = None;
        }
        // 上一次隔离还没恢复完时先恢复。屏保自带消息循环，期间既不要求驱动也不执行任何 VDD 操作。
        if screen && (!usable || !plan.isolated) {
            let result = dpi_aware(saver::run);
            let mut w = HUB.wants.lock().unwrap();
            w.on = false;
            w.screen_only = false;
            if let Err(e) = result
                && w.wants_saver(Instant::now())
            {
                super::failed(&mut w, capture::wire_detail(&e));
            } else {
                super::publish(&w);
            }
            continue;
        }
        if !usable {
            if stopping {
                break;
            }
            wait(IDLE);
            continue;
        }
        if wants.privacy && blocker.is_none() {
            match Blocker::start() {
                Ok(b) => blocker = Some(b),
                Err(e) => {
                    fail(capture::wire_detail(&e));
                    continue;
                }
            }
        }
        if blocker.as_ref().is_some_and(|b| !b.running()) {
            fail("the local input hooks stopped".into());
            continue;
        }
        desktop::follow();
        // Code 22 是设备状态，不依赖 CCD。无屏时即使 QueryDisplayConfig 一直失败也可以重新启用。
        let state = device::enabled();
        let enabled = state.as_ref().ok().copied();
        // 断线重连只保留已有的补屏。恢复过程中最后一个会话走了就不用再启用。
        if !live && enabled == Some(false) {
            wants.sessions = false;
            wants.layout = false;
        }
        let facts = match state.and_then(topology::facts) {
            Ok(f) => {
                look_failures = 0;
                Some(f)
            }
            Err(e) => {
                look_failures += 1;
                if look_failures == 1 || look_failures.is_multiple_of(LOOK_TRIES) {
                    warn!(?enabled, capture = ?wants.capture, "can't look at the displays: {e:#}");
                }
                // 设备没了（例如刚在卸载时删掉了）：不再管了，下一个会话加入时重新看能不能用
                if enabled.is_none() && !device::usable() {
                    let mut w = HUB.wants.lock().unwrap();
                    w.set_usable(false);
                    super::publish(&w);
                    continue;
                }
                None
            }
        };
        // 查询显示设置、探测 GPU 都可能耗时。不能凭过期的无屏报告去改设备。
        if wants.capture == Capture::Empty && !still_empty() {
            continue;
        }
        if let Some(request) = requested
            && live
            && (request.state == State::Applying
                || facts
                    .as_ref()
                    .is_none_or(|f| !f.enabled || !f.virtual_connected))
            && layout_timed_out(&mut layout_wait, now)
        {
            note(format!(
                "layout wait timeout: monitors={} facts={}",
                request.monitors.len(),
                facts.as_ref().map_or_else(|| "none".into(), describe_facts)
            ));
            finish_layout(request, State::Failed, vec![]);
            continue;
        }
        // 重建虚拟屏没有完成前，即使会话报告了 GDI/远程伪桌面、CCD 还残留物理路径，
        // 甚至 CCD 查询失败，也要在设备确实停用后按退避节奏重新启用，避免永久黑屏。
        if rebuilding_at.is_some() && (!live || wants.privacy || wants.extend) {
            rebuilding_at = None;
        }
        let rebuild_now = enabled == Some(false)
            && live
            && rebuilding_at
                .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_secs(1));
        let mut step = if rebuild_now {
            plan.rebuild_enable(now)
        } else if let Some(f) = &facts {
            plan.step(wants, f, now)
        } else if let Some(step) = enabled.and_then(|on| plan.without_topology(wants, on, now)) {
            step
        } else {
            if stopping {
                break;
            }
            // 插拔时常常查不到（拔掉 HDMI 时见过 ERROR_GEN_FAILURE）。先很快再看，一直查不到就慢下来。
            wait(if look_failures < LOOK_TRIES {
                BUSY
            } else {
                Duration::from_secs(5)
            });
            continue;
        };
        {
            let state_desc = format!(
                "want(prepare always={} layout={} privacy={} extend={} extra={}) enabled={:?} {} monitors={} request={:?} plan_isolated={} step={:?} rebuilding={}",
                wants.always,
                wants.layout,
                wants.privacy,
                wants.extend,
                wants.extra,
                enabled,
                facts
                    .as_ref()
                    .map_or_else(|| "facts=none".into(), describe_facts),
                monitors.len(),
                requested.map(|r| r.state),
                plan.isolated,
                step,
                rebuilding_at.is_some(),
            );
            if state_desc != last_state {
                note(format!("state: {state_desc}"));
                last_state = state_desc;
            }
        }
        let physical = facts.as_ref().is_some_and(|f| f.physical_active);
        if physical
            && !plan.isolated
            && !(wants.privacy && enabled == Some(true) && configured.is_some())
            && let Some((m, scale)) = topology::primary_mode()
        {
            mode = m;
            primary_scale = scale;
        }
        // 只有独立扩展屏通过握手指定宽高。普通桌面的选择不会开启防窥或改变本机分辨率。
        let size = layout.map(|l| l.size);
        let target = if let Some(first) = monitors.first() {
            Mode {
                width: first.settings.width,
                height: first.settings.height,
                hz: super::VIRTUAL_HZ,
            }
        } else if wants.extend && physical {
            size.map_or_else(
                || Mode {
                    hz: super::VIRTUAL_HZ,
                    ..Mode::default()
                },
                |s| Mode {
                    width: s.width,
                    height: s.height,
                    hz: super::VIRTUAL_HZ,
                },
            )
        } else if settings.width != 0 {
            Mode {
                width: settings.width,
                height: settings.height,
                hz: super::VIRTUAL_HZ,
            }
        } else {
            Mode {
                hz: super::VIRTUAL_HZ,
                ..mode
            }
        };
        let reload = wants.extend
            && size.is_some()
            && physical
            && enabled == Some(true)
            && !plan.isolated
            && configured.as_ref().map(|p| p.mode) != Some(target);
        // 不把手动创建的屏当成临时补屏。撤销布局或变更驱动输出数量时只重建一次；
        // 隔离期间已有的输出只允许原地调整，绝不在这里停用设备。
        let change = layout_change(
            configured.as_ref(),
            monitors,
            plan.isolated || wants.privacy,
        );
        let rebuild = enabled == Some(true)
            && (live || requested.is_none())
            && change == LayoutChange::Restart;
        if rebuild {
            step = plan.disable(now);
        }
        if reload && !rebuild {
            // 只对已经独立的扩展屏原地切换，失败时仍可按新尺寸重建设备。
            if step == Step::Idle
                && facts.as_ref().is_some_and(|f| f.extended)
                && let Some(old) = configured.as_mut()
                && old.mode.width == target.height
                && old.mode.height == target.width
                && topology::apply_mode(target).is_ok()
            {
                old.mode = target;
                mode_set = false;
                bump();
                continue;
            }
            step = plan.disable(now);
        }
        if step == Step::Idle
            && live
            && let Some(request) = requested
        {
            // 总是使用虚拟显示器时，本机显示器重新回到桌面或虚拟输出数量不对，
            // 都要重放一次布局（布局本身会把本机屏撤下并激活全部虚拟屏）。
            let apply = !mode_set
                || request.state == State::Applying
                || (wants.always
                    && facts.as_ref().is_some_and(|f| {
                        f.physical_active || f.virtual_active_count != monitors.len()
                    }));
            if change == LayoutChange::Defer {
                finish_layout(request, State::Deferred, vec![]);
                mode_set = true;
                layout_wait = None;
            } else {
                if apply && !layout_is_current(&manual) {
                    continue;
                }
                // Windows 有时为新的显示器组合记着“仅虚拟屏”。不能将其当成扩展成功。
                let lost_local = had_local
                    && !plan.isolated
                    && !wants.always
                    && !physical
                    && facts
                        .as_ref()
                        .is_some_and(|f| !f.physical_connected.is_empty());
                let result = if lost_local && apply {
                    Err(anyhow::anyhow!(
                        "local display disappeared while adding virtual displays"
                    ))
                } else {
                    topology::sync_layout(
                        request,
                        apply,
                        plan.isolated || wants.always,
                        primary_scale,
                    )
                };
                match result {
                    Ok(actual) => {
                        note(format!(
                            "layout ok: apply={apply} isolated={} monitors={} actual={:?}",
                            plan.isolated || wants.always,
                            request.monitors.len(),
                            actual
                                .iter()
                                .map(|d| (d.state, d.width, d.height))
                                .collect::<Vec<_>>()
                        ));
                        last_layout_error.clear();
                        layout_wait = None;
                        let state = if actual.iter().any(|d| d.state == State::ScaleFailed) {
                            State::ScaleFailed
                        } else {
                            State::Ready
                        };
                        finish_layout(request, state, actual);
                        mode_set = true;
                    }
                    Err(e) => {
                        let text = format!("{e:#}");
                        if last_layout_error != text {
                            note(format!(
                                "layout error: apply={apply} isolated={} monitors={:?} facts={} error={text}",
                                plan.isolated || wants.always,
                                request
                                    .monitors
                                    .iter()
                                    .map(|m| (m.settings.width, m.settings.height))
                                    .collect::<Vec<_>>(),
                                facts.as_ref().map_or_else(|| "none".into(), describe_facts),
                            ));
                            last_layout_error = text;
                        }
                        if layout_timed_out(&mut layout_wait, now) {
                            note(format!("layout failed after timeout: {e:#}"));
                            warn!("can't configure virtual displays: {e:#}");
                            finish_layout(request, State::Failed, vec![]);
                        } else {
                            // Windows 逐个报告输出；拓扑变化后也可能需要重新拆开镜像。
                            mode_set = false;
                        }
                    }
                }
            }
        }
        if step == Step::Idle
            && live
            && manual.is_none()
            && mode_set
            && applied
            && let Some(actual) = facts.as_ref().and_then(|f| f.virtual_mode)
            && HUB.wants.lock().unwrap().controls.observe(actual)
        {
            bump();
        }
        if step == Step::Idle
            && live
            && manual.is_none()
            && (!mode_set || !applied)
            && let Some(f) = &facts
            && f.virtual_active
            && (!physical || f.extended)
        {
            let changed = topology::apply_mode(target);
            let unregistered = settings.width != 0
                && !configured.as_ref().is_some_and(|base| {
                    device::modes(base.mode, base.primary)
                        .any(|size| size == (target.width, target.height))
                });
            // 驱动只在启用时读模式表。无屏补屏可为新尺寸重建一次；隔离时
            // 绝不能这样做（Windows 会恢复物理屏）。新模式留给下一次启用。
            if changed.is_err()
                && unregistered
                && plan.can_resize_fill(wants, f)
                && topology::current_mode().is_ok()
                && may_rebuild(settings)
            {
                step = plan.disable(now);
                rebuilding_at = Some(now);
            } else {
                let state = if let Err(e) = changed {
                    info!("can't change virtual display resolution: {e:#}");
                    if unregistered && plan.isolated {
                        State::Deferred
                    } else {
                        State::Failed
                    }
                } else {
                    State::Ready
                };
                let result = scale_and_read(settings, primary_scale, state);
                let mut w = HUB.wants.lock().unwrap();
                if w.controls.layout.is_none()
                    && settings == w.controls.settings(wants.extend)
                    && wants.extend == w.extending()
                {
                    w.controls.result = Some((wants.extend, result));
                    mode_set = true;
                    bump();
                }
            }
        }
        if step == Step::Idle
            && wants.extend
            && physical
            && placement_pending
            && let Some(layout) = layout
        {
            match topology::position_extension(layout) {
                Ok(()) => HUB.wants.lock().unwrap().placed(layout),
                Err(e) => warn!("can't position the extended display: {e:#}"),
            }
        }
        let mut busy = true;
        match step {
            Step::Idle => {
                busy = false;
                failures = 0;
            }
            Step::Wait => {
                // 不是这里启用的（进程启动之前就启用着）：从现在算起
                let since = *enabled_at.get_or_insert(now);
                if wants.privacy && now.duration_since(since) > APPEAR {
                    // 看得出是没出来，还是出来了没认出来（#50）
                    info!("displays: {}", topology::describe());
                    fail("the virtual display didn't show up".into());
                }
            }
            Step::Enable => {
                let gpu = gpu::render_gpu().unwrap_or_else(|e| {
                    warn!(
                        "can't select the virtual display GPU ({e:#}), using the driver's default"
                    );
                    gpu::DEFAULT.to_owned()
                });
                if wants.capture == Capture::Empty && !still_empty() {
                    continue;
                }
                info!(?target, gpu, capture = ?wants.capture, ?facts, "enabling the virtual display");
                let profile = device::Profile {
                    mode: target,
                    primary: Some(mode),
                    layout: monitors.to_vec(),
                };
                note(format!(
                    "enable: gpu={gpu:?} target={target:?} primary={mode:?} count={} monitors={:?}",
                    profile.layout.len().max(1),
                    monitors
                        .iter()
                        .map(|m| (m.settings.width, m.settings.height))
                        .collect::<Vec<_>>(),
                ));
                // 不能用上次的文件启用设备：其中可能是另一组输出。
                if !layout_is_current(&manual) {
                    continue;
                }
                let result =
                    device::write_settings(&profile, &gpu).and_then(|_| device::set_enabled(true));
                if !wants.privacy && !wants.extend {
                    plan.fill_attempted(Instant::now());
                }
                match result {
                    Ok(()) => {
                        note("enable: ok");
                        enabled_at = Some(Instant::now());
                        configured = Some(profile);
                        had_local = physical;
                        rebuilding_at = None;
                        mode_set = false;
                        bump();
                    }
                    Err(e) => {
                        note(format!("enable: failed: {e:#}"));
                        warn!("{e:#}");
                        if let Some(request) = requested {
                            note(format!(
                                "layout failed at enable: monitors={}",
                                request.monitors.len()
                            ));
                            finish_layout(request, State::Failed, vec![]);
                        }
                        if wants.privacy {
                            fail(crate::host::capture::wire_detail(&e));
                        } else if wants.extend {
                            super::fail_extension();
                        }
                    }
                }
            }
            Step::Disable => {
                if !stopping {
                    let w = HUB.wants.lock().unwrap();
                    if (w.privacy(Instant::now()) && !w.active_saver) || w.controls.layout != manual
                    {
                        continue;
                    }
                }
                if wants.extend && !reload && !rebuild {
                    // 本机屏已不在桌面，交回补屏逻辑，避免扩展反复启用设备
                    super::fail_extension();
                }
                info!(capture = ?wants.capture, ?facts, "disabling the virtual display");
                match device::set_enabled(false) {
                    Ok(()) => {
                        note("disable: ok");
                        enabled_at = None;
                        mode_set = false;
                        configured = None;
                        HUB.wants.lock().unwrap().controls.result = None;
                        bump();
                    }
                    Err(e) => {
                        note(format!("disable: failed: {e:#}"));
                        warn!("{e:#}, trying again in a moment");
                        plan.disable_failed(Instant::now());
                    }
                }
            }
            // 启用或停用刚失败过：等着再试（退出时也等停用）
            Step::Backoff => {}
            Step::Extend => {
                // Windows 可能记着“复制”或“断开此显示器”，不能只看驱动是否已启用
                match topology::extend(layout.unwrap_or(ExtensionLayout {
                    size: ExtensionResolution {
                        width: target.width,
                        height: target.height,
                    },
                    position: Default::default(),
                })) {
                    Ok(()) => {
                        mode_set = false;
                        bump();
                    }
                    Err(e) => warn!("can't extend the desktop: {e:#}"),
                }
            }
            Step::Isolate => {
                info!("privacy mode: only the virtual display stays on the desktop");
                // 先记下来：改到一半进程没了，下次启动按它恢复
                device::set_isolated(true);
                // 连着好几次都没改成（报错，或者改完了 Windows 又把本机的显示器放回了桌面）：算失败
                failures += 1;
                let r = topology::isolate();
                match &r {
                    Ok(()) => {
                        note(format!(
                            "isolate: ok monitors={} facts={}",
                            monitors.len(),
                            facts.as_ref().map_or_else(|| "none".into(), describe_facts)
                        ));
                        plan.isolated = true;
                        mode_set = false;
                        bump();
                    }
                    Err(e) => {
                        note(format!("isolate: failed: {e:#}"));
                        warn!("{e:#}");
                    }
                }
                // 改成了的这一次先不算：下一轮看它留没留住
                let give_up = match &r {
                    Err(_) => failures >= MAX_FAILURES,
                    Ok(()) => failures > MAX_FAILURES,
                };
                if give_up {
                    info!("displays: {}", topology::describe());
                    fail(match r {
                        Err(e) => crate::host::capture::wire_detail(&e),
                        Ok(()) => "Windows keeps putting the local displays back".into(),
                    });
                }
            }
            Step::Attach | Step::Prune => {
                // 不记进注册表（不是防窥）：进程意外退出之后停用虚拟显示器就够了，Windows 记着的设置没动过
                let result = if step == Step::Attach {
                    info!("attaching the virtual display to the empty desktop");
                    topology::attach()
                } else {
                    info!(
                        "the local display was unplugged but is still on the desktop, leaving only the virtual display"
                    );
                    topology::isolate()
                };
                match result {
                    Ok(()) => {
                        mode_set = false;
                        bump();
                    }
                    Err(e) => warn!("{e:#}"),
                }
            }
            Step::Restore => {
                info!("restoring the local displays");
                if let Err(e) = topology::restore() {
                    // 没关系：停用虚拟显示器的时候 Windows 已经把本机的显示器放回去了
                    info!("{e:#}");
                }
                plan.isolated = false;
                device::set_isolated(false);
                bump();
            }
        }
        // 只留着虚拟显示器、本机的显示器都撤下了，才算开着
        {
            let mut w = HUB.wants.lock().unwrap();
            if enabled == Some(false) && w.controls.result.take().is_some() {
                mode_set = false;
                bump();
            }
            let on = plan.isolated && step == Step::Idle && w.privacy(now) && !w.active_saver;
            if w.on != on {
                w.on = on;
                if on {
                    info!("privacy mode is on");
                }
            }
            super::publish(&w);
            if stopping && step == Step::Idle {
                break;
            }
        }
        let period = if busy {
            BUSY
        } else if wants.privacy || wants.sessions || enabled == Some(true) {
            WATCH
        } else {
            IDLE
        };
        wait(period);
    }
    drop(blocker);
    let mut w = HUB.wants.lock().unwrap();
    w.running = false;
    w.on = false;
    w.set_usable(device::usable());
    super::publish(&w);
    HUB.wake.notify_all();
    info!("virtual display manager stopped");
}

fn describe_facts(f: &super::plan::Facts) -> String {
    format!(
        "facts(enabled={} vconn={} vcount={} vact={} vactive_n={} phys={} phys_n={} stale={} ext={})",
        f.enabled,
        f.virtual_connected,
        f.virtual_connected_count,
        f.virtual_active,
        f.virtual_active_count,
        f.physical_active,
        f.physical_connected.len(),
        f.physical_stale,
        f.extended,
    )
}

fn may_rebuild(settings: Settings) -> bool {
    let w = HUB.wants.lock().unwrap();
    !w.stopping
        && !w.privacy(Instant::now())
        && !w.extending()
        && w.controls.desktops.len() == 1
        && w.controls.layout.is_none()
        && w.controls.desktop == settings
}

#[derive(Debug, PartialEq, Eq)]
enum LayoutChange {
    InPlace,
    Restart,
    Defer,
}

/// 驱动输出和活动路径不同：隔离期间可少用几路，不能为了增屏或增加模式而停用驱动。
fn layout_change(
    profile: Option<&device::Profile>,
    monitors: &[VirtualMonitor],
    protected: bool,
) -> LayoutChange {
    let supports = profile.is_some_and(|p| p.supports(monitors));
    if protected {
        return if monitors.is_empty() || supports {
            LayoutChange::InPlace
        } else {
            LayoutChange::Defer
        };
    }
    let restart = if monitors.is_empty() {
        profile.is_some_and(|p| !p.layout.is_empty())
    } else {
        !supports || profile.is_some_and(|p| p.layout.len().max(1) != monitors.len())
    };
    if restart {
        LayoutChange::Restart
    } else {
        LayoutChange::InPlace
    }
}

fn layout_timed_out(since: &mut Option<Instant>, now: Instant) -> bool {
    now.saturating_duration_since(*since.get_or_insert(now)) >= APPEAR
}

fn layout_is_current(layout: &Option<VirtualLayoutStatus>) -> bool {
    let w = HUB.wants.lock().unwrap();
    !w.stopping && &w.controls.layout == layout && !w.wants_saver(Instant::now())
}

fn finish_layout(request: &VirtualLayoutStatus, state: State, actual: Vec<Status>) {
    if (request.state, &request.actual) == (state, &actual) {
        return;
    }
    let mut w = HUB.wants.lock().unwrap();
    // 不能把耗时的 CCD 操作结果写到刚换过的请求上。
    if let Some(status) = &mut w.controls.layout
        && status == request
    {
        status.state = state;
        status.actual = actual;
        bump();
    }
}

/// 即使 Windows 不支持逐屏 DPI 也不能让防窥失败。实际百分比与请求分开报告，
/// 主屏倍率超过该分辨率允许的最大值时跟随到最近一档，手选超范围则提示。
fn scale_and_read(settings: Settings, primary: Option<u16>, mut state: State) -> Status {
    let scale = match settings.scale {
        0 => primary,
        1 => None,
        percent => Some(percent),
    };
    let first = topology::apply_scale(scale, settings.scale == 0);
    let mut applied = first.is_ok();
    if let Err(e) = &first {
        // 部分显卡（尤其虚拟显示器/AMD）不支持逐屏 DPI 的未公开接口。跟随主屏/推荐值失败时
        // 退回推荐值，仍不行就保留当前缩放并正常显示，不把“应用分辨率”整体判成失败；
        // 只有用户手选百分比时才提示 Windows 没能应用这个缩放。
        info!("can't change virtual display scale: {e:#}");
        if settings.scale == 0 {
            applied = topology::apply_scale(None, false).is_ok();
        }
        if !applied {
            info!("virtual display keeps its current Windows scale");
            if state == State::Ready && settings.scale > 1 {
                state = State::ScaleFailed;
            }
        }
    }
    let (width, height, actual) = topology::current_mode().unwrap_or_default();
    if width == 0 {
        state = State::Failed;
    } else if state == State::Ready
        && settings.scale > 1
        && matches!(actual, Some(actual) if Some(actual) != scale)
    {
        state = State::ScaleFailed;
    }
    Status {
        settings,
        state,
        width,
        height,
        scale: actual.unwrap_or_default(),
    }
}

fn still_empty() -> bool {
    HUB.wants.lock().unwrap().capture(Instant::now()) == Capture::Empty
}

/// 等 `period`，有人叫醒（会话加入、离开，开关防窥，要退出了）就提前回来
pub(super) fn wait(period: Duration) {
    let mut w = HUB.wants.lock().unwrap();
    if w.stopping {
        // 要退出了：只差恢复原样那几步，不等太久（出了错也不空转）
        drop(w);
        std::thread::sleep(Duration::from_millis(200));
        return;
    }
    if !w.poked {
        w = HUB
            .wake
            .wait_timeout_while(w, period, |w| !w.poked && !w.stopping)
            .unwrap()
            .0;
    }
    w.poked = false;
}

/// 进程启动时、卸载时：上次没恢复的恢复掉（停用虚拟显示器；撤下过本机的显示器的话按 Windows 记着的设置恢复）
pub(super) fn recover() {
    desktop::follow();
    match device::enabled() {
        Ok(true) => {
            info!("the virtual display was left enabled, disabling it");
            if let Err(e) = device::set_enabled(false) {
                warn!("{e:#}");
            }
        }
        Ok(false) => {}
        Err(e) => warn!("{e:#}"),
    }
    if device::was_isolated() {
        info!("the local displays were left off by privacy mode, restoring them");
        if let Err(e) = topology::restore() {
            warn!("{e:#}");
        }
        device::set_isolated(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_restart_for_unsupported_layouts_outside_isolation() {
        use LayoutChange::*;
        let monitor = |width, height| VirtualMonitor {
            settings: Settings {
                width,
                height,
                ..Default::default()
            },
            position: Default::default(),
        };
        let a = monitor(1920, 1080);
        let b = monitor(1220, 2450);
        let profile = device::Profile {
            mode: Mode::default(),
            primary: None,
            layout: vec![a, b],
        };
        let change = |monitors: &[VirtualMonitor], isolated| {
            layout_change(Some(&profile), monitors, isolated)
        };
        assert_eq!(change(&[a, monitor(2450, 1220)], false), InPlace);
        assert_eq!(change(&[a], false), Restart);
        assert_eq!(change(&[a], true), InPlace);
        assert_eq!(change(&[], false), Restart);
        assert_eq!(change(&[], true), InPlace);
        for monitors in [&[a, b, a][..], &[a, monitor(1234, 567)]] {
            assert_eq!(change(monitors, false), Restart);
            assert_eq!(change(monitors, true), Defer);
            assert_eq!(layout_change(None, monitors, true), Defer);
        }
    }
}
