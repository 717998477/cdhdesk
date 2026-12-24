//! 显示设置（Windows 的 CCD：`QueryDisplayConfig` / `SetDisplayConfig`）：哪些显示器是虚拟的、哪些在桌面上，
//! 只留虚拟显示器（防窥），按 Windows 记着的设置恢复。
//!
//! * 认虚拟显示器先看显卡：多数电脑上虚拟显示器的"显卡"就是 Airhand 建的那个设备，它的设备路径里有设备的实例 ID
//!   （`\\?\ROOT#AIRHANDVIRTUALDISPLAY#0000#{...}`）。有的电脑上看显卡认不出来（#50：核显停用、内屏接在 NVIDIA 上
//!   的笔记本，虚拟显示器和内屏列在同一块显卡下），再一个个输出看显示器：显示器的设备节点挂在报告它的显卡下面，
//!   虚拟显示器的就挂在 Airhand 建的设备下面（见 [`monitor`]）；
//! * 改设置一律不存进 Windows 的显示设置数据库（不带 `SDC_SAVE_TO_DATABASE`）：Windows 按"接着哪些显示器"记着
//!   各自的设置，存进去的话，下次接着同样的显示器时它自己就会套用"本机的显示器不在桌面上"——开机就黑屏。
//!   恢复时用的正是这个数据库（`SDC_USE_DATABASE_CURRENT`）；
//! * 要在控制台会话、当前的输入桌面上调用（调用的线程先 `desktop::follow`）。

mod dpi;

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_NO_SUCH_DEVNODE, CR_SUCCESS,
};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID, POINTL};
use windows::Win32::Graphics::Gdi::{
    CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_MODE_IDX_INVALID, DM_DISPLAYFREQUENCY,
    DM_PELSHEIGHT, DM_PELSWIDTH,
};
use windows::core::HSTRING;

use super::device::INSTANCE;
use super::layout::Bounds;
use super::plan::{Facts, Target};
use super::{ExtensionLayout, Mode};

struct Config {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

fn query(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Config> {
    // 两次调用之间显示器可能变了。一直不稳定时把错误交回管理线程，别卡在这里错过补屏或退出。
    for _ in 0..3 {
        let (mut np, mut nm) = (0u32, 0u32);
        unsafe { GetDisplayConfigBufferSizes(flags, &mut np, &mut nm) }
            .ok()
            .context("GetDisplayConfigBufferSizes")?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let r = unsafe {
            QueryDisplayConfig(
                flags,
                &mut np,
                paths.as_mut_ptr(),
                &mut nm,
                modes.as_mut_ptr(),
                None,
            )
        };
        if r == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        r.ok().context("QueryDisplayConfig")?;
        paths.truncate(np as usize);
        modes.truncate(nm as usize);
        return Ok(Config { paths, modes });
    }
    anyhow::bail!("QueryDisplayConfig repeatedly returned ERROR_INSUFFICIENT_BUFFER")
}

fn luid_key(l: LUID) -> i64 {
    ((l.HighPart as i64) << 32) | l.LowPart as i64
}

fn wide_str(w: &[u16]) -> String {
    let len = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..len])
}

/// 显卡的设备路径
fn adapter_path(adapter: LUID) -> Option<String> {
    let mut name = DISPLAYCONFIG_ADAPTER_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_ADAPTER_NAME>() as u32;
    name.header.adapterId = adapter;
    let r = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    (r == 0).then(|| wide_str(&name.adapterDevicePath))
}

/// 输出（源）在 GDI 里的名字，例如 `\\.\DISPLAY5`
fn source_name(adapter: LUID, id: u32) -> Option<String> {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
    name.header.adapterId = adapter;
    name.header.id = id;
    let r = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    (r == 0).then(|| wide_str(&name.viewGdiDeviceName))
}

/// 接在一个输出上的显示器（见 [`monitor`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Monitor {
    /// Airhand 的虚拟显示器：设备节点挂在 Airhand 建的设备下面
    Airhand,
    /// 别的显示器，设备节点在
    Other,
    /// 拔掉了：设备节点没了
    Missing,
    /// 看不出来（算在、不是虚拟的）
    Unknown,
}

/// 认得出哪些输出接着虚拟显示器、显示器还在不在。每次查询显示设置用一个新的：每块显卡、每个输出只问一次
/// （同一个输出在好几条路径上：每个源配每个输出），记下的只对这次查到的有效
struct Displays {
    /// Airhand 建的设备的设备节点（不在时为 `None`）
    airhand_node: Option<u32>,
    /// 按 LUID：这块显卡就是 Airhand 建的设备
    adapters: HashMap<i64, bool>,
    /// 按输出：接着的显示器
    monitors: HashMap<Target, Monitor>,
}

impl Displays {
    fn new() -> Self {
        Self {
            airhand_node: super::device::devnode(),
            adapters: HashMap::new(),
            monitors: HashMap::new(),
        }
    }

    /// 接在这条路径的输出上的显示器
    fn monitor(&mut self, p: &DISPLAYCONFIG_PATH_INFO) -> Monitor {
        *self
            .monitors
            .entry(target(p))
            .or_insert_with(|| monitor(p.targetInfo.adapterId, p.targetInfo.id, self.airhand_node))
    }

