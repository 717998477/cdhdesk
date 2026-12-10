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
        for c in 'C'..='Z' {
            let root = format!("{c}:\\");
            if std::path::Path::new(&root).exists() {
                out.push(LocalDisk {
                    name: format!("{c}:"),
                });
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}
