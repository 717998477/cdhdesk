//! 被控端系统负载采样：把"卡"落在一个能验证的数字上。
//!
//! 只看采集日志，能确定的是"DWM 每秒只给几张新画面"，但分不出是软件合成自己被 CPU 饿着、
//! 是我们自己的编码/读回占了太多、还是机器上别的程序（Defender、更新、浏览器……）在抢。
//! 每 2 秒在 `stream.log` 里记一行 `sys:`，卡顿发生时直接对照：
//!
//! ```text
//! sys: 4 核｜整机 97%｜本程序 34%｜dwm 41%｜其他最多 MsMpEng.exe 15%、explorer.exe 4%｜可用内存 320/8192 MB
//! ```
//!
//! 百分比都是整机口径（Task Manager 的"总利用率"），本程序 + dwm + 其他 加起来等于整机。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessTimes, GetSystemTimes, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

fn ft(v: FILETIME) -> u64 {
    ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64
}

fn proc_cpu(h: HANDLE) -> Option<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(ft(kernel) + ft(user))
}

fn proc_cpu_of(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let cpu = proc_cpu(h);
        let _ = CloseHandle(h);
        cpu
    }
}

/// (全部核的总时间, 其中空闲)；GetSystemTimes 的 kernel 时间包含 idle
fn system_cpu() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some((ft(kernel) + ft(user), ft(idle)))
}

pub struct Vitals {
    at: Option<Instant>,
    idle: u64,
    total: u64,
    self_cpu: u64,
    /// pid → (进程名, 上次的 CPU 时间)
    procs: HashMap<u32, (String, u64)>,
    cores: usize,
    mem_total_mb: u64,
    mem_avail_mb: u64,
}

impl Vitals {
    pub fn new() -> Self {
        let mut si = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut si) };
        Self {
            at: None,
            idle: 0,
            total: 0,
            self_cpu: 0,
            procs: HashMap::new(),
            cores: si.dwNumberOfProcessors.max(1) as usize,
            mem_total_mb: 0,
            mem_avail_mb: 0,
        }
    }

    /// 距上次采样满 `gap` 时采一次并返回要写进日志的一行；没到时间或取不到数返回 None
    pub fn every(&mut self, gap: Duration) -> Option<String> {
        let first = self.at.is_none();
        if self.at.is_some_and(|t| t.elapsed() < gap) {
            return None;
        }
        let (total, idle) = system_cpu()?;
        let now_self = proc_cpu(unsafe { GetCurrentProcess() })?;
        self.at = Some(Instant::now());
        let d_total = total.saturating_sub(self.total);
        let d_idle = idle.saturating_sub(self.idle);
        let d_self = now_self.saturating_sub(self.self_cpu);
        self.total = total;
        self.idle = idle;
        self.self_cpu = now_self;

        let me = unsafe { GetCurrentProcessId() };
        let mut procs: HashMap<u32, (String, u64)> = HashMap::new();
        let mut used: Vec<(String, u64)> = Vec::new();
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut e = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                let mut more = Process32FirstW(snap, &mut e).is_ok();
                while more {
                    let pid = e.th32ProcessID;
                    if pid != 0 && pid != me {
                        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                        let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                        if let Some(cpu) = proc_cpu_of(pid) {
                            if let Some((_, prev)) = self.procs.get(&pid) {
                                let d = cpu.saturating_sub(*prev);
                                if d > 0 {
                                    used.push((name.clone(), d));
                                }
                            }
                            procs.insert(pid, (name, cpu));
                        }
                    }
                    more = Process32NextW(snap, &mut e).is_ok();
                }
                let _ = CloseHandle(snap);
            }
        }
        self.procs = procs;

        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_ok() {
            self.mem_total_mb = ms.ullTotalPhys / (1024 * 1024);
            self.mem_avail_mb = ms.ullAvailPhys / (1024 * 1024);
        }
        if first || d_total == 0 {
            return None;
        }
        let pct = |v: u64| (v as f64 * 100.0 / d_total as f64).round() as u64;
        let whole = pct(d_total.saturating_sub(d_idle));
        let me_pct = pct(d_self);
        let mut dwm = 0u64;
        let mut others: HashMap<String, u64> = HashMap::new();
        for (name, d) in used {
            if name == "dwm.exe" {
                dwm += d;
            } else {
                *others.entry(name).or_default() += d;
            }
        }
        let mut rest: Vec<(String, u64)> = others.into_iter().collect();
        rest.sort_by(|a, b| b.1.cmp(&a.1));
        let rest_txt = if rest.is_empty() {
            "无".to_string()
        } else {
            rest.iter()
                .take(3)
                .map(|(name, d)| format!("{name} {}%", pct(*d)))
                .collect::<Vec<_>>()
                .join("、")
        };
        Some(format!(
            "sys: {} 核｜整机 {whole}%｜本程序 {me_pct}%｜dwm {}%｜其他最多 {rest_txt}｜可用内存 {}/{} MB",
            self.cores,
            pct(dwm),
            self.mem_avail_mb,
            self.mem_total_mb
        ))
    }
}