    /// 这条路径的输出接着虚拟显示器：显卡就是 Airhand 建的设备，或者显示器挂在它下面（见模块说明）
    fn is_virtual(&mut self, p: &DISPLAYCONFIG_PATH_INFO) -> bool {
        let adapter = p.targetInfo.adapterId;
        let dedicated = *self.adapters.entry(luid_key(adapter)).or_insert_with(|| {
            let ours = INSTANCE.replace('\\', "#");
            adapter_path(adapter).is_some_and(|p| p.to_uppercase().contains(&ours))
        });
        dedicated || self.monitor(p) == Monitor::Airhand
    }
}

fn active(p: &DISPLAYCONFIG_PATH_INFO) -> bool {
    p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0
}

fn target(p: &DISPLAYCONFIG_PATH_INFO) -> Target {
    (luid_key(p.targetInfo.adapterId), p.targetInfo.id)
}

fn source(p: &DISPLAYCONFIG_PATH_INFO) -> Target {
    (luid_key(p.sourceInfo.adapterId), p.sourceInfo.id)
}

fn source_mode_idx(p: &DISPLAYCONFIG_PATH_INFO) -> u32 {
    // 不带 QDC_VIRTUAL_MODE_AWARE 查询的：联合体里是 modeInfoIdx
    unsafe { p.sourceInfo.Anonymous.modeInfoIdx }
}

fn source_mode(cfg: &Config, p: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_SOURCE_MODE> {
    let m = cfg.modes.get(source_mode_idx(p) as usize)?;
    if m.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
        return None;
    }
    Some(unsafe { m.Anonymous.sourceMode })
}

/// 接在这个输出上的显示器的设备接口路径（查不到时为 `None`；显示器拔掉了的时候是空的，见 [`monitor`]）
fn monitor_path(adapter: LUID, id: u32) -> Option<String> {
    let mut name = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    name.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    name.header.adapterId = adapter;
    name.header.id = id;
    let r = unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    (r == 0).then(|| wide_str(&name.monitorDevicePath))
}

