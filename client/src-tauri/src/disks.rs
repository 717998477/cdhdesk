//! 本机有哪些盘（设置 → 本机里的"共享磁盘"要列出来给用户勾选）。
//!
//! 只有 Windows 有盘符：Linux / macOS 上返回空列表，界面不显示这一块。

/// 一个本机的盘
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDisk {
    /// 盘符，`"C:"` 这样
    pub name: String,
}

/// 本机的盘（Windows：C–Z 里存在的那些）
pub fn local() -> Vec<LocalDisk> {
    #[cfg(windows)]
    {
        let mut out = Vec::new();
        // 我们自己挂上来的远程盘（WinFsp 的盘符）不是"本机的盘"：不列出来，
        // 否则挂了对方的 C: 成一个 Z: 之后，反向共享里又冒出个 Z:，来回套娃
        let ours = crate::mount::our_letters();
        for c in 'C'..='Z' {
            let name = format!("{c}:");
            let root = format!("{c}:\\");
            if !std::path::Path::new(&root).exists() {
                continue;
            }
            if ours.iter().any(|l| l.eq_ignore_ascii_case(&name)) || !crate::mount::is_real_drive(&name) {
                continue;
            }
            out.push(LocalDisk { name });
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}
