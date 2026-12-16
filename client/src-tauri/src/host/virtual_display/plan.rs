//! 虚拟显示器下一步该做什么（纯逻辑，执行见 `super::manager`）。
//!
//! 每一轮看一眼现在的样子（[`Facts`]）和想要什么（[`Wants`]），只决定一步（[`Step`]）；执行完下一轮再看。
//! 中途发生了什么（显示器插拔、别的程序改了显示设置、启用之后虚拟显示器还没出来）都在下一轮按新的样子处理，
//! 不用记一长串计划、也不怕执行到一半被打断。
//!
//! * **防窥**：启用虚拟显示器 → 等它出来 → 只留它在桌面上（撤下本机的显示器）。之后本机又有显示器回到桌面上
//!   （有人重新插了显示器、Windows 按记着的设置放回去了）就再撤一次；
//! * **防窥结束**：先停用虚拟显示器（它是桌面上唯一的显示器，没了之后 Windows 自己就把本机的显示器放回去），
//!   再按 Windows 记着的设置恢复一遍；
//! * **补屏**：有会话、本机却没有显示器在桌面上（显示器关了电源，线上的热插拔信号也断了，Windows 就把它移走了；
//!   或者根本没接显示器）时启用虚拟显示器。本机的显示器回到桌面上一会儿之后停用。补着屏的时候接上了新的显示器
//!   （例如重新打开了显示器的电源）也停用一下，让 Windows 把它放回桌面；先等一会儿（Windows 可能自己就放回去了，
//!   它还在处理新显示器的时候停用常常失败）。放不回去（例如合着笔记本的盖子，接着但不能用）就过一会儿再补，
//!   直到接着的显示器又有变化才再试。停用失败了过一会儿再试（[`Plan::disable_failed`]：只试一次的话虚拟显示器
//!   就一直留着，接回来的显示器用不上）。最后一个会话结束后再留一会儿（等断线重连）；
//! * **无屏重连**（#191）：设备状态、Windows 显示设置和会话实际列出的显示器是三件事。即使查不到显示设置，
//!   仍可给持续无屏的会话启用设备。启用后一直没出屏才停用一次，下一轮按最新情况决定要不要重新启用；
//! * **拔掉的显示器还在桌面上**：拔掉最后一个显示器时 Windows 可能不改显示设置（实测：合着盖的笔记本拔掉 HDMI，
//!   NVIDIA），那条路径照样在桌面上，画面都在它上面、再也不动了（见 `super::topology::monitor`）。
//!   它不算本机的显示器在桌面上（连着 [`STALE_SETTLE`] 都是这样才算）：补屏。虚拟显示器出来时 Windows 实测会自己
//!   把拔掉的撤下桌面；没撤的话撤下来、只留虚拟显示器（[`Step::Prune`]）。插回去之后和上面一样
//!   （接上了新的显示器：停用一下虚拟显示器，让 Windows 把它放回桌面）。

use std::time::{Duration, Instant};

/// 一个显示器接口：显卡的 LUID 和接口编号
pub(super) type Target = (i64, u32);

/// 现在的样子
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Facts {
    /// 虚拟显示器的设备启用着
    pub enabled: bool,
    /// Windows 认出了虚拟显示器的显示器（启用之后要一会儿）
    pub virtual_connected: bool,
    /// 虚拟显示器在桌面上
    pub virtual_active: bool,
    /// 复用本轮 CCD 查询读回的实际宽、高和缩放，不参与拓扑决策。
    pub virtual_mode: Option<(u32, u32, u16)>,
    /// 虚拟显示器是本机桌面上的独立副屏，不是镜像
    pub extended: bool,
    /// 有本机的显示器在桌面上（接着的，见 `physical_stale`）
    pub physical_active: bool,
    /// 有拔掉了的本机显示器还在桌面上（见模块说明）
    pub physical_stale: bool,
    /// 接着的本机显示器（不管在不在桌面上），排好序的
    pub physical_connected: Vec<Target>,
}

/// 会话实际列出的 DXGI 输出。只用来补屏，不用来撤下本机显示器。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Capture {
    /// 正常有屏，或没有足够的新鲜证据。以 Windows 的显示设置为准。
    #[default]
    Other,
    /// 连续多次成功枚举，桌面上一个输出也没有。
    Empty,
    /// 唯一能采集到的输出是补屏的虚拟显示器。
    VirtualOnly,
}

/// 想要什么
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Wants {
    /// 防窥模式
    pub privacy: bool,
    /// 有会话要独立的扩展屏
    pub extend: bool,
    /// 有会话（或者最后一个会话刚结束不久）：要有显示器可看
    pub sessions: bool,
    /// 总是使用虚拟显示器：桌面上只留它，没有会话也留着（见模块说明的"总是使用"）
    pub always: bool,
    /// 只有活跃的普通桌面会话才能报告，不包括等重连的时间。
    pub capture: Capture,
}

/// 下一步
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// 什么也不用做
    Idle,
    /// 等虚拟显示器出来
    Wait,
    /// 启用虚拟显示器
    Enable,
    /// 驱动已经报告了虚拟显示器，但没有活动路径：尝试把它接到空桌面上
    Attach,
    /// 停用虚拟显示器
    Disable,
    /// 只留虚拟显示器在桌面上（防窥）
    Isolate,
    /// 保留本机的显示器，给虚拟显示器单独的桌面坐标
    Extend,
    /// 按 Windows 记着的设置恢复本机的显示器（防窥结束）
    Restore,
    /// 补着屏：把拔掉了、还在桌面上的本机显示器撤下来，只留虚拟显示器（见模块说明）
    Prune,
    /// 启用或停用虚拟显示器刚失败了：等一会儿再试
    Backoff,
}