/// 接在这个输出上的显示器：是不是 Airhand 的虚拟显示器（设备节点的父节点是 `airhand_node`），还在不在。
///
/// 拔掉最后一个显示器时 Windows 可能什么都不改（实测：合着盖的笔记本拔掉接在 NVIDIA 上的 HDMI）：那条路径照样
/// 在桌面上，`targetAvailable` 照样是真的，名字也照样查得到，DXGI 也还列着它，只是再也没有新画面。这时显示器的
/// 设备节点没了（Kernel-PnP 1010：surprise removed），查到的 `monitorDevicePath` 是空的（实测如此）；
/// 不是空的也再看一眼设备节点在不在
fn monitor(adapter: LUID, id: u32, airhand_node: Option<u32>) -> Monitor {
    let Some(path) = monitor_path(adapter, id) else {
        return Monitor::Unknown;
    };
    if path.is_empty() {
        return Monitor::Missing;
    }
    let Some(instance) = monitor_instance(&path) else {
        return Monitor::Unknown;
    };
    let mut node = 0u32;
    let r = unsafe {
        CM_Locate_DevNodeW(
            &mut node,
            &HSTRING::from(instance),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    match r {
        CR_SUCCESS => {
            let mut parent = 0;
            if airhand_node.is_some()
                && unsafe { CM_Get_Parent(&mut parent, node, 0) } == CR_SUCCESS
                && Some(parent) == airhand_node
            {
                Monitor::Airhand
            } else {
                Monitor::Other
            }
        }
        CR_NO_SUCH_DEVNODE => Monitor::Missing,
        _ => Monitor::Unknown,
    }
}

/// 显示器的设备接口路径 → 设备实例 ID：`\\?\DISPLAY#XMI27B3#5&17d37f5&0&UID4355#{e6f07b5f-…}` →
/// `DISPLAY\XMI27B3\5&17d37f5&0&UID4355`
fn monitor_instance(path: &str) -> Option<String> {
    let (id, _) = path.strip_prefix(r"\\?\")?.rsplit_once("#{")?;
    (!id.is_empty()).then(|| id.replace('#', "\\"))
}

/// 现在的样子（`enabled`：设备启用着没有，见 `super::device::enabled`）。本机的显示器接着、设备节点也在
/// （见 [`monitor`]，看不出来的算在）才算接着；拔掉了还在桌面上的是 `physical_stale`
pub(super) fn facts(enabled: bool) -> Result<Facts> {
    let cfg = query(QDC_ALL_PATHS)?;
    let mut displays = Displays::new();
    let mut f = Facts {
        enabled,
        ..Facts::default()
    };
    let mut connected_targets = HashSet::new();
    let mut active_targets = HashSet::new();
    for p in &cfg.paths {
        let available = p.targetInfo.targetAvailable.as_bool();
        if !available && !active(p) {
            continue;
        }
        if displays.is_virtual(p) {
            f.virtual_connected |= available;
            f.virtual_active |= active(p);
            // 按输出（显示器）计数，不按 source 计数：QDC_ALL_PATHS 会为同一个输出列出多个
            // source 组合，而有些驱动在虚拟屏尚未激活时给所有输出填同一个 source。
            if available && connected_targets.insert(target(p)) {
                f.virtual_connected_count += 1;
            }
            if active(p) && active_targets.insert(target(p)) {
                f.virtual_active_count += 1;
            }
            if active(p)
                && let Some(mode) = source_mode(&cfg, p)
            {
                f.virtual_mode = Some((
                    mode.width,
                    mode.height,
                    dpi::current(&p.sourceInfo).unwrap_or_default(),
                ));
            }
            continue;
        }
        let live = available && displays.monitor(p) != Monitor::Missing;
        if active(p) {
            if live {
                f.physical_active = true;
            } else {
                f.physical_stale = true;
            }
        }
        if live {
            f.physical_connected.push(target(p));
        }
    }
    f.physical_connected.sort_unstable();
    f.physical_connected.dedup();
    f.extended = f.physical_active && extension_path(&cfg, &mut displays).is_some();
    Ok(f)
}

/// 同一个源上的两个输出是镜像；跨显卡还要比较桌面坐标。也不把独占桌面的补屏当扩展屏。
fn extension_path<'a>(
    cfg: &'a Config,
    displays: &mut Displays,
) -> Option<&'a DISPLAYCONFIG_PATH_INFO> {
    let vd = cfg
        .paths
        .iter()
        .find(|p| active(p) && p.targetInfo.targetAvailable.as_bool() && displays.is_virtual(p))?;
    let pos = source_mode(cfg, vd)?.position;
    if (pos.x, pos.y) == (0, 0) {
        return None;
    }
    let mut local_primary = false;
    for p in cfg
        .paths
        .iter()
        .filter(|p| active(p) && !displays.is_virtual(p))
    {
        let other = source_mode(cfg, p)?.position;
        if source(p) == source(vd) || (other.x, other.y) == (pos.x, pos.y) {
            return None;
        }
        local_primary |= (other.x, other.y) == (0, 0) && p.targetInfo.targetAvailable.as_bool();
    }
    local_primary.then_some(vd)
}

pub(super) fn extended_name() -> Option<String> {
    let cfg = query(QDC_ONLY_ACTIVE_PATHS).ok()?;
    let p = extension_path(&cfg, &mut Displays::new())?;
    source_name(p.sourceInfo.adapterId, p.sourceInfo.id)
        .map(|name| name.trim_start_matches(r"\\.\").to_string())
}

fn bounds(cfg: &Config, path: &DISPLAYCONFIG_PATH_INFO) -> Result<Bounds> {
    let m = source_mode(cfg, path).context("missing local display mode")?;
    Ok(Bounds {
        x: m.position.x,
        y: m.position.y,
        width: m.width,
        height: m.height,
    })
}

/// 把 `count` 块虚拟屏都接到桌面上：保留本机所有活动路径、模式和相对位置，
/// 虚拟屏按 `layout` 依次贴在桌面的同一侧（例如 Right 会一块接一块排在右边）。
/// 不用全局的 SDC_TOPOLOGY_EXTEND（会把用户关掉的其它屏也接上）。
fn extended_config(
    cfg: &Config,
    displays: &mut Displays,
    layout: ExtensionLayout,
    count: usize,
) -> Result<Config> {
    let mut paths: Vec<_> = cfg
        .paths
        .iter()
        .copied()
        .filter(|p| active(p) && !displays.is_virtual(p))
        .collect();
    ensure!(!paths.is_empty(), "no local display to extend");
    let local_source: Vec<Target> = paths.iter().map(source).collect();
    let local = paths
        .iter()
        .map(|p| bounds(cfg, p))
        .collect::<Result<Vec<_>>>()?;
    let origin = local
        .iter()
        .find(|b| (b.x, b.y) == (0, 0))
        .or(local.first())
        .copied()
        .context("no local display to extend")?;
    let mut modes = Vec::new();
    // 同一源的几条本机镜像路径仍须共用同一个模式编号
    let mut remap = HashMap::new();
    for p in &mut paths {
        let indices = unsafe {
            [
                &mut p.sourceInfo.Anonymous.modeInfoIdx,
                &mut p.targetInfo.Anonymous.modeInfoIdx,
            ]
        };
        for idx in indices {
            if *idx == DISPLAYCONFIG_PATH_MODE_IDX_INVALID {
                continue;
            }
            let mut m = *cfg
                .modes
                .get(*idx as usize)
                .context("missing display mode")?;
            *idx = *remap.entry(*idx).or_insert_with(|| {
                if m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                    let pos = unsafe { &mut m.Anonymous.sourceMode.position };
                    pos.x -= origin.x;
                    pos.y -= origin.y;
                }
                modes.push(m);
                modes.len() as u32 - 1
            });
        }
    }

    let want = count.max(1);
    let mut chosen: Vec<DISPLAYCONFIG_PATH_INFO> = Vec::with_capacity(want);
    let mut used_sources: HashSet<Target> = local_source.iter().copied().collect();
    let mut used_targets: HashSet<Target> = HashSet::new();
    // 按虚拟输出（显示器）收集可用路径；已在桌面上的优先保留，其余按输出编号接上。
    // 不能简单遍历 QDC_ALL_PATHS 的路径：一个输出会带多个 source 组合，而且部分驱动给
    // 未激活的虚拟输出都报同一个 source，直接取第一条会只接上一块屏。
    let mut targets: Vec<(Target, Vec<DISPLAYCONFIG_PATH_INFO>)> = Vec::new();
    for p in cfg
        .paths
        .iter()
        .filter(|p| displays.is_virtual(p) && p.targetInfo.targetAvailable.as_bool())
    {
        let t = target(p);
        if let Some(pair) = targets.iter_mut().find(|pair| pair.0 == t) {
            pair.1.push(*p);
        } else {
            targets.push((t, vec![*p]));
        }
    }
    targets.sort_by_key(|pair| (!pair.1.iter().any(active), pair.0.1, pair.0.0));
    let mut next_source_id = 0u32;
    for (t, paths) in targets {
        if chosen.len() >= want {
            break;
        }
        if used_targets.contains(&t) {
            continue;
        }
        let found = paths
            .iter()
            .find(|p| active(p) && !used_sources.contains(&source(p)))
            .or_else(|| paths.iter().find(|p| !used_sources.contains(&source(p))));
        let mut q = if let Some(p) = found {
            *p
        } else {
            // 这个输出没有带空闲 source 的路径：在同一个虚拟显卡上造一个新的 source 编号。
            let Some(template) = paths.first() else {
                continue;
            };
            let adapter = template.sourceInfo.adapterId;
            while used_sources
                .iter()
                .any(|s| s.0 == luid_key(adapter) && s.1 == next_source_id)
            {
                next_source_id += 1;
            }
            let mut q = *template;
            q.sourceInfo.adapterId = adapter;
            q.sourceInfo.id = next_source_id;
            q.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.flags &= !DISPLAYCONFIG_PATH_ACTIVE;
            next_source_id += 1;
            q
        };
        if !active(&q) {
            q.flags |= DISPLAYCONFIG_PATH_ACTIVE;
            q.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        }
        used_sources.insert(source(&q));
        used_targets.insert(target(&q));
        chosen.push(q);
    }
    ensure!(!chosen.is_empty(), "no free source for the virtual display");

    let mut occupied = local;
    for mut vd in chosen {
        let (ax, ay) = layout
            .origin(occupied.iter().copied())
            .context("invalid extension position")?;
        occupied.push(Bounds {
            x: ax,
            y: ay,
            width: layout.size.width,
            height: layout.size.height,
        });
        vd.flags |= DISPLAYCONFIG_PATH_ACTIVE;
        vd.sourceInfo.Anonymous.modeInfoIdx = modes.len() as u32;
        vd.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        vd.targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
        vd.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
        vd.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL::default();
        vd.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
        modes.push(DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            id: vd.sourceInfo.id,
            adapterId: vd.sourceInfo.adapterId,
            Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                    width: layout.size.width,
                    height: layout.size.height,
                    pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                    position: POINTL {
                        x: ax - origin.x,
                        y: ay - origin.y,
                    },
                },
            },
        });
        paths.push(vd);
    }
    Ok(Config { paths, modes })
}

