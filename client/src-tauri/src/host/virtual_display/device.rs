//! 虚拟显示器的设备：MttVDD（Virtual Display Driver，<https://github.com/VirtualDrivers/Virtual-Display-Driver>，MIT 许可）。
//!
//! 驱动随安装包带着（`windows/vdd/`，见那里的 README），为所有用户安装时安装程序问用户要不要装，
//! 装的时候运行 `airhand.exe --install-vdd`，卸载时可以选择一起删除（`--uninstall-vdd`，见 `crate::winsvc`）。
//!
//! * 设备是 Airhand 自己建的一个根设备 [`INSTANCE`]，硬件 ID 是驱动的 INF 认的 [`HARDWARE_ID`]。平时**停用**着：
//!   MttVDD 启用着就至少有一个虚拟显示器（个数写 0 也当成 1），会多出一块看不见的扩展屏，鼠标、窗口都会跑过去。
//!   要用的时候启用、用完停用（[`set_enabled`]，要管理员权限：被控端以 SYSTEM 身份运行）。停用是持久的：
//!   重启之后还停用着；
//! * 驱动启用时读设置文件 `vdd_settings.xml`，所在的目录在注册表 [`DRIVER_KEY`] 的 `VDDPATH` 里（不设置时是
//!   `C:\VirtualDisplayDriver`）。安装时设成 [`settings_dir`]，被控端每次启用之前重写它（[`write_settings`]）：
//!   多个显示器共用模式表，首屏分辨率排第一（驱动首选），启用后通过 CCD 分别选择；
//! * 安装时在 [`RECORD`] 记下这是 Airhand 装的设备。这台电脑上已经有别的 MttVDD 设备（例如 Sunshine 用的）时不装、
//!   也不用它：同一个驱动的两个设备会抢同一个设置文件和命名管道，启用、停用也会打断别人的虚拟显示器；
//! * 驱动的签名是 SignPath Foundation 的代码签名证书（不是微软的）：安装时 Windows 会问用户要不要安装这个发布者的
//!   设备软件（所以由安装程序在前台装，不由服务在后台悄悄装）。Windows 11 的 ARM64 版只认微软签名的驱动，装不上。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tracing::{info, warn};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_DEVINST_ALREADY_EXISTS, ERROR_NO_MORE_ITEMS, HANDLE,
    HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
    TokenElevation,
};
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, HSTRING, Owned, PCWSTR};
use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE};

use airhand_proto::session::VirtualMonitor;

use super::{Mode, gpu};

/// 驱动的 INF 认的硬件 ID
pub const HARDWARE_ID: &str = r"Root\MttVDD";
/// Airhand 建的设备（固定的实例 ID：重装、升级都是同一个设备，Windows 记着的显示设置也接着用）
pub const INSTANCE: &str = r"ROOT\AIRHANDVIRTUALDISPLAY\0000";
/// Airhand 记下的安装信息：`Instance`（是 Airhand 装的）、`Isolated`（防窥撤下了本机的显示器，还没恢复）。
/// 安装程序还在这里记 `Asked`（问过用户要不要装了，见 `windows/hooks.nsh`）
pub const RECORD: &str = r"SOFTWARE\Airhand\VirtualDisplay";
/// 驱动读的注册表：`VDDPATH` 是设置文件所在的目录
const DRIVER_KEY: &str = r"SOFTWARE\MikeTheTech\VirtualDisplayDriver";
/// 设置文件所在的目录：SYSTEM 和管理员能改，别人（包括运行驱动的 LOCAL SERVICE）只能读
const SETTINGS_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;WD)";

/// 设置文件所在的目录：`%ProgramData%\Airhand\VirtualDisplay`
pub fn settings_dir() -> PathBuf {
    let data = std::env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into());
    PathBuf::from(data).join("Airhand").join("VirtualDisplay")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// 本进程有管理员权限（被控端是 SYSTEM；仅为当前用户安装时的托盘进程没有，用不了虚拟显示器）
pub(super) fn elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut core::ffi::c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// 记下的是 Airhand 装的这个设备。固定实例 ID 本身也能认出是 Airhand 建的设备：
/// 旧安装包偶尔在写 `Instance` 之前就因为停用设备失败而退出，留下设备却没留下记录。
fn recorded() -> bool {
    let value = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(RECORD, KEY_READ)
        .and_then(|k| k.get_value::<String, _>("Instance"))
        .is_ok_and(|i| i.eq_ignore_ascii_case(INSTANCE));
    value || devnode().is_some()
}