/// 本机的显示器回到桌面上这么久之后才停用补屏的虚拟显示器（Windows 一个一个放回去，别刚放回一个就停）
pub(super) const SETTLE: Duration = Duration::from_secs(2);
/// 补着屏时接上了新的显示器：停用虚拟显示器之后等这么久，Windows 还没把它放回桌面就再补屏
pub(super) const PROBE: Duration = Duration::from_secs(8);
/// 撤下拔掉的显示器没成（或者 Windows 又把它放回去了）：过这么久再试
pub(super) const PRUNE_RETRY: Duration = Duration::from_secs(5);
/// 桌面上的本机显示器看起来拔掉了这么久才算（插拔的那一下设备节点可能一闪而过：别为它把好好的显示器撤下来）
pub(super) const STALE_SETTLE: Duration = Duration::from_secs(2);
/// 停用虚拟显示器失败了：过这么久再试。显示器刚插上、Windows 还在处理时停用会失败（实测：等了 5 秒，
/// `ERROR_INVALID_DATA`），只试一次的话补屏的虚拟显示器就一直留着，接回来的显示器用不上
pub(super) const RETRY: Duration = Duration::from_secs(2);
/// 补屏启用失败时不要每轮都重新探测 GPU、调用 SetupAPI。
const ENABLE_RETRY: Duration = Duration::from_secs(3);
/// 给 Windows 时间挂载显示器，也给会话开头的 15 秒等待留出重试的时间。
const FILL_WAIT: Duration = Duration::from_secs(8);
/// 同一台机器上所有会话共用这个间隔，重连不能触发连续的设备重启。
const RESTART_GAP: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Plan {
    /// 撤下了本机的显示器（防窥），还没恢复。由执行的一方在撤下 / 恢复成功之后设置
    pub isolated: bool,
    /// 已在有本机屏的桌面申请过扩展。Windows 若自动套用“仅虚拟显示器”，要撤回这次启用
    extending: bool,
    /// 为了补屏启用的：那时接着哪些本机显示器
    headless: Option<Vec<Target>>,
    /// 让新接上的显示器回到桌面上：这之前不补屏
    probing: Option<Instant>,
    /// 本机的显示器回到桌面上的时刻
    physical_since: Option<Instant>,
    /// 上次为补屏改显示拓扑的时刻（撤下拔掉的显示器，或把虚拟屏接到空桌面）
    pruned_at: Option<Instant>,
    /// 桌面上的本机显示器看起来都拔掉了（`physical_stale`、没有 `physical_active`）的时刻
    stale_since: Option<Instant>,
    /// 补着屏时接上了新的显示器的时刻（等 [`SETTLE`] 再停用虚拟显示器：Windows 可能自己就把它放回桌面了）
    plugged_since: Option<Instant>,
    /// 为了让新接上的显示器回到桌面而停用时，`headless` 原来记着的（停用失败的话放回去，见 [`Plan::disable_failed`]）
    probe_seen: Option<Vec<Target>>,
    /// 停用失败了：这之前不再试
    retry_at: Option<Instant>,
    enable_retry_at: Option<Instant>,
    /// 补屏设备启用着、桌面却一直是空的。从发现无屏开始算，而不是从上次启用算。
    missing_since: Option<Instant>,
    restart_at: Option<Instant>,
}

impl Plan {
    /// `isolated`：上次撤下了本机的显示器、还没恢复（进程意外退出过，见 `super::device::was_isolated`）
    pub fn new(isolated: bool) -> Self {
        Self {
            isolated,
            ..Self::default()
        }
    }

    /// 上一步的停用失败了（由执行的一方告诉这里）：过 [`RETRY`] 再试。为了让新接上的显示器回到桌面才停用的话，
    /// 它接着算新接上的
    pub fn disable_failed(&mut self, now: Instant) {
        self.retry_at = Some(now + RETRY);
        if self.probing.take().is_some() {
            self.headless = self.probe_seen.take();
        }
    }

    /// 停用虚拟显示器（刚失败过的话先等着）
    pub(super) fn disable(&self, now: Instant) -> Step {
        if self.retry_at.is_some_and(|t| now < t) {
            Step::Backoff
        } else {
            Step::Disable
        }
    }

    /// 总是使用虚拟显示器（设置里开着）：启用着、Windows 认出来了、桌面上只有它，就一直不动
    fn always(&mut self, f: &Facts) -> Step {
        self.headless = None;
        self.probing = None;
        self.plugged_since = None;
        if !f.enabled {
            self.retry_at = None;
            self.isolated = false;
            return Step::Enable;
        }
        if !f.virtual_connected {
            return Step::Wait;
        }
        if !f.virtual_active || f.physical_active {
            self.isolated = true;
            return Step::Isolate;
        }
        if f.physical_stale {
            return Step::Idle;
        }
        Step::Idle
    }

