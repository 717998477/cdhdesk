//! 主窗口关掉就销毁，托盘记住最后一次普通窗口的大小。用逻辑像素，换了显示缩放也不用再调。

use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use tauri::{AppHandle, LogicalSize, Manager, PhysicalSize, Window};

use crate::{AppState, EXITING, config, fullscreen};

pub const MIN: LogicalSize<u32> = LogicalSize::new(780, 540);
const DEFAULT: LogicalSize<u32> = LogicalSize::new(1240, 820);

pub struct WindowSize {
    path: Option<PathBuf>,
    current: LogicalSize<u32>,
    saved: LogicalSize<u32>,
}

fn valid(size: &LogicalSize<u32>) -> bool {
    (MIN.width..=16384).contains(&size.width) && (MIN.height..=16384).contains(&size.height)
}

impl WindowSize {
    fn load(path: Option<PathBuf>) -> Self {
        let current = path
            .as_ref()
            .and_then(|p| {
                let file = std::fs::File::open(p).ok()?;
                serde_json::from_reader(file.take(256)).ok()
            })
            .filter(valid)
            .unwrap_or(DEFAULT);
        Self {
            path,
            current,
            saved: current,
        }
    }

    fn remember(&mut self, size: PhysicalSize<u32>, scale: f64) {
        let size = size.to_logical(scale);
        if valid(&size) {
            self.current = size;
        }
    }

    fn save(&mut self) -> anyhow::Result<()> {
        if self.current != self.saved
            && let Some(path) = &self.path
        {
            config::write_atomic(path, &serde_json::to_vec(&self.current)?)?;
            self.saved = self.current;
        }
        Ok(())
    }
}

/// 第一次建窗才读文件。关掉后马上重开时，后台可能还没写完，以内存里的值为准。
pub fn initial(app: &AppHandle) -> LogicalSize<f64> {
    let state = app.state::<AppState>();
    let size = state.console_size.get_or_init(|| {
        Mutex::new(WindowSize::load(
            crate::user_file(app, "window-size.json").ok(),
        ))
    });
    size.lock().unwrap().current.cast()
}

/// 拖动边框期间只更新内存。最大化和全屏的尺寸不是用户调的，最小化时甚至可能是 0。
pub fn resized(window: &Window, size: PhysicalSize<u32>) {
    if matches!(window.is_minimized(), Ok(false))
        && matches!(window.is_maximized(), Ok(false))
        && matches!(fullscreen::is_on(window), Ok(false))
        && let Ok(scale) = window.scale_factor()
        && let Some(state) = window.state::<AppState>().console_size.get()
    {
        state.lock().unwrap().remember(size, scale);
    }
}

/// 关窗和退出共用一把锁，退出时等最后一次写完。卸载过程中不能重新生成文件。
pub fn save(app: &AppHandle) {
    if !EXITING.load(Ordering::Acquire)
        && let Some(state) = app.state::<AppState>().console_size.get()
        && let Err(e) = state.lock().unwrap().save()
    {
        tracing::warn!("can't save the main window size: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_last_normal_size_across_reopens_and_restarts() {
        let dir = std::env::temp_dir().join(format!("airhand-size-{}", rand::random::<u64>()));
        let path = dir.join("window-size.json");
        let mut size = WindowSize::load(Some(path.clone()));
        assert_eq!(size.current, DEFAULT);
        size.save().unwrap();
        assert!(!path.exists());

        size.remember(PhysicalSize::new(1600, 900), 1.);
        size.remember(PhysicalSize::new(1500, 1050), 1.5);
        size.remember(PhysicalSize::new(0, 0), 1.);
        let expected = LogicalSize::new(1000, 700);
        assert_eq!(size.current, expected);
        assert!(!path.exists());
        size.save().unwrap();
        assert_eq!(WindowSize::load(Some(path.clone())).current, expected);

        for bad in [
            r#"{"width":1,"height":600}"#,
            r#"{"width":999999,"height":600}"#,
            "{",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(WindowSize::load(Some(path.clone())).current, DEFAULT);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