/// 已经独立放在桌面上的虚拟屏有几块（不同源、不重叠本机屏、不在主屏位置）。
fn extended_virtual_count(cfg: &Config, displays: &mut Displays) -> usize {
    let mut local = Vec::new();
    for p in &cfg.paths {
        if active(p)
            && !displays.is_virtual(p)
            && let Some(m) = source_mode(cfg, p)
        {
            local.push((source(p), (m.position.x, m.position.y)));
        }
    }
    if !local.iter().any(|(_, pos)| *pos == (0, 0)) {
        return 0;
    }
    let mut sources = HashSet::new();
    let mut positions = HashSet::new();
    let mut count = 0;
    for vd in cfg
        .paths
        .iter()
        .filter(|p| active(p) && p.targetInfo.targetAvailable.as_bool() && displays.is_virtual(p))
    {
        let Some(m) = source_mode(cfg, vd) else {
            continue;
        };
        let src = source(vd);
        let pos = (m.position.x, m.position.y);
        if pos == (0, 0)
            || local.iter().any(|(s, p)| *s == src || *p == pos)
            || !sources.insert(src)
            || !positions.insert(pos)
        {
            continue;
        }
        count += 1;
    }
    count
}

pub(super) fn extend(layout: ExtensionLayout, count: usize) -> Result<()> {
    let cfg = query(QDC_ALL_PATHS)?;
    let mut displays = Displays::new();
    let want = count.max(1);
    if extended_virtual_count(&cfg, &mut displays) >= want {
        return Ok(());
    }
    let c = extended_config(&cfg, &mut displays, layout, want)?;
    apply_extension(&c)
}

/// Windows 可能已经按上一次记住的位置扩展了桌面。此时只移动独立的虚拟源，
/// 不重选路径、刷新率或分辨率。旋转后也按新的宽高重新贴边。
fn move_extension(
    cfg: &mut Config,
    displays: &mut Displays,
    layout: ExtensionLayout,
) -> Result<bool> {
    let vd = extension_path(cfg, displays).context("no independent extended display")?;
    let mode = source_mode(cfg, vd).context("missing extension mode")?;
    ensure!(
        (mode.width, mode.height) == (layout.size.width, layout.size.height),
        "waiting for the requested extension size"
    );
    let local = cfg
        .paths
        .iter()
        .filter(|p| active(p) && !displays.is_virtual(p))
        .map(|p| bounds(cfg, p))
        .collect::<Result<Vec<_>>>()?;
    let (x, y) = layout.origin(local).context("invalid extension position")?;
    if (mode.position.x, mode.position.y) == (x, y) {
        return Ok(false);
    }
    let idx = source_mode_idx(vd) as usize;
    cfg.modes[idx].Anonymous.sourceMode.position = POINTL { x, y };
    Ok(true)
}

pub(super) fn position_extension(layout: ExtensionLayout) -> Result<()> {
    let mut cfg = query(QDC_ONLY_ACTIVE_PATHS)?;
    if move_extension(&mut cfg, &mut Displays::new(), layout)? {
        apply_extension(&cfg)?;
        // 更换模式和热插拔可能与这次提交交错。只在读回的布局无需再移动时确认。
        let mut actual = query(QDC_ONLY_ACTIVE_PATHS)?;
        ensure!(
            !move_extension(&mut actual, &mut Displays::new(), layout)?,
            "Windows did not apply the requested extension position"
        );
    }
    Ok(())
}