    pub fn step(&mut self, wants: Wants, f: &Facts, now: Instant) -> Step {
        // 设置里"总是使用虚拟显示器"：开着就一直留着（不管有没有会话）
        if wants.always && !wants.privacy {
            return self.always(f);
        }
        if f.enabled {
            self.enable_retry_at = None;
        }
        // CCD 还列着本机屏、DXGI 却持续无屏：允许补一块，但绝不据此撤下任何物理路径。
        // 补上后若 DXGI 仍然只看得到它，也不能因为同一条残留路径马上又停用。
        let fill = wants.sessions && !wants.privacy && !wants.extend && !self.isolated;
        let empty = fill && wants.capture == Capture::Empty;
        let only_virtual =
            fill && f.enabled && f.virtual_active && wants.capture == Capture::VirtualOnly;
        let physical = f.physical_active && !empty && !only_virtual;
        let missing = empty && f.enabled && !f.virtual_active;
        if !missing {
            self.missing_since = None;
        }
        if f.physical_stale && !f.physical_active {
            let since = *self.stale_since.get_or_insert(now);
            // 刚看到拔掉：等它稳定下来（防窥、撤下过本机显示器的照常处理）
            if !wants.privacy
                && !self.isolated
                && now.saturating_duration_since(since) < STALE_SETTLE
            {
                return Step::Idle;
            }
        } else {
            self.stale_since = None;
        }
        if physical || (!f.enabled && f.physical_active) {
            self.physical_since.get_or_insert(now);
        } else {
            self.physical_since = None;
        }
        if !f.physical_stale && !missing {
            self.pruned_at = None;
        }
        if wants.privacy {
            self.extending = false;
            self.headless = None;
            self.probing = None;
            if !f.enabled {
                return Step::Enable;
            }
            if !f.virtual_connected {
                return Step::Wait;
            }
            if !self.isolated || !f.virtual_active || f.physical_active {
                return Step::Isolate;
            }
            return Step::Idle;
        }
        if !f.enabled {
            self.extending = false;
            self.retry_at = None;
            self.plugged_since = None;
            self.probe_seen = None;
        }
        if self.isolated {
            return if f.enabled {
                self.disable(now)
            } else {
                Step::Restore
            };
        }
        // 先结束防窥并恢复本机显示器，不能把防窥用的唯一显示器当成扩展屏。
        // 没有本机屏时照常补屏；只有补屏不算扩展成功，会话自己有超时。
        if wants.extend && f.physical_active {
            self.extending = true;
            self.headless = None;
            self.probing = None;
            return if !f.enabled {
                Step::Enable
            } else if !f.virtual_connected {
                Step::Wait
            } else if !f.extended {
                Step::Extend
            } else {
                Step::Idle
            };
        }
        if self.extending && !f.physical_active && !f.physical_connected.is_empty() {
            // 虚拟屏出来后原来的显示器都被 Windows 撤下了（并没拔线）。停用一次让它恢复。
            return self.disable(now);
        }
        if !f.enabled {
            if let Some(until) = self.probing {
                if now < until && !physical {
                    return Step::Idle;
                }
                self.probing = None;
            }
            if wants.sessions && !physical {
                // 恢复过程中刚接上本机屏时，DXGI 的空列表可能比这次 CCD 查询旧。先等它追上。
                if f.physical_active
                    && self
                        .physical_since
                        .is_some_and(|t| now.saturating_duration_since(t) < SETTLE)
                {
                    return Step::Idle;
                }
                self.headless = Some(f.physical_connected.clone());
                return self.enable_fill(now);
            }
            self.headless = None;
            return Step::Idle;
        }
        // 启用着（补屏，或者进程启动之前就启用着）
        if !wants.sessions {
            return self.disable(now);
        }
        if physical {
            let since = self.physical_since.unwrap_or(now);
            return if now.saturating_duration_since(since) >= SETTLE {
                self.disable(now)
            } else {
                Step::Idle
            };
        }
        if f.physical_stale && !f.physical_active && f.virtual_connected {
            let due = self
                .pruned_at
                .is_none_or(|t| now.saturating_duration_since(t) >= PRUNE_RETRY);
            if due {
                self.pruned_at = Some(now);
                return Step::Prune;
            }
        }
        match &self.headless {
            Some(seen) if f.physical_connected.iter().any(|t| !seen.contains(t)) => {
                // 接上了新的显示器：等一会儿（Windows 可能自己就把它放回桌面了，它还在处理的时候停用也常常失败），
                // 再停用虚拟显示器，让 Windows 把它放回桌面
                let since = *self.plugged_since.get_or_insert(now);
                if now.saturating_duration_since(since) < SETTLE {
                    return Step::Idle;
                }
                let step = self.disable(now);
                if step == Step::Disable {
                    self.probing = Some(now + PROBE);
                    self.probe_seen = self.headless.take();
                }
                return step;
            }
            Some(_) => {
                self.plugged_since = None;
            }
            None => {
                self.headless = Some(f.physical_connected.clone());
            }
        }
        if missing {
            let step = self.wait_for_fill(now);
            // Windows 可能记着“断开此显示器”。能看到虚拟输出时，先尝试接上它，不急着重启驱动。
            if step == Step::Wait
                && f.virtual_connected
                && !f.physical_active
                && !f.physical_stale
                && self.pruned_at.is_none()
            {
                self.pruned_at = Some(now);
                return Step::Attach;
            }
            step
        } else {
            Step::Idle
        }
    }

