//! 把被控端共享的盘挂成本机的盘符（远程磁盘）。
//!
//! 只有 Windows 能挂（WinFsp，见 windows）；别的平台进不来（DiskMounter::mount 直接报错），
//! 网页版、Android 没有这个（Setup::mount 是 None）。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use airhand_link::console::{DiskMounter, MountInfo};
use airhand_link::controller::disk::DiskClient;
use airhand_proto::disk::DiskRoot;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
type Mounted = windows::Mounted;

#[cfg(not(windows))]
struct Mounted {
    letter: String,
    root: String,
    read_only: bool,
}

#[cfg(not(windows))]
impl Mounted {
    fn unmount(&mut self) {}
}

/// 本进程共用的挂载管理器（控制台断开也留着，盘符跟着会话走）
static MOUNTER: OnceLock<Arc<Mounter>> = OnceLock::new();

pub fn mounter() -> Option<Arc<dyn DiskMounter>> {
    let m = MOUNTER.get_or_init(|| Arc::new(Mounter::default()));
    Some(m.clone())
}

#[derive(Default)]
pub struct Mounter {
    /// 一个会话可以同时挂好几个盘：键是（会话，共享根的标签）
    mounts: Mutex<HashMap<(u32, String), Mounted>>,
}

impl DiskMounter for Mounter {
    fn mount(
        &self,
        sid: u32,
        disk: DiskClient,
        root: DiskRoot,
        letter: Option<String>,
        read_only: bool,
    ) -> Result<MountInfo, String> {
        #[cfg(windows)]
        {
            let root_name = root.name.clone();
            let key = (sid, root_name.clone());
            let mut mounts = self.mounts.lock().unwrap();
            // 同一个根再挂一次就换掉旧的，别的盘不动（卸在别的线程做，等它退出不会卡住界面）
            if let Some(mut old) = mounts.remove(&key) {
                std::thread::spawn(move || old.unmount());
            }
            let mounted = windows::mount(disk, root.clone(), letter, read_only)?;
            let letter_now = mounted.letter.clone();
            let read_only_now = mounted.read_only;
            mounts.insert(key, mounted);
            drop(mounts);
            // 本机盘表变了：反向共享要重算（挂上来的远程盘不能再被共享出去）
            crate::share_local_disks();
            Ok(MountInfo {
                sid,
                letter: letter_now,
                root: root_name,
                read_only: read_only_now,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (sid, disk, root, letter, read_only);
            Err("只有 Windows 桌面版能把对方的盘挂成本机的盘符".into())
        }
    }

    fn unmount(&self, sid: u32) -> Result<(), String> {
        let mut mounts = self.mounts.lock().unwrap();
        let keys: Vec<_> = mounts.keys().filter(|(s, _)| *s == sid).cloned().collect();
        for key in keys {
            let removed = mounts.remove(&key);
            if let Some(mut m) = removed {
                std::thread::spawn(move || m.unmount());
            }
        }
        drop(mounts);
        // 等盘符真的摘掉之后再重算共享表（不然它还在"本机的盘"里）
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            crate::share_local_disks();
        });
        Ok(())
    }

    fn unmount_root(&self, sid: u32, root: &str) -> Result<(), String> {
        if root.is_empty() {
            return self.unmount(sid);
        }
        let mut mounts = self.mounts.lock().unwrap();
        for key in [(sid, root.to_string())] {
            let removed = mounts.remove(&key);
            if let Some(mut m) = removed {
                std::thread::spawn(move || m.unmount());
            }
        }
        drop(mounts);
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            crate::share_local_disks();
        });
        Ok(())
    }

    fn letters(&self) -> Vec<String> {
        let mounts = self.mounts.lock().unwrap();
        mounts.values().map(|m| m.letter.clone()).collect()
    }

    fn mounts(&self, sid: u32) -> Vec<MountInfo> {
        let mounts = self.mounts.lock().unwrap();
        mounts
            .iter()
            .filter(|((s, _), _)| *s == sid)
            .map(|(_, m)| MountInfo {
                sid,
                letter: m.letter.clone(),
                root: m.root.clone(),
                read_only: m.read_only,
            })
            .collect()
    }

    fn closed(&self, sid: u32) {
        // 设置里勾了"退出远程后保留磁盘"就留着；默认是断开就卸
        if crate::config::settings_now().keep_disks {
            return;
        }
        let _ = self.unmount(sid);
    }
}

/// 启动时（还没挂任何远程盘）这台机器本来有哪些盘：反向共享只认真实盘，挂上来的远程盘不算
static REAL: OnceLock<Vec<String>> = OnceLock::new();

/// 记下真实的盘符表（启动时调一次）
pub fn remember_real_drives() {
    let _ = REAL.set(
        airhand_link::disk::local_roots()
            .into_iter()
            .map(|(label, _)| label)
            .collect(),
    );
}

/// 这个盘符是不是本机本来就有的盘（不是我们挂上来的远程盘）
pub fn is_real_drive(label: &str) -> bool {
    match REAL.get() {
        Some(list) => list.iter().any(|l| l.eq_ignore_ascii_case(label)),
        None => true,
    }
}

/// 本进程现在挂着的远程盘盘符（`"Y:"` 这样）：共享本机盘时要把它们排掉
pub fn our_letters() -> Vec<String> {
    mounter().map(|m| m.letters()).unwrap_or_default()
}

/// 反向共享：对方（控制端）把它的盘共享了过来——挂成本机的盘符，断开就卸
///
/// 由被控端会话在拿到对方共享的盘时调用（见 `airhand_link::host::on_remote_disk`）
pub fn attach_reverse(session_id: u64, disk: DiskClient) {
    #[cfg(windows)]
    windows::reverse(session_id, disk);
    #[cfg(not(windows))]
    {
        let _ = (session_id, disk);
    }
}