fn apply_extension(c: &Config) -> Result<()> {
    let mut r = unsafe {
        SetDisplayConfig(
            Some(&c.paths),
            Some(&c.modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG,
        )
    };
    if r != 0 {
        // 驱动/显卡可能需要对提供的路径和模式做少量修正（例如给未激活的虚拟输出补 mode）；
        // 允许 Windows 自行调整，避免多块虚拟屏只接上其中一块。
        r = unsafe {
            SetDisplayConfig(
                Some(&c.paths),
                Some(&c.modes),
                SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
            )
        };
    }
    ensure!(r == 0, "SetDisplayConfig(extend) failed ({r})");
    Ok(())
}

/// 在隔离之前记下物理主屏的像素尺寸、刷新率和实际缩放百分比。
pub(super) fn primary_mode() -> Option<(Mode, Option<u16>)> {
    let cfg = query(QDC_ONLY_ACTIVE_PATHS).ok()?;
    let mut displays = Displays::new();
    cfg.paths.iter().find_map(|p| {
        if !active(p) || displays.is_virtual(p) {
            return None;
        }
        let m = source_mode(&cfg, p)?;
        if (m.position.x, m.position.y) != (0, 0) {
            return None;
        }
        let hz = refresh_hz(p.targetInfo.refreshRate);
        Some((
            Mode {
                width: m.width,
                height: m.height,
                hz,
            },
            dpi::current(&p.sourceInfo),
        ))
    })
}

/// 补屏只往空桌面上接。重新查询之后有任何活动路径都不改，避免撤下刚刚恢复的本机屏。
pub(super) fn attach() -> Result<()> {
    let cfg = query(QDC_ALL_PATHS)?;
    if cfg.paths.iter().any(active) {
        return Ok(());
    }
    only_virtual(cfg, 1, (1920, 1080))
}

/// 只留虚拟显示器在桌面上（防窥、始终使用虚拟显示器或清理拔掉的显示器）。
/// `want` 是需要的虚拟屏数量，`fallback` 是尚未激活的输出在拿不到已有模式时用的尺寸。
pub(super) fn isolate(want: usize, fallback: (u32, u32)) -> Result<()> {
    only_virtual(query(QDC_ALL_PATHS)?, want, fallback)
}

/// 从当前拓扑里选出 `want` 块可用虚拟输出，每块分配一个互不冲突的源。
/// 有些驱动在虚拟屏尚未激活时给多个输出填同一个 source；此时给后续输出克隆路径并分配新的源编号，
/// 否则会把多块屏叠在同一个源上，Windows 只认出一块。
fn pick_virtual_paths(
    cfg: &Config,
    displays: &mut Displays,
    want: usize,
    reserved_sources: &HashSet<Target>,
) -> Result<Vec<DISPLAYCONFIG_PATH_INFO>> {
    let mut targets: Vec<(Target, Vec<DISPLAYCONFIG_PATH_INFO>)> = Vec::new();
    for p in cfg
        .paths
        .iter()
        .filter(|p| displays.is_virtual(p) && p.targetInfo.targetAvailable.as_bool())
    {
        let t = target(p);
        if let Some(pair) = targets.iter_mut().find(|pair| pair.0 == t) {
            pair.1.push(*p);
        } else {
            targets.push((t, vec![*p]));
        }
    }
    targets.sort_by_key(|(t, ps)| (!ps.iter().any(active), t.1, t.0));
    let mut used_sources = reserved_sources.clone();
    let mut chosen = Vec::with_capacity(want);
    let mut next_source_id = 0u32;
    for (_t, paths) in targets {
        if chosen.len() >= want {
            break;
        }
        let found = paths
            .iter()
            .find(|p| active(p) && !used_sources.contains(&source(p)))
            .or_else(|| paths.iter().find(|p| !used_sources.contains(&source(p))));
        let mut q = if let Some(p) = found {
            *p
        } else {
            let Some(template) = paths.first() else {
                continue;
            };
            let adapter = template.sourceInfo.adapterId;
            while used_sources
                .iter()
                .any(|s| s.0 == luid_key(adapter) && s.1 == next_source_id)
            {
                next_source_id += 1;
            }
            let mut q = *template;
            q.sourceInfo.adapterId = adapter;
            q.sourceInfo.id = next_source_id;
            q.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.flags &= !DISPLAYCONFIG_PATH_ACTIVE;
            next_source_id += 1;
            q
        };
        used_sources.insert(source(&q));
        // 即使选到的是之前复制/镜像的路径，也要保证它是当前使用的目标。
        q.flags |= DISPLAYCONFIG_PATH_ACTIVE;
        chosen.push(q);
    }
    ensure!(!chosen.is_empty(), "the virtual display isn't connected");
    Ok(chosen)
}

/// 已经在桌面上的虚拟源用的尺寸；用于保留用户当前分辨率。
fn active_virtual_size(cfg: &Config, displays: &mut Displays) -> Option<(u32, u32)> {
    cfg.paths
        .iter()
        .find(|p| active(p) && displays.is_virtual(p))
        .and_then(|p| source_mode(cfg, p))
        .map(|m| (m.width, m.height))
}

/// 只把选中的虚拟输出接到桌面上，按从左到右排开。每个输出一个独立源和模式。
fn only_virtual(cfg: Config, want: usize, fallback: (u32, u32)) -> Result<()> {
    let want = want.max(1);
    let mut displays = Displays::new();
    let preferred = active_virtual_size(&cfg, &mut displays).unwrap_or(fallback);
    let mut chosen = pick_virtual_paths(&cfg, &mut displays, want, &HashSet::new())?;
    let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = Vec::new();
    let mut x = 0i32;
    for q in &mut chosen {
        q.flags |= DISPLAYCONFIG_PATH_ACTIVE;
        // 已经在桌面上的虚拟输出尽量保留原来的模式（包括目标模式/刷新率）；
        // 新接上的输出没有可用模式，按当前虚拟屏尺寸创建一个源模式。
        let had_mode = active(q)
            && cfg
                .modes
                .get(source_mode_idx(q) as usize)
                .is_some_and(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE);
        if had_mode {
            for idx in unsafe {
                [
                    &mut q.sourceInfo.Anonymous.modeInfoIdx,
                    &mut q.targetInfo.Anonymous.modeInfoIdx,
                ]
            } {
                if *idx == DISPLAYCONFIG_PATH_MODE_IDX_INVALID {
                    continue;
                }
                let Some(m) = cfg.modes.get(*idx as usize) else {
                    *idx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                    continue;
                };
                let mut m = *m;
                if m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                    let width = unsafe {
                        let source = &mut m.Anonymous.sourceMode;
                        source.position = POINTL { x, y: 0 };
                        source.width
                    };
                    x += width as i32;
                }
                *idx = modes.len() as u32;
                modes.push(m);
            }
            // 没有源模式的话退回到下面创建。
            if !modes.iter().any(|m| {
                m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                    && m.id == q.sourceInfo.id
                    && luid_key(m.adapterId) == luid_key(q.sourceInfo.adapterId)
            }) {
                q.sourceInfo.Anonymous.modeInfoIdx = modes.len() as u32;
                q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
                q.targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
                q.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
                q.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL::default();
                q.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
                modes.push(DISPLAYCONFIG_MODE_INFO {
                    infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                    id: q.sourceInfo.id,
                    adapterId: q.sourceInfo.adapterId,
                    Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                        sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                            width: preferred.0,
                            height: preferred.1,
                            pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                            position: POINTL { x, y: 0 },
                        },
                    },
                });
                x += preferred.0 as i32;
            }
        } else {
            q.sourceInfo.Anonymous.modeInfoIdx = modes.len() as u32;
            q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            q.targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
            q.targetInfo.scaling = DISPLAYCONFIG_SCALING_PREFERRED;
            q.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL::default();
            q.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
            modes.push(DISPLAYCONFIG_MODE_INFO {
                infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                id: q.sourceInfo.id,
                adapterId: q.sourceInfo.adapterId,
                Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                    sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                        width: preferred.0,
                        height: preferred.1,
                        pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                        position: POINTL { x, y: 0 },
                    },
                },
            });
            x += preferred.0 as i32;
        }
    }
    let r = unsafe {
        SetDisplayConfig(
            Some(&chosen),
            Some(&modes),
            SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES,
        )
    };
    if r == 0 {
        return Ok(());
    }
    // 退一步：只给路径（哪些显示器在桌面上），模式由 Windows 按它记着的或者首选的定。
    for q in &mut chosen {
        q.sourceInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
        q.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
    }
    let again = unsafe {
        SetDisplayConfig(
            Some(&chosen),
            None,
            SDC_APPLY | SDC_TOPOLOGY_SUPPLIED | SDC_ALLOW_PATH_ORDER_CHANGES,
        )
    };
    ensure!(again == 0, "SetDisplayConfig failed ({r}, then {again})");
    Ok(())
}