/// 设备节点（不在时为 `None`）
pub(super) fn devnode() -> Option<u32> {
    let id = HSTRING::from(INSTANCE);
    let mut node = 0u32;
    let r = unsafe { CM_Locate_DevNodeW(&mut node, &id, CM_LOCATE_DEVNODE_NORMAL) };
    (r == CR_SUCCESS).then_some(node)
}

/// 能用虚拟显示器：Airhand 装的设备在，本进程有权限启用、停用它
pub(super) fn usable() -> bool {
    ensure_compat();
    recorded() && devnode().is_some() && (crate::winsvc::is_agent() || elevated())
}

/// 设备启用着（不管启动成功没有）
pub(super) fn enabled() -> Result<bool> {
    let node = devnode().context("the virtual display device is gone")?;
    let (mut status, mut problem) = (CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
    let r = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) };
    ensure!(r == CR_SUCCESS, "CM_Get_DevNode_Status failed ({})", r.0);
    Ok(!(status.contains(DN_HAS_PROBLEM) && problem == CM_PROB_DISABLED))
}

/// 打开设备（`SetupDi*` 用的设备信息集合和它在里面的那一项）
fn open() -> Result<(Owned<HDEVINFO>, SP_DEVINFO_DATA)> {
    unsafe {
        let set = Owned::new(SetupDiCreateDeviceInfoList(
            Some(&GUID_DEVCLASS_DISPLAY),
            None,
        )?);
        let mut data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        SetupDiOpenDeviceInfoW(*set, &HSTRING::from(INSTANCE), None, 0, Some(&mut data))
            .context("opening the virtual display device")?;
        Ok((set, data))
    }
}

/// 启用 / 停用设备（持久的：重启之后还这样）。启用之后驱动读设置文件、报告虚拟显示器，Windows 要一两秒才认出它
pub(super) fn set_enabled(on: bool) -> Result<()> {
    ensure_compat();
    let (set, data) = open()?;
    let params = SP_PROPCHANGE_PARAMS {
        ClassInstallHeader: SP_CLASSINSTALL_HEADER {
            cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
            InstallFunction: DIF_PROPERTYCHANGE,
        },
        StateChange: if on { DICS_ENABLE } else { DICS_DISABLE },
        Scope: DICS_FLAG_GLOBAL,
        HwProfile: 0,
    };
    unsafe {
        SetupDiSetClassInstallParamsW(
            *set,
            Some(&data),
            Some(&params.ClassInstallHeader),
            size_of::<SP_PROPCHANGE_PARAMS>() as u32,
        )?;
        SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, *set, Some(&data)).with_context(|| {
            format!(
                "{} the virtual display",
                if on { "enabling" } else { "disabling" }
            )
        })?;
    }
    Ok(())
}

/// 防窥撤下了本机的显示器、还没恢复（进程意外退出时下次启动按它恢复，见 `super::recover`）
pub(super) fn was_isolated() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(RECORD, KEY_READ)
        .and_then(|k| k.get_value::<u32, _>("Isolated"))
        .is_ok_and(|v| v != 0)
}

pub(super) fn set_isolated(on: bool) {
    let r = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(RECORD, KEY_WRITE)
        .and_then(|k| {
            if on {
                k.set_value("Isolated", &1u32)
            } else {
                match k.delete_value("Isolated") {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    r => r,
                }
            }
        });
    if let Err(e) = r {
        warn!("can't record the privacy mode state: {e}");
    }
}

/// 常见的分辨率：想要的那个之外也给 Windows 几个可选的（控制端在显示设置里换分辨率）
const COMMON: [(u32, u32); 10] = [
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
    (1366, 768),
    (1280, 720),
    (1600, 900),
    (1920, 1200),
    (2560, 1600),
    (1280, 800),
    (3440, 1440),
];

/// 同时登记另一方向和主屏的原尺寸。物理屏幕隔离期间不能停用设备来加模式。
pub(super) fn modes(mode: Mode, primary: Option<Mode>) -> impl Iterator<Item = (u32, u32)> {
    [(mode.width, mode.height), (mode.height, mode.width)]
        .into_iter()
        .chain(primary.map(|p| (p.width, p.height)))
        .chain(COMMON)
        .chain(COMMON.map(|(w, h)| (h, w)))
}