    fn always(&mut self, f: &Facts) -> Step {
        self.headless = None;
        self.probing = None;
        self.plugged_since = None;
        if !f.enabled {
            self.retry_at = None;
            self.isolated = false;
            return Step::Enable;
        }
        if !f.virtual_connected {
            return Step::Wait;
        }
        if !f.virtual_active || f.physical_active {
            self.isolated = true;
            return Step::Isolate;
        }
        if f.physical_stale {
            return Step::Idle;
        }
        Step::Idle
    }

    pub(super) fn can_resize_fill(&self, wants: Wants, f: &Facts) -> bool {
        !self.isolated
            && !wants.privacy
            && !wants.extend
            && wants.sessions
            && f.enabled
            && f.virtual_active
            && !f.physical_active
            && !f.physical_stale
            && f.physical_connected.is_empty()
    }

    /// SetupAPI 即使返回成功，下一轮也可能仍是 Code 22。看到设备真的启用了才取消退避。
    pub fn fill_attempted(&mut self, now: Instant) {
        self.enable_retry_at = Some(now + ENABLE_RETRY);
    }

    fn enable_fill(&self, now: Instant) -> Step {
        if self.enable_retry_at.is_some_and(|t| now < t) {
            Step::Backoff
        } else {
            Step::Enable
        }
    }

    fn wait_for_fill(&mut self, now: Instant) -> Step {
        let since = *self.missing_since.get_or_insert(now);
        if now.saturating_duration_since(since) < FILL_WAIT
            || self.restart_at.is_some_and(|t| now < t)
        {
            return Step::Wait;
        }
        let step = self.disable(now);
        if step == Step::Disable {
            self.restart_at = Some(now + RESTART_GAP);
            self.missing_since = None;
        }
        step
    }

    /// CCD 查询失败不等于桌面是空的。只有设备状态已知、会话确实无屏时才补屏。
    /// 没有拓扑不能做隔离、扩展或撤屏；也不能打断给新接上的本机屏预留的探测时间。
    pub fn without_topology(&mut self, wants: Wants, enabled: bool, now: Instant) -> Option<Step> {
        if enabled {
            self.enable_retry_at = None;
        }
        if self.isolated || wants.privacy || wants.extend {
            self.missing_since = None;
            return None;
        }
        if !wants.sessions || wants.capture != Capture::Empty {
            self.missing_since = None;
            return (enabled && !wants.sessions).then(|| self.disable(now));
        }
        if enabled {
            return Some(self.wait_for_fill(now));
        }
        self.missing_since = None;
        if self.probing.is_some_and(|until| now < until) {
            return None;
        }
        // 不能把未知的已连接屏幕当成零块，否则查询恢复时会误判成新插入。
        self.headless = None;
        self.extending = false;
        self.probing = None;
        self.pruned_at = None;
        Some(self.enable_fill(now))
    }