/// 按 Windows 记着的设置（接着的这几个显示器上次的样子）恢复：防窥结束、意外退出之后
pub(super) fn restore() -> Result<()> {
    let r = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_USE_DATABASE_CURRENT) };
    ensure!(
        r == 0,
        "SetDisplayConfig(SDC_USE_DATABASE_CURRENT) failed ({r})"
    );
    Ok(())
}

/// 桌面上的第一个虚拟显示器：GDI 名字和现在的大小
fn virtual_source() -> Option<(String, u32, u32)> {
    let cfg = query(QDC_ONLY_ACTIVE_PATHS).ok()?;
    let mut displays = Displays::new();
    cfg.paths.iter().find_map(|p| {
        if !active(p) || !displays.is_virtual(p) {
            return None;
        }
        let m = source_mode(&cfg, p)?;
        let name = source_name(p.sourceInfo.adapterId, p.sourceInfo.id)?;
        Some((name, m.width, m.height))
    })
}

/// 接着的、在桌面上的输出一个一行：显卡和输出编号，接着没有、在不在桌面上，显卡和显示器的设备路径，认成了什么。
/// 防窥没打开时写进日志（见 `super::manager`）：看得出虚拟显示器出来了没有、认没认出来
pub(super) fn describe() -> String {
    let cfg = match query(QDC_ALL_PATHS) {
        Ok(cfg) => cfg,
        Err(e) => return format!("{e:#}"),
    };
    let mut displays = Displays::new();
    let mut out = format!("airhand device node: {:?}", displays.airhand_node);
    let mut seen: HashSet<Target> = HashSet::new();
    for p in &cfg.paths {
        let t = target(p);
        // 同一个输出在好几条路径上：在桌面上的是其中一条
        let on = cfg.paths.iter().any(|q| target(q) == t && active(q));
        let available = p.targetInfo.targetAvailable.as_bool();
        if (!available && !on) || !seen.insert(t) {
            continue;
        }
        let (adapter, id) = (p.targetInfo.adapterId, p.targetInfo.id);
        let monitor = displays.monitor(p);
        let kind = if displays.is_virtual(p) {
            "virtual"
        } else {
            "local"
        };
        out.push_str(&format!(
            "\n{:x}/{id} {kind}: available {available}, active {on}, adapter {:?}, monitor {:?} ({monitor:?})",
            t.0,
            adapter_path(adapter),
            monitor_path(adapter, id),
        ));
    }
    out
}