/// 驱动只在启用时读一次。记住实际登记的屏数和模式，隔离期间不能为未登记的尺寸重启它。
#[derive(Debug, Clone)]
pub(super) struct Profile {
    pub mode: Mode,
    pub primary: Option<Mode>,
    pub layout: Vec<VirtualMonitor>,
}

impl Profile {
    fn sizes(&self) -> impl Iterator<Item = (u32, u32)> {
        self.layout
            .iter()
            .flat_map(|m| {
                let (w, h) = (m.settings.width, m.settings.height);
                [(w, h), (h, w)]
            })
            .chain(modes(self.mode, self.primary))
    }

    pub fn supports(&self, monitors: &[VirtualMonitor]) -> bool {
        monitors.len() <= self.layout.len().max(1)
            && monitors.iter().all(|m| {
                self.sizes()
                    .any(|s| s == (m.settings.width, m.settings.height))
            })
    }
}

/// 设置文件的内容：`mode` 排第一（首选），再加上其它请求和常用的分辨率（都是 60 Hz）。
/// 不写全局的刷新率：驱动会把它们和每个分辨率组合一遍，和单独写的重复
fn settings_xml(profile: &Profile, gpu: &str) -> String {
    let mode = profile.mode;
    let count = profile.layout.len().max(1);
    let mut list: Vec<(u32, u32, Vec<u32>)> = Vec::new();
    let mut rates = vec![mode.hz.clamp(24, 240)];
    if rates[0] != 60 {
        rates.push(60);
    }
    list.push((mode.width, mode.height, rates));
    for (w, h) in profile.sizes() {
        if !list.iter().any(|(lw, lh, _)| (*lw, *lh) == (w, h)) {
            list.push((w, h, vec![60]));
        }
    }
    let gpu = gpu
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut out = format!(
        "<?xml version='1.0' encoding='utf-8'?>\n\
         <!-- Written by Airhand before it enables its virtual display: edits are overwritten. -->\n\
         <vdd_settings>\n    <monitors>\n        <count>{count}</count>\n    </monitors>\n\
         \x20   <gpu>\n        <friendlyname>{gpu}</friendlyname>\n    </gpu>\n    <resolutions>\n",
    );
    for (w, h, rates) in list {
        out.push_str(&format!(
            "        <resolution>\n            <width>{w}</width>\n            <height>{h}</height>\n"
        ));
        for r in rates {
            out.push_str(&format!("            <refresh_rate>{r}</refresh_rate>\n"));
        }
        out.push_str("        </resolution>\n");
    }
    out.push_str(
        "    </resolutions>\n    <options>\n        <CustomEdid>false</CustomEdid>\n\
         \x20       <PreventSpoof>false</PreventSpoof>\n        <EdidCeaOverride>false</EdidCeaOverride>\n\
         \x20       <HardwareCursor>true</HardwareCursor>\n        <SDR10bit>false</SDR10bit>\n\
         \x20       <HDRPlus>false</HDRPlus>\n        <logging>false</logging>\n\
         \x20       <debuglogging>false</debuglogging>\n    </options>\n",
    );
    out.push_str("</vdd_settings>\n");
    out
}

/// 建好设置文件所在的目录（只有 SYSTEM 和管理员能改）
fn make_settings_dir() -> Result<PathBuf> {
    let dir = settings_dir();
    if dir.is_dir() {
        return Ok(dir);
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(SETTINGS_SDDL),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: BOOL(0),
        };
        let r = CreateDirectoryW(&HSTRING::from(dir.as_path()), Some(&sa));
        LocalFree(Some(HLOCAL(sd.0)));
        if let Err(e) = r
            && !dir.is_dir()
        {
            return Err(e).with_context(|| format!("creating {}", dir.display()));
        }
    }
    Ok(dir)
}

/// 重写设置文件（启用之前，见模块说明）
pub(super) fn write_settings(profile: &Profile, gpu: &str) -> Result<()> {
    let dir = make_settings_dir()?;
    let path = dir.join("vdd_settings.xml");
    std::fs::write(&path, settings_xml(profile, gpu))
        .with_context(|| format!("writing {}", path.display()))
}