    pub fn step(&mut self, wants: Wants, f: &Facts, now: Instant) -> Step {
        if f.enabled {
            self.enable_retry_at = None;
        }
        // CCD 还列着本机屏、DXGI 却持续无屏：允许补一块，但绝不据此撤下任何物理路径。
        // 补上后若 DXGI 仍然只看得到它，也不能因为同一条残留路径马上又停用。
        let fill = wants.sessions && !wants.privacy && !wants.extend && !self.isolated;
        let empty = fill && wants.capture == Capture::Empty;
        let only_virtual =
            fill && f.enabled && f.virtual_active && wants.capture == Capture::VirtualOnly;
        let physical = f.physical_active && !empty && !only_virtual;
        let missing = empty && f.enabled && !f.virtual_active;
        if !missing {
            self.missing_since = None;
        }
        if f.physical_stale && !f.physical_active {
            let since = *self.stale_since.get_or_insert(now);
            // 刚看到拔掉：等它稳定下来（防窥、撤下过本机显示器的照常处理）
            if !wants.privacy
                && !self.isolated
                && now.saturating_duration_since(since) < STALE_SETTLE
            {
                return Step::Idle;
            }
        } else {
            self.stale_since = None;
        }
        if physical || (!f.enabled && f.physical_active) {
            self.physical_since.get_or_insert(now);
        } else {
            self.physical_since = None;
        }
        if !f.physical_stale && !missing {
            self.pruned_at = None;
        }
        if wants.privacy {
            self.extending = false;
            self.headless = None;
            self.probing = None;
            if !f.enabled {
                return Step::Enable;
            }
            if !f.virtual_connected {
                return Step::Wait;
            }
            if !self.isolated || !f.virtual_active || f.physical_active {
                return Step::Isolate;
            }
            return Step::Idle;
        }
        if !f.enabled {
            self.extending = false;
            self.retry_at = None;
            self.plugged_since = None;
            self.probe_seen = None;
        }
        if self.isolated {
            return if f.enabled {
                self.disable(now)
            } else {
                Step::Restore
            };
        }
        // 先结束防窥并恢复本机显示器，不能把防窥用的唯一显示器当成扩展屏。
        // 没有本机屏时照常补屏；只有补屏不算扩展成功，会话自己有超时。
        if wants.extend && f.physical_active {
            self.extending = true;
            self.headless = None;
            self.probing = None;
            return if !f.enabled {
                Step::Enable
            } else if !f.virtual_connected {
                Step::Wait
            } else if !f.extended {
                Step::Extend
            } else {
                Step::Idle
            };
        }
        if self.extending && !f.physical_active && !f.physical_connected.is_empty() {
            // 虚拟屏出来后原来的显示器都被 Windows 撤下了（并没拔线）。停用一次让它恢复。
            return self.disable(now);
        }
        if !f.enabled {
            if let Some(until) = self.probing {
                if now < until && !physical {
                    return Step::Idle;
                }
                self.probing = None;
            }
            if wants.sessions && !physical {
                // 恢复过程中刚接上本机屏时，DXGI 的空列表可能比这次 CCD 查询旧。先等它追上。
                if f.physical_active
                    && self
                        .physical_since
                        .is_some_and(|t| now.saturating_duration_since(t) < SETTLE)
                {
                    return Step::Idle;
                }
                self.headless = Some(f.physical_connected.clone());
                return self.enable_fill(now);
            }
            self.headless = None;
            return Step::Idle;
        }
        // 启用着（补屏，或者进程启动之前就启用着）
        if !wants.sessions {
            return self.disable(now);
        }
        if physical {
            let since = self.physical_since.unwrap_or(now);
            return if now.saturating_duration_since(since) >= SETTLE {
                self.disable(now)
            } else {
                Step::Idle
            };
        }
        if f.physical_stale && !f.physical_active && f.virtual_connected {
            let due = self
                .pruned_at
                .is_none_or(|t| now.saturating_duration_since(t) >= PRUNE_RETRY);
            if due {
                self.pruned_at = Some(now);
                return Step::Prune;
            }
        }
        match &self.headless {
            Some(seen) if f.physical_connected.iter().any(|t| !seen.contains(t)) => {
                // 接上了新的显示器：等一会儿（Windows 可能自己就把它放回桌面了，它还在处理的时候停用也常常失败），
                // 再停用虚拟显示器，让 Windows 把它放回桌面
                let since = *self.plugged_since.get_or_insert(now);
                if now.saturating_duration_since(since) < SETTLE {
                    return Step::Idle;
                }
                let step = self.disable(now);
                if step == Step::Disable {
                    self.probing = Some(now + PROBE);
                    self.probe_seen = self.headless.take();
                }
                return step;
            }
            Some(_) => {
                self.plugged_since = None;
            }
            None => {
                self.headless = Some(f.physical_connected.clone());
            }
        }
        if missing {
            let step = self.wait_for_fill(now);
            // Windows 可能记着“断开此显示器”。能看到虚拟输出时，先尝试接上它，不急着重启驱动。
            if step == Step::Wait
                && f.virtual_connected
                && !f.physical_active
                && !f.physical_stale
                && self.pruned_at.is_none()
            {
                self.pruned_at = Some(now);
                return Step::Attach;
            }
            step
        } else {
            Step::Idle
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_size_must_never_restart_an_isolated_or_shared_topology() {
        let wants = Wants {
            sessions: true,
            ..Wants::default()
        };
        let mut facts = Facts {
            enabled: true,
            virtual_active: true,
            ..Facts::default()
        };
        let plan = Plan::default();
        assert!(plan.can_resize_fill(wants, &facts));
        assert!(!plan.can_resize_fill(
            Wants {
                privacy: true,
                ..wants
            },
            &facts
        ));
        assert!(!plan.can_resize_fill(
            Wants {
                extend: true,
                ..wants
            },
            &facts
        ));
        assert!(!Plan::new(true).can_resize_fill(wants, &facts));
        facts.physical_connected.push((1, 1));
        assert!(!plan.can_resize_fill(wants, &facts));
        facts.physical_connected.clear();
        facts.physical_stale = true;
        assert!(!plan.can_resize_fill(wants, &facts));
    }

    const MONITOR: Target = (1, 7);

    fn facts(enabled: bool, virtual_active: bool, physical_active: bool) -> Facts {
        Facts {
            enabled,
            virtual_connected: enabled,
            virtual_active,
            virtual_mode: None,
            extended: virtual_active && physical_active,
            physical_active,
            physical_stale: false,
            physical_connected: if physical_active {
                vec![MONITOR]
            } else {
                vec![]
            },
        }
    }

    const ALWAYS: Wants = Wants {
        privacy: false,
        extend: false,
        sessions: false,
        always: true,
        capture: Capture::Other,
    };

    const SESSION: Wants = Wants {
        privacy: false,
        extend: false,
        sessions: true,
        always: false,
        capture: Capture::Other,
    };
    const PRIVACY: Wants = Wants {
        privacy: true,
        always: false,
        ..SESSION
    };
    const NOBODY: Wants = Wants {
        sessions: false,
        always: false,
        ..SESSION
    };
    const EMPTY: Wants = Wants {
        capture: Capture::Empty,
        ..SESSION
    };

    #[test]
    fn reconnect_with_no_topology_uses_the_device_state() {
        let mut p = Plan::default();
        let t = Instant::now();
        let off = Facts::default();
        let on = facts(true, true, false);
        assert_eq!(p.step(SESSION, &off, t), Step::Enable);
        assert_eq!(p.step(SESSION, &on, t), Step::Idle);
        assert_eq!(p.step(NOBODY, &on, t), Step::Disable);
        let t = t + Duration::from_secs(13 * 60);
        // Code 22，CCD 一直失败。只有会话也确认持续无屏才启用，不能因为一次查询失败就改桌面。
        assert_eq!(p.without_topology(SESSION, false, t), None);
        assert_eq!(p.without_topology(EMPTY, false, t), Some(Step::Enable));
        p.fill_attempted(t);
        assert_eq!(p.without_topology(EMPTY, false, t), Some(Step::Backoff));
        assert_eq!(p.step(EMPTY, &off, t), Step::Backoff);
        let t = t + ENABLE_RETRY;
        assert_eq!(p.without_topology(EMPTY, false, t), Some(Step::Enable));
        assert_eq!(p.without_topology(EMPTY, true, t), Some(Step::Wait));
        // CCD 恢复，原本就接着的本机屏不算新插入，不能打断刚补上的画面。
        let on = Facts {
            physical_connected: vec![MONITOR],
            ..on
        };
        assert_eq!(p.step(SESSION, &on, t), Step::Idle);
        assert_eq!(p.step(SESSION, &on, t + SETTLE), Step::Idle);
        assert_eq!(p.without_topology(SESSION, true, t + FILL_WAIT), None);
        assert_eq!(
            p.without_topology(NOBODY, true, t + FILL_WAIT),
            Some(Step::Disable)
        );
    }

    #[test]
    fn inactive_fill_attaches_before_restarting_and_rechecks_demand() {
        let mut p = Plan::default();
        let t = Instant::now();
        let off = Facts::default();
        let pending = Facts {
            enabled: true,
            ..Facts::default()
        };
        let connected = facts(true, false, false);
        assert_eq!(p.step(EMPTY, &off, t), Step::Enable);
        assert_eq!(p.step(EMPTY, &pending, t), Step::Wait);
        assert_eq!(p.step(EMPTY, &connected, t), Step::Attach);
        assert_eq!(p.step(EMPTY, &connected, t + SETTLE), Step::Wait);
        // 接上来过一次，后来又没了：从再次无屏开始算，不沿用第一次启用的时刻。
        assert_eq!(
            p.step(EMPTY, &facts(true, true, false), t + SETTLE),
            Step::Idle
        );
        let t = t + FILL_WAIT;
        assert_eq!(p.step(EMPTY, &pending, t), Step::Wait);
        let t = t + FILL_WAIT;
        assert_eq!(p.step(EMPTY, &pending, t), Step::Disable);
        assert_eq!(p.step(NOBODY, &off, t), Step::Idle);
        assert_eq!(p.step(SESSION, &facts(false, false, true), t), Step::Idle);
        assert_eq!(p.step(EMPTY, &off, t), Step::Enable);
        // CCD 继续报错、刚发生重连都不能绕开设备级的冷却时间。
        assert_eq!(p.without_topology(EMPTY, true, t), Some(Step::Wait));
        assert_eq!(p.step(EMPTY, &pending, t + FILL_WAIT), Step::Wait);
        assert_eq!(
            p.without_topology(EMPTY, true, t + RESTART_GAP),
            Some(Step::Disable)
        );
    }

    #[test]
    fn a_stale_active_path_cannot_remove_the_only_capturable_display() {
        let mut p = Plan::default();
        let t = Instant::now();
        let local = facts(false, false, true);
        let both = facts(true, true, true);
        assert_eq!(p.step(SESSION, &local, t), Step::Idle);
        assert_eq!(p.step(EMPTY, &local, t), Step::Idle);
        let t = t + SETTLE;
        assert_eq!(p.step(EMPTY, &local, t), Step::Enable);
        let only_virtual = Wants {
            capture: Capture::VirtualOnly,
            ..SESSION
        };
        assert_eq!(p.step(only_virtual, &both, t), Step::Idle);
        let t = t + FILL_WAIT;
        assert_eq!(p.step(only_virtual, &both, t), Step::Idle);
        assert_eq!(p.step(SESSION, &both, t), Step::Idle);
        assert_eq!(p.step(SESSION, &both, t + SETTLE), Step::Disable);
    }

    #[test]
    fn no_fill_recovery_during_privacy_extension_or_hotplug_probe() {
        let t = Instant::now();
        for wants in [
            Wants {
                privacy: true,
                ..EMPTY
            },
            Wants {
                extend: true,
                ..EMPTY
            },
        ] {
            let mut p = Plan::default();
            assert_eq!(p.without_topology(wants, false, t), None);
            assert_eq!(p.without_topology(wants, true, t + FILL_WAIT), None);
        }
        assert_eq!(Plan::new(true).without_topology(EMPTY, false, t), None);
        let mut p = Plan::default();
        let plugged = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        assert_eq!(p.step(SESSION, &Facts::default(), t), Step::Enable);
        assert_eq!(p.step(SESSION, &plugged, t), Step::Idle);
        let t = t + SETTLE;
        assert_eq!(p.step(SESSION, &plugged, t), Step::Disable);
        assert_eq!(p.without_topology(EMPTY, false, t), None);
        assert_eq!(
            p.without_topology(EMPTY, false, t + PROBE),
            Some(Step::Enable)
        );
    }

    /// 总是使用虚拟显示器：没有会话也启用，桌面上有本机的显示器就撤下来
    #[test]
    fn always_keeps_the_virtual_display() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(p.step(ALWAYS, &facts(false, false, true), t0), Step::Enable);
        assert_eq!(p.step(ALWAYS, &facts(true, false, true), t0), Step::Wait);
        assert_eq!(p.step(ALWAYS, &facts(true, true, true), t0), Step::Isolate);
        assert_eq!(p.step(ALWAYS, &facts(true, true, false), t0), Step::Idle);
    }

    #[test]
    fn extension_keeps_local_displays_and_yields_to_privacy() {
        let mut p = Plan::default();
        let now = Instant::now();
        let extend = Wants {
            extend: true,
            ..SESSION
        };
        assert_eq!(
            p.step(extend, &facts(false, false, true), now),
            Step::Enable
        );
        let mut f = facts(true, false, true);
        f.virtual_connected = false;
        assert_eq!(p.step(extend, &f, now), Step::Wait);
        f.virtual_connected = true;
        assert_eq!(p.step(extend, &f, now), Step::Extend);
        f.virtual_active = true; // 还在镜像
        assert_eq!(p.step(extend, &f, now), Step::Extend);
        f.extended = true;
        assert_eq!(p.step(extend, &f, now + SETTLE), Step::Idle);
        assert_eq!(p.step(SESSION, &f, now + SETTLE), Step::Disable);
        assert_eq!(
            p.step(
                Wants {
                    privacy: true,
                    ..extend
                },
                &f,
                now
            ),
            Step::Isolate
        );
        p.isolated = true;
        assert_eq!(
            p.step(extend, &facts(true, true, false), now),
            Step::Disable
        );
        assert_eq!(
            p.step(extend, &facts(false, false, true), now),
            Step::Restore
        );
    }

    #[test]
    fn extension_rolls_back_if_windows_disconnects_the_primary() {
        let now = Instant::now();
        let mut p = Plan::default();
        let extend = Wants {
            extend: true,
            ..SESSION
        };
        assert_eq!(
            p.step(extend, &facts(false, false, true), now),
            Step::Enable
        );
        let only_virtual = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        assert_eq!(p.step(extend, &only_virtual, now), Step::Disable);
        assert_eq!(p.step(SESSION, &facts(false, false, true), now), Step::Idle);
    }

    /// 显示器开着：什么也不做；关了电源（从桌面上没了）：补一个，开回来一会儿之后停用
    #[test]
    fn fills_in_while_the_monitor_is_off() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(p.step(SESSION, &facts(false, false, true), t0), Step::Idle);
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Enable
        );
        // 启用了，还没出来；出来了
        let waiting = Facts {
            enabled: true,
            ..Facts::default()
        };
        assert_eq!(p.step(SESSION, &waiting, t0), Step::Idle);
        assert_eq!(p.step(SESSION, &facts(true, true, false), t0), Step::Idle);
        // 显示器开回来了，Windows 把它放回了桌面
        assert_eq!(p.step(SESSION, &facts(true, true, true), t0), Step::Idle);
        assert_eq!(
            p.step(SESSION, &facts(true, true, true), t0 + SETTLE),
            Step::Disable
        );
        assert_eq!(
            p.step(SESSION, &facts(false, false, true), t0 + SETTLE),
            Step::Idle
        );
        // 没有会话了：不补屏；补着的停用
        assert_eq!(p.step(NOBODY, &facts(false, false, false), t0), Step::Idle);
        assert_eq!(p.step(NOBODY, &facts(true, true, false), t0), Step::Disable);
    }

    /// 补着屏时接上了显示器、Windows 却没把它放回桌面（例如它的设置是"只在 2 上显示"，或者合着盖子）：
    /// 停用一下让它试试，放不回去就过一会儿再补，同一组显示器不再反复试
    #[test]
    fn a_new_monitor_gets_one_try() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Enable
        );
        assert_eq!(p.step(SESSION, &facts(true, true, false), t0), Step::Idle);
        let plugged = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        // 先等一会儿：Windows 可能自己就把它放回桌面了
        assert_eq!(p.step(SESSION, &plugged, t0), Step::Idle);
        let t1 = t0 + SETTLE;
        assert_eq!(p.step(SESSION, &plugged, t1), Step::Disable);
        let disabled = Facts {
            physical_connected: vec![MONITOR],
            ..facts(false, false, false)
        };
        assert_eq!(p.step(SESSION, &disabled, t1), Step::Idle);
        assert_eq!(p.step(SESSION, &disabled, t1 + PROBE), Step::Enable);
        let enabled = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        assert_eq!(p.step(SESSION, &enabled, t1 + PROBE), Step::Idle);
        // 显示器拔掉了：不用试
        assert_eq!(
            p.step(SESSION, &facts(true, true, false), t1 + PROBE),
            Step::Idle
        );
    }

    /// 停用失败了（显示器刚插上、Windows 还在处理）：过一会儿再试，接回来的显示器还算新接上的，不会就此一直补着屏；
    /// 本机的显示器回到桌面之后要停用时失败了也一样
    #[test]
    fn a_failed_disable_is_retried() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Enable
        );
        assert_eq!(p.step(SESSION, &facts(true, true, false), t0), Step::Idle);
        let plugged = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        assert_eq!(p.step(SESSION, &plugged, t0), Step::Idle);
        let t1 = t0 + SETTLE;
        assert_eq!(p.step(SESSION, &plugged, t1), Step::Disable);
        p.disable_failed(t1);
        assert_eq!(p.step(SESSION, &plugged, t1), Step::Backoff);
        // 不用再等它稳定下来
        assert_eq!(p.step(SESSION, &plugged, t1 + RETRY), Step::Disable);
        p.disable_failed(t1 + RETRY);
        // Windows 自己把它放回了桌面：照常停用，刚失败过就先等着
        let back = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, true)
        };
        let t2 = t1 + RETRY;
        assert_eq!(p.step(SESSION, &back, t2), Step::Idle);
        assert_eq!(p.step(SESSION, &back, t2 + SETTLE), Step::Disable);
        p.disable_failed(t2 + SETTLE);
        assert_eq!(p.step(SESSION, &back, t2 + SETTLE), Step::Backoff);
        assert_eq!(p.step(SESSION, &back, t2 + SETTLE + RETRY), Step::Disable);
        // 停用了：之后接上的显示器照常
        let off = Facts {
            physical_connected: vec![MONITOR],
            ..facts(false, false, true)
        };
        assert_eq!(p.step(SESSION, &off, t2 + SETTLE + RETRY), Step::Idle);
    }

    /// 防窥：启用、等它出来、只留它；本机的显示器又回到桌面上就再撤；结束时先停用再恢复
    #[test]
    fn privacy_isolates_and_restores() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(
            p.step(PRIVACY, &facts(false, false, true), t0),
            Step::Enable
        );
        let waiting = Facts {
            enabled: true,
            virtual_connected: false,
            ..facts(true, false, true)
        };
        assert_eq!(p.step(PRIVACY, &waiting, t0), Step::Wait);
        // Windows 把它扩展到了桌面上（本机的也还在）
        assert_eq!(p.step(PRIVACY, &facts(true, true, true), t0), Step::Isolate);
        p.isolated = true;
        assert_eq!(p.step(PRIVACY, &facts(true, true, false), t0), Step::Idle);
        // 有人插拔了显示器，Windows 把它放回了桌面
        assert_eq!(p.step(PRIVACY, &facts(true, true, true), t0), Step::Isolate);
        // 结束：先停用，再恢复
        assert_eq!(p.step(NOBODY, &facts(true, true, false), t0), Step::Disable);
        assert_eq!(
            p.step(NOBODY, &facts(false, false, true), t0),
            Step::Restore
        );
        p.isolated = false;
        assert_eq!(p.step(NOBODY, &facts(false, false, true), t0), Step::Idle);
    }

    /// 拔掉了最后一个显示器，Windows 却没把它撤下桌面（路径还在、画面不再动）：补屏，虚拟显示器出来之后把拔掉的撤下来；
    /// 撤不下来过一会儿再试；插回去之后停用虚拟显示器，让 Windows 把它放回桌面
    #[test]
    fn an_unplugged_monitor_left_on_the_desktop() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        let unplugged = |enabled: bool, virtual_active: bool| Facts {
            physical_stale: true,
            ..facts(enabled, virtual_active, false)
        };
        // 刚拔掉：先等一下，一直是拔掉的才补屏
        assert_eq!(p.step(SESSION, &unplugged(false, false), t0), Step::Idle);
        let t1 = t0 + STALE_SETTLE;
        assert_eq!(p.step(SESSION, &unplugged(false, false), t1), Step::Enable);
        // 启用了，还没出来：等
        let waiting = Facts {
            enabled: true,
            physical_stale: true,
            ..Facts::default()
        };
        assert_eq!(p.step(SESSION, &waiting, t1), Step::Idle);
        // 出来了（Windows 把它扩展到了拔掉的那个旁边）：撤下拔掉的
        assert_eq!(p.step(SESSION, &unplugged(true, true), t1), Step::Prune);
        // 没撤下来：过一会儿再试
        assert_eq!(p.step(SESSION, &unplugged(true, true), t1), Step::Idle);
        assert_eq!(
            p.step(SESSION, &unplugged(true, true), t1 + PRUNE_RETRY),
            Step::Prune
        );
        // 撤下来了：只剩虚拟显示器
        assert_eq!(p.step(SESSION, &facts(true, true, false), t1), Step::Idle);
        // 插回去了，Windows 没把它放回桌面：等一会儿，停用一下让它试试
        let plugged = Facts {
            physical_connected: vec![MONITOR],
            ..facts(true, true, false)
        };
        assert_eq!(p.step(SESSION, &plugged, t1), Step::Idle);
        assert_eq!(p.step(SESSION, &plugged, t1 + SETTLE), Step::Disable);
        // 只是一闪而过：不补屏
        let mut p = Plan::default();
        assert_eq!(p.step(SESSION, &unplugged(false, false), t0), Step::Idle);
        assert_eq!(p.step(SESSION, &facts(false, false, true), t0), Step::Idle);
        assert_eq!(p.step(SESSION, &unplugged(false, false), t1), Step::Idle);
        // 没有会话了：不撤
        let mut p = Plan::default();
        assert_eq!(p.step(NOBODY, &unplugged(true, true), t1), Step::Idle);
        assert_eq!(
            p.step(NOBODY, &unplugged(true, true), t1 + STALE_SETTLE),
            Step::Disable
        );
    }

    /// 补着屏的时候打开防窥：不用再启用，直接只留它
    #[test]
    fn privacy_while_filling_in() {
        let mut p = Plan::default();
        let t0 = Instant::now();
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Enable
        );
        assert_eq!(
            p.step(PRIVACY, &facts(true, true, false), t0),
            Step::Isolate
        );
        p.isolated = true;
        assert_eq!(p.step(PRIVACY, &facts(true, true, false), t0), Step::Idle);
        // 关掉防窥：显示器还关着、会话还在，恢复之后又会补屏
        assert_eq!(
            p.step(SESSION, &facts(true, true, false), t0),
            Step::Disable
        );
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Restore
        );
        p.isolated = false;
        assert_eq!(
            p.step(SESSION, &facts(false, false, false), t0),
            Step::Enable
        );
    }
}