/// 桌面上的第一个虚拟显示器的名字，和 `DisplayInfo::name` 一样（`DISPLAY19`，没有前面的 `\\.\`）
pub(super) fn virtual_name() -> Option<String> {
    virtual_source().map(|(name, ..)| name.trim_start_matches(r"\\.\").to_string())
}

/// 每次写入前重新识别 Airhand 的活动源。不能按“第一个显示器”或缓存的
/// DISPLAY 编号设置；拓扑变化时它可能已经属于本机，镜像源也不能改。
fn independent_source() -> Result<(DISPLAYCONFIG_PATH_SOURCE_INFO, DISPLAYCONFIG_SOURCE_MODE)> {
    let cfg = query(QDC_ONLY_ACTIVE_PATHS)?;
    independent_source_in(&cfg, &mut Displays::new())
}

fn independent_source_in(
    cfg: &Config,
    displays: &mut Displays,
) -> Result<(DISPLAYCONFIG_PATH_SOURCE_INFO, DISPLAYCONFIG_SOURCE_MODE)> {
    let vd = cfg
        .paths
        .iter()
        .find(|p| active(p) && p.targetInfo.targetAvailable.as_bool() && displays.is_virtual(p))
        .context("no active Airhand virtual display")?;
    let mode = source_mode(cfg, vd).context("missing virtual display mode")?;
    for p in cfg
        .paths
        .iter()
        .filter(|p| active(p) && target(p) != target(vd))
    {
        let pos = source_mode(cfg, p)
            .context("missing local display mode")?
            .position;
        ensure!(
            source(p) != source(vd) && (pos.x, pos.y) != (mode.position.x, mode.position.y),
            "virtual display is mirrored"
        );
    }
    Ok((vd.sourceInfo, mode))
}

pub(super) fn apply_scale(percent: Option<u16>, inherit: bool) -> Result<()> {
    let (source, _) = independent_source()?;
    dpi::apply(&source, percent, inherit)
}

pub(super) fn current_mode() -> Result<(u32, u32, Option<u16>)> {
    let (source, mode) = independent_source()?;
    Ok((mode.width, mode.height, dpi::current(&source)))
}

fn refresh_hz(r: DISPLAYCONFIG_RATIONAL) -> u32 {
    if r.Denominator > 0 {
        (r.Numerator as f64 / r.Denominator as f64).round() as u32
    } else {
        60
    }
}

fn active_refresh(source: &DISPLAYCONFIG_PATH_SOURCE_INFO) -> Option<u32> {
    let cfg = query(QDC_ONLY_ACTIVE_PATHS).ok()?;
    cfg.paths
        .iter()
        .find(|p| {
            active(p)
                && p.sourceInfo.id == source.id
                && luid_key(p.sourceInfo.adapterId) == luid_key(source.adapterId)
        })
        .map(|p| refresh_hz(p.targetInfo.refreshRate))
}

/// 桌面上的虚拟显示器换成 `mode`（大小或刷新率不一样的话）。只改这一次（不存进注册表）：下次启用时驱动的首选就是它
/// （见 `super::device::write_settings`），这里只是防 Windows 套用以前记着的分辨率/刷新率。
pub(super) fn apply_mode(mode: Mode) -> Result<()> {
    let (source, current) = independent_source()?;
    let cur_hz = active_refresh(&source).unwrap_or(60);
    let same_size = (current.width, current.height) == (mode.width, mode.height);
    if same_size && cur_hz.abs_diff(mode.hz) <= 2 {
        return Ok(());
    }
    let name = source_name(source.adapterId, source.id)
        .filter(|name| !name.is_empty())
        .context("missing virtual display source name")?;
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        dmPelsWidth: mode.width,
        dmPelsHeight: mode.height,
        dmDisplayFrequency: mode.hz,
        dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY,
        ..Default::default()
    };
    let name = HSTRING::from(name);
    let mut r = unsafe { ChangeDisplaySettingsExW(&name, Some(&dm), None, CDS_TYPE(0), None) };
    if r != DISP_CHANGE_SUCCESSFUL && !same_size {
        // 驱动没有这个刷新率：至少先把大小改过去（只改刷新率时不能这么退回去）
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
        r = unsafe { ChangeDisplaySettingsExW(&name, Some(&dm), None, CDS_TYPE(0), None) };
    }
    ensure!(
        r == DISP_CHANGE_SUCCESSFUL,
        "can't set the virtual display to {}x{}@{}Hz ({})",
        mode.width,
        mode.height,
        mode.hz,
        r.0
    );
    let (next_source, current) = independent_source()?;
    ensure!(
        (current.width, current.height) == (mode.width, mode.height),
        "Windows did not apply the requested virtual display size"
    );
    let got_hz = active_refresh(&next_source).unwrap_or(0);
    ensure!(
        got_hz.abs_diff(mode.hz) <= 2,
        "Windows did not apply the requested virtual display refresh rate ({} Hz, wanted {} Hz)",
        got_hz,
        mode.hz
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_splits_a_clone_without_replacing_local_sources() {
        use airhand_proto::handshake::{ExtensionPosition, ExtensionResolution};
        // 0 和 1 是本机屏，虚拟屏在同一块显卡上，正和 1 镜像，2 是空闲的源
        let path = |src, dst, active: bool| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.sourceInfo.id = src;
            p.targetInfo.id = dst;
            p.targetInfo.targetAvailable = true.into();
            p.sourceInfo.Anonymous.modeInfoIdx = if active {
                src
            } else {
                DISPLAYCONFIG_PATH_MODE_IDX_INVALID
            };
            p.targetInfo.Anonymous.modeInfoIdx = DISPLAYCONFIG_PATH_MODE_IDX_INVALID;
            if active {
                p.flags = DISPLAYCONFIG_PATH_ACTIVE;
            }
            p
        };
        let mode = |id, x, y| DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            id,
            Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                    width: 1600,
                    height: 900,
                    position: POINTL { x, y },
                    ..Default::default()
                },
            },
            ..Default::default()
        };
        let mut cfg = Config {
            paths: vec![
                path(0, 1, true),
                path(1, 2, true),
                path(1, 3, true),
                path(2, 3, false),
            ],
            modes: vec![mode(0, 0, 0), mode(1, 1600, -100)],
        };
        let mut displays = Displays {
            airhand_node: None,
            adapters: HashMap::from([(0, false)]),
            monitors: HashMap::from([
                ((0, 1), Monitor::Other),
                ((0, 2), Monitor::Other),
                ((0, 3), Monitor::Airhand),
            ]),
        };
        assert!(extension_path(&cfg, &mut displays).is_none());
        assert!(
            independent_source_in(&cfg, &mut displays).is_err(),
            "never write through a clone"
        );
        let layout = ExtensionLayout {
            size: ExtensionResolution {
                width: 1080,
                height: 2400,
            },
            position: ExtensionPosition::Right,
        };
        assert!(move_extension(&mut cfg, &mut displays, layout).is_err());
        let mut next = extended_config(&cfg, &mut displays, layout, 1).unwrap();
        let vd = extension_path(&next, &mut displays).expect("separate desktop");
        assert_eq!(independent_source_in(&next, &mut displays).unwrap().0.id, 2);
        let m = source_mode(&next, vd).unwrap();
        assert_eq!((m.width, m.height), (1080, 2400));
        assert_eq!(source(vd), (0, 2));
        assert_eq!(next.paths.len(), 3);
        for (i, (x, y)) in [(0, 0), (1600, -100), (3200, -100)].into_iter().enumerate() {
            let p = &next.paths[i];
            assert!(active(p));
            assert_eq!(target(p), (0, i as u32 + 1));
            let m = source_mode(&next, p).unwrap();
            assert_eq!((m.position.x, m.position.y), (x, y));
        }
        for (position, expected) in [
            (ExtensionPosition::Left, (-1080, 0)),
            (ExtensionPosition::Above, (1600, -2500)),
            (ExtensionPosition::Below, (0, 900)),
            (ExtensionPosition::Right, (3200, -100)),
        ] {
            let placed = ExtensionLayout { position, ..layout };
            assert!(move_extension(&mut next, &mut displays, placed).unwrap());
            assert!(!move_extension(&mut next, &mut displays, placed).unwrap());
            let built = extended_config(&cfg, &mut displays, placed, 1).unwrap();
            for c in [&next, &built] {
                for (p, point) in c.paths.iter().zip([(0, 0), (1600, -100), expected]) {
                    let pos = source_mode(c, p).unwrap().position;
                    assert_eq!((pos.x, pos.y), point);
                }
            }
        }
        cfg.paths.pop();
        assert!(
            extended_config(&cfg, &mut displays, layout, 1).is_err(),
            "don't steal a local source"
        );
        cfg.paths.pop();
        assert!(
            independent_source_in(&cfg, &mut displays).is_err(),
            "no virtual source"
        );
    }

    /// 虚拟显示器和本机的显示器在同一块显卡下（显卡不是 Airhand 建的设备）：一个个输出各认各的
    #[test]
    fn virtual_and_physical_targets_on_the_same_gpu() {
        let mut panel = DISPLAYCONFIG_PATH_INFO::default();
        panel.targetInfo.id = 1;
        let mut vdd = panel;
        vdd.targetInfo.id = 2;
        let mut displays = Displays {
            airhand_node: None,
            adapters: HashMap::from([(luid_key(panel.targetInfo.adapterId), false)]),
            monitors: HashMap::from([
                (target(&panel), Monitor::Other),
                (target(&vdd), Monitor::Airhand),
            ]),
        };
        assert!(!displays.is_virtual(&panel));
        assert!(displays.is_virtual(&vdd));
        assert!(!displays.is_virtual(&panel));
    }

    /// 只读：列出现在的显示器、哪些是虚拟的（`cargo test --lib list_displays -- --ignored --nocapture`）
    #[test]
    #[ignore]
    fn list_displays() {
        println!("{}", describe());
        let f = super::facts(false).unwrap();
        println!("{f:#?}");
        println!("primary: {:?}", super::primary_mode());
    }

    /// 显示器的设备接口路径 → 设备实例 ID；看不懂的不猜
    #[test]
    fn monitor_instance_from_its_interface_path() {
        assert_eq!(
            super::monitor_instance(
                r"\\?\DISPLAY#XMI27B3#5&17d37f5&0&UID4355#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
            )
            .as_deref(),
            Some(r"DISPLAY\XMI27B3\5&17d37f5&0&UID4355")
        );
        assert_eq!(super::monitor_instance(""), None);
        assert_eq!(super::monitor_instance(r"DISPLAY\XMI27B3\1"), None);
        assert_eq!(super::monitor_instance(r"\\?\#{guid}"), None);
    }
}