// ───────────────────────────── 安装 / 卸载 ─────────────────────────────

/// [`install`] 的结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    /// 装好了（或者已经是这个版本）
    Done,
    /// 用户在 Windows 的提示里选了不安装
    Declined,
    /// 这台电脑上已经有别的 MttVDD 设备（例如 Sunshine 用的）：没有装（见模块说明）
    Foreign,
}

/// 设备集合里第 `i` 项的一个字符串属性（硬件 ID 是 REG_MULTI_SZ：按 NUL 拆开）
fn string_property(
    set: HDEVINFO,
    data: &SP_DEVINFO_DATA,
    prop: SETUP_DI_REGISTRY_PROPERTY,
) -> Vec<String> {
    let mut buf = vec![0u8; 1024];
    let mut needed = 0u32;
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(set, data, prop, None, Some(&mut buf), Some(&mut needed))
    };
    if ok.is_err() {
        return Vec::new();
    }
    let units: Vec<u16> = buf[..(needed as usize).min(buf.len())]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    units
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn instance_id(set: HDEVINFO, data: &SP_DEVINFO_DATA) -> String {
    let mut buf = [0u16; 512];
    let mut needed = 0u32;
    if unsafe { SetupDiGetDeviceInstanceIdW(set, data, Some(&mut buf), Some(&mut needed)) }.is_err()
    {
        return String::new();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// 这台电脑上有别的（不是 Airhand 建的）MttVDD 设备
fn foreign_device() -> Result<bool> {
    unsafe {
        let set = Owned::new(SetupDiGetClassDevsW(
            Some(&GUID_DEVCLASS_DISPLAY),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT,
        )?);
        let mut i = 0;
        loop {
            let mut data = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInfo(*set, i, &mut data).is_err() {
                return Ok(false);
            }
            i += 1;
            let ids = string_property(*set, &data, SPDRP_HARDWAREID);
            if ids.iter().any(|id| id.eq_ignore_ascii_case(HARDWARE_ID))
                && !instance_id(*set, &data).eq_ignore_ascii_case(INSTANCE)
            {
                return Ok(true);
            }
        }
    }
}

/// 建设备节点（已经有了的话什么也不做）。返回是不是新建的
fn create_device() -> Result<bool> {
    unsafe {
        let set = Owned::new(SetupDiCreateDeviceInfoList(
            Some(&GUID_DEVCLASS_DISPLAY),
            None,
        )?);
        let mut data = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        match SetupDiCreateDeviceInfoW(
            *set,
            &HSTRING::from(INSTANCE),
            &GUID_DEVCLASS_DISPLAY,
            PCWSTR::null(),
            None,
            Default::default(),
            Some(&mut data),
        ) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_DEVINST_ALREADY_EXISTS.to_hresult() => return Ok(false),
            Err(e) => return Err(e).context("creating the virtual display device"),
        }
        // SPDRP_HARDWAREID 是两个 NUL 结尾的 REG_MULTI_SZ
        let ids: Vec<u8> = wide(HARDWARE_ID)
            .into_iter()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        SetupDiSetDeviceRegistryPropertyW(*set, &mut data, SPDRP_HARDWAREID, Some(&ids))?;
        SetupDiCallClassInstaller(DIF_REGISTERDEVICE, *set, Some(&data))
            .context("registering the virtual display device")?;
        Ok(true)
    }
}

fn remove_device() -> Result<()> {
    let (set, data) = open()?;
    unsafe { SetupDiCallClassInstaller(DIF_REMOVE, *set, Some(&data)) }
        .context("removing the virtual display device")
}

fn driver_key() -> Option<String> {
    let (set, data) = open().ok()?;
    let key = string_property(*set, &data, SPDRP_DRIVER)
        .into_iter()
        .next()?;
    Some(format!(r"SYSTEM\CurrentControlSet\Control\Class\{key}"))
}

fn driver_value(name: &str) -> Option<String> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(driver_key()?, KEY_READ)
        .and_then(|k| k.get_value::<String, _>(name))
        .ok()
}

fn set_driver_value(name: &str, value: &str) -> Result<()> {
    let key = driver_key().context("finding the virtual display driver key")?;
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(key, KEY_READ | KEY_WRITE)?
        .set_value(name, &value)?;
    Ok(())
}

/// Windows 10 的 dxgkrnl 在虚拟显示适配器启动时会比对 PnP/INF 版本和系统的
/// IndirectKmd.sys 版本（10.0.19041.x）。26.x 驱动的 INF 版本主版本号 >= 21 时，
/// 微软只对 Intel/AMD/Qualcomm 放行版本不一致，虚拟显示驱动（Microsoft 厂商）会被
/// 以 0xC0000182 拒绝启动，表现就是驱动显示在线但一块虚拟屏也出不来（上游 issue
/// #486 的调试结论）。把设备类键里的 DriverVersion 改成旧版同样的 11.x 可绕过这个
/// 检查；真实版本另存到 RECORD 的 DriverRealVersion，供功能判断和诊断使用。
const COMPAT_VERSION: &str = "11.30.4.434";

fn version_major(version: &str) -> u32 {
    version
        .split('.')
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn real_version() -> Option<String> {
    let current = driver_value("DriverVersion")?;
    if version_major(&current) >= 21 {
        return Some(current);
    }
    let stored = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(RECORD, KEY_READ)
        .and_then(|k| k.get_value::<String, _>("DriverRealVersion"))
        .ok();
    stored
        .filter(|v| version_major(v) >= 21)
        .or(Some(current))
}

/// 把 26.x 的类键 DriverVersion 和 INF 文件里的 DriverVer 改成 Win10 能接受的 11.x；
/// 返回这次是否做了修改。
///
/// 只改类键不够：Windows 10 的 PnP 在设备启动时还会从 INF（DriverStore 里的副本和
/// Windows\INF\oemXX.inf）读回 DriverVer，下一次启动又会把 26.x 填回去。INF 文件
/// 本身是 SYSTEM 可写的（驱动包已经在 driver store 里装好，启动时不重新校验哈希）。
pub(super) fn ensure_compat() -> bool {
    let mut changed = false;
    if let Some(current) = driver_value("DriverVersion")
        && version_major(&current) >= 21
    {
        if let Ok((record, _)) = RegKey::predef(HKEY_LOCAL_MACHINE).create_subkey(RECORD) {
            let _ = record.set_value("DriverRealVersion", &current);
        }
        match set_driver_value("DriverVersion", COMPAT_VERSION) {
            Ok(()) => {
                info!(
                    version = %current,
                    compat = COMPAT_VERSION,
                    "patched the virtual display PnP version so Windows 10 starts it"
                );
                changed = true;
            }
            Err(e) => {
                warn!(version = %current, "can't patch the virtual display PnP version: {e:#}");
            }
        }
    }
    if patch_installed_infs() {
        changed = true;
    }
    changed
}

/// 把已安装的虚拟显示驱动 INF（Windows\INF\oemXX.inf 和 DriverStore 里的副本）的
/// DriverVer 版本从 26.x 改成 11.x。只改版本号，日期和其余内容保持原样。
fn patch_installed_infs() -> bool {
    let mut changed = false;
    if let Some(inf) = driver_value("InfPath") {
        let path = Path::new(r"C:\Windows\INF").join(&inf);
        if patch_inf_version(&path) {
            info!(path = %path.display(), compat = COMPAT_VERSION, "patched the installed INF driver version");
            changed = true;
        }
    }
    if let Ok(entries) = std::fs::read_dir(r"C:\Windows\System32\DriverStore\FileRepository") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !name.starts_with("mttvdd.inf_amd64") {
                continue;
            }
            if let Ok(files) = std::fs::read_dir(entry.path()) {
                for file in files.flatten() {
                    if file.file_name().to_string_lossy().eq_ignore_ascii_case("mttvdd.inf")
                        && patch_inf_version(&file.path())
                    {
                        info!(path = %file.path().display(), compat = COMPAT_VERSION, "patched the driver store INF driver version");
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

fn patch_inf_version(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let utf16 = bytes.starts_with(&[0xFF, 0xFE]);
    let text = if utf16 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let mut patched = String::with_capacity(text.len() + 8);
    let mut changed = false;
    for piece in text.split_inclusive('\n') {
        let body = piece.strip_suffix('\n').unwrap_or(piece);
        let (body, ending) = match body.strip_suffix('\r') {
            Some(body) => (body, if piece.ends_with('\n') { "\r\n" } else { "" }),
            None => (body, if piece.ends_with('\n') { "\n" } else { "" }),
        };
        let trimmed = body.trim_start();
        if trimmed.starts_with("DriverVer")
            && let Some(comma) = body.rfind(',')
        {
            let version = body[comma + 1..].trim();
            if version_major(version) >= 21
                && let Some(at) = body.rfind(version)
            {
                patched.push_str(&body[..at]);
                patched.push_str(COMPAT_VERSION);
                patched.push_str(&body[at + version.len()..]);
                patched.push_str(ending);
                changed = true;
                continue;
            }
        }
        patched.push_str(piece);
    }
    if !changed {
        return false;
    }
    let mut out = Vec::with_capacity(patched.len() * 2 + 2);
    if utf16 {
        out.extend_from_slice(&[0xFF, 0xFE]);
        for unit in patched.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
    } else {
        out.extend_from_slice(patched.as_bytes());
    }
    if std::fs::write(path, &out).is_ok() {
        return true;
    }
    // 安装程序是管理员身份跑的，DriverStore 里的 INF 归 SYSTEM 所有、管理员只有读权限；
    // 先把所有者/写权限拿过来再写一次。服务以 SYSTEM 运行时第一次就能写。
    if unlock_driver_store_file(path) && std::fs::write(path, &out).is_ok() {
        return true;
    }
    warn!(path = %path.display(), "can't patch the installed INF driver version");
    false
}

fn unlock_driver_store_file(path: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let file = path.to_string_lossy().into_owned();
    for args in [
        ["/f", file.as_str(), "/a", ""],
        [file.as_str(), "/grant", "*S-1-5-32-544:F", ""],
    ] {
        let program = if args[0] == "/f" { "takeown" } else { "icacls" };
        let args: Vec<&str> = args.into_iter().filter(|a| !a.is_empty()).collect();
        let _ = Command::new(program)
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    true
}

/// 装着的虚拟显示驱动真实版本（诊断用）。
pub(super) fn version() -> Option<String> {
    real_version()
}

/// 用户可能只更新了程序，没同意安装驱动。内置驱动是 26.12.2 发布包，INF 版本号
/// 26.12.3.88：它已经有每块虚拟屏独立的交换链处理线程，又没有 26.12.3.103 那批
/// IddCx 1.11 改动（那个版本在 Windows 10 19045 上一块虚拟屏也报告不出来，见上游
/// issue #541）。25.7.23 只有一个交换链线程，多块屏会串成一块画面、鼠标也错位，
/// 不算支持布局。
pub(super) fn supports_layout() -> bool {
    real_version().is_some_and(|v| layout_driver(&v))
}

fn layout_driver(version: &str) -> bool {
    let mut parts = version.split('.').map(str::parse::<u16>);
    let [Some(Ok(a)), Some(Ok(b)), Some(Ok(c)), Some(Ok(d)), None] =
        std::array::from_fn(|_| parts.next())
    else {
        return false;
    };
    [a, b, c, d] >= [26, 12, 3, 88]
}

/// 安装包里 INF 的 DriverVer 版本号（INF 通常是 UTF-16LE）。
fn inf_driver_version(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("DriverVer") {
            let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
            let version = rest.split(',').last()?.trim();
            if version.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
                && version.contains('.')
            {
                return Some(version.to_string());
            }
        }
    }
    None
}

/// 用户在 Windows 的"要安装这个设备软件吗"里选了不安装（或者关掉了它）
fn declined(e: &windows::core::Error) -> bool {
    // ERROR_AUTHENTICODE_TRUST_NOT_ESTABLISHED、ERROR_AUTHENTICODE_PUBLISHER_NOT_TRUSTED（SetupAPI 的错误码）
    const NOT_TRUSTED: [u32; 2] = [0xE000_0242, 0xE000_0243];
    e.code() == ERROR_CANCELLED.to_hresult() || NOT_TRUSTED.contains(&(e.code().0 as u32))
}

/// `--install-vdd`：装上（升级）驱动，建好设备并停用它（见模块说明）。`inf`：安装目录里的 `vdd\MttVDD.inf`。
/// 要管理员权限；Windows 可能会弹出确认框，所以由安装程序在前台调用
pub fn install(inf: &Path) -> Result<Installed> {
    ensure!(elevated(), "administrator rights are needed");
    ensure!(inf.is_file(), "{} is missing", inf.display());
    if foreign_device()? {
        info!("another Virtual Display Driver device is installed, leaving it alone");
        return Ok(Installed::Foreign);
    }
    // 设置文件先写好：设备第一次启动时就读到它
    write_settings(
        &Profile {
            mode: Mode::default(),
            primary: None,
            layout: vec![],
        },
        gpu::DEFAULT,
    )?;
    let dir = settings_dir();
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .create_subkey(DRIVER_KEY)
        .and_then(|(k, _)| k.set_value("VDDPATH", &dir.as_os_str()))
        .context("writing the driver's settings path")?;
    let created = create_device()?;
    if created {
        // 还没有驱动的时候就停用：装好驱动之后不会先冒出一块显示器
        if let Err(e) = set_enabled(false) {
            info!("can't disable the virtual display before installing the driver: {e:#}");
        }
    }
    let mut reboot = BOOL::default();
    let r = unsafe {
        UpdateDriverForPlugAndPlayDevicesW(
            None,
            &HSTRING::from(HARDWARE_ID),
            &HSTRING::from(inf),
            // 内置驱动 26.12.3 升级到 25.7.23 是降级；不加 FORCE 时 Windows 会
            // 认为 DriverStore 里的 26.12.3 更新而保留它（ERROR_NO_MORE_ITEMS），
            // 设备仍然用坏掉的新驱动。强制绑定安装包里的驱动，保证版本一致。
            INSTALLFLAG_FORCE,
            Some(&mut reboot),
        )
    };
    match r {
        Ok(()) => {}
        // 驱动库里已经有同版或更新的驱动，设备用的就是它
        Err(e) if e.code() == ERROR_NO_MORE_ITEMS.to_hresult() => {}
        Err(e) => {
            if created {
                let _ = remove_device();
            }
            if declined(&e) {
                info!("the user declined the virtual display driver");
                return Ok(Installed::Declined);
            }
            return Err(e).context("installing the virtual display driver");
        }
    }
    // 设备和驱动已经装上了，先把安装记录写好；停用失败也要让服务能接管，不能留下半装状态。
    let (record, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .create_subkey(RECORD)
        .context("recording the virtual display")?;
    record.set_value("Instance", &INSTANCE)?;
    // 记住安装的真实版本（26.x 的类键版本马上会被改成 Win10 兼容的 11.x）。
    let actual = driver_value("DriverVersion");
    let expected = inf_driver_version(inf);
    let real = if actual.as_deref().is_some_and(|v| version_major(v) >= 21) {
        actual
    } else if expected.as_deref().is_some_and(layout_driver) {
        expected
    } else {
        actual
    };
    if let Some(real) = real {
        let _ = record.set_value("DriverRealVersion", &real);
    }
    ensure_compat();
    if let Err(e) = set_enabled(false) {
        warn!("can't disable the virtual display after installing the driver: {e:#}");
    }
    if reboot.as_bool() {
        warn!("Windows needs a restart to finish installing the virtual display driver");
    }
    info!(inf = ?driver_value("InfPath"), "the virtual display driver is installed");
    Ok(Installed::Done)
}

/// `--uninstall-vdd`：删掉 Airhand 装的设备、驱动和设置（卸载时用户勾选了的话）。不是 Airhand 装的什么也不动
pub fn uninstall() -> Result<()> {
    ensure!(elevated(), "administrator rights are needed");
    if !recorded() {
        info!("Airhand didn't install a virtual display driver, nothing to remove");
        return Ok(());
    }
    super::recover();
    let inf = driver_value("InfPath");
    if devnode().is_some() {
        remove_device()?;
    }
    if let Some(inf) = inf {
        let ok =
            unsafe { SetupUninstallOEMInfW(&HSTRING::from(inf.as_str()), SUOI_FORCEDELETE, None) };
        if !ok.as_bool() {
            warn!(
                inf,
                "can't remove the virtual display driver from the driver store"
            );
        }
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Ok(k) = hklm.open_subkey_with_flags(DRIVER_KEY, KEY_READ | KEY_WRITE) {
        let _ = k.delete_value("VDDPATH");
        let empty = k.enum_values().next().is_none() && k.enum_keys().next().is_none();
        drop(k);
        if empty {
            let _ = hklm.delete_subkey(DRIVER_KEY);
            let _ = hklm.delete_subkey(r"SOFTWARE\MikeTheTech");
        }
    }
    let dir = settings_dir();
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(&dir)
    {
        warn!("can't remove {}: {e}", dir.display());
    }
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    match hklm.delete_subkey_all(RECORD) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => bail!("can't delete {RECORD}: {e}"),
        _ => {}
    }
    info!("the virtual display driver is removed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_capability_requires_per_monitor_driver() {
        assert!(!layout_driver("11.30.4.434"));
        assert!(!layout_driver("26.12.3.87"));
        assert!(!layout_driver("27.0.0"));
        assert!(!layout_driver("26.12.3.88.x"));
        assert!(layout_driver("26.12.3.88"));
        assert!(layout_driver("26.12.3.103"));
        assert!(layout_driver("27.1.1.0"));
    }

    /// 想要的分辨率排第一（驱动把第一个当作首选），常见的分辨率不重复，没有全局的刷新率
    #[test]
    fn settings_put_the_wanted_mode_first() {
        let settings_xml = |mode, gpu: &str, primary| {
            settings_xml(
                &Profile {
                    mode,
                    primary,
                    layout: vec![],
                },
                gpu,
            )
        };
        let xml = settings_xml(
            Mode {
                width: 2560,
                height: 1440,
                hz: 144,
            },
            "GPU & <test>",
            None,
        );
        assert!(xml.contains("<friendlyname>GPU &amp; &lt;test&gt;</friendlyname>"));
        let first = xml.find("<width>").unwrap();
        assert!(xml[first..].starts_with("<width>2560</width>\n            <height>1440</height>\n            <refresh_rate>144</refresh_rate>\n            <refresh_rate>60</refresh_rate>"));
        assert_eq!(
            xml.matches("<width>2560</width>\n            <height>1440</height>")
                .count(),
            1
        );
        assert_eq!(xml.matches("<width>").count(), COMMON.len() * 2);
        assert!(!xml.contains("g_refresh_rate"));
        assert!(xml.contains("<count>1</count>"));
        // XML 注释里不能有 --
        assert!(!xml.replace("<!--", "").replace("-->", "").contains("--"));
        let plain = settings_xml(Mode::default(), gpu::DEFAULT, None);
        assert!(plain.contains("<friendlyname>default</friendlyname>"));
        assert_eq!(
            plain.matches("<refresh_rate>60</refresh_rate>").count(),
            COMMON.len() * 2
        );
        let rotated = settings_xml(
            Mode {
                width: 1080,
                height: 2400,
                hz: 60,
            },
            gpu::DEFAULT,
            Some(Mode {
                width: 3200,
                height: 2000,
                hz: 120,
            }),
        );
        assert!(rotated.contains("<width>2400</width>\n            <height>1080</height>"));
        assert!(rotated.contains("<width>3200</width>\n            <height>2000</height>"));
        let portrait = settings_xml(
            Mode {
                width: 1080,
                height: 1920,
                hz: 60,
            },
            gpu::DEFAULT,
            None,
        );
        assert_eq!(
            portrait
                .matches("<width>1920</width>\n            <height>1080</height>")
                .count(),
            1
        );
    }

    #[test]
    fn all_outputs_share_one_deduplicated_mode_table() {
        let monitor = |width, height| VirtualMonitor {
            settings: airhand_proto::session::VirtualDisplaySettings {
                width,
                height,
                ..Default::default()
            },
            position: Default::default(),
        };
        let profile = Profile {
            mode: Mode::default(),
            primary: None,
            layout: vec![
                monitor(1920, 1080),
                monitor(1260, 2380),
                monitor(1260, 2380),
            ],
        };
        let xml = settings_xml(&profile, gpu::DEFAULT);
        assert!(xml.contains("<count>3</count>"));
        assert_eq!(xml.matches("<width>1260</width>").count(), 1);
        assert!(profile.supports(&[monitor(2380, 1260), monitor(1080, 1920)]));
        assert!(!profile.supports(&[monitor(1280, 720); 4]));
        assert!(!profile.supports(&[monitor(1000, 1000)]));
    }
}
