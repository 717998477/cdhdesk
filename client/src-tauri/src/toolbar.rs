//! 悬浮条是当前登录用户的窗口偏好，不写入所有账户共用的被控端配置。

use std::io::Read;
use std::path::Path;

use airhand_link::Problem;
use serde::{Deserialize, Serialize};
use tauri::Manager;

const FILE: &str = "toolbar.json";

#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub(crate) struct Toolbar {
    edge: Edge,
    pinned: bool,
}

fn load(path: &Path) -> Option<Toolbar> {
    let file = std::fs::File::open(path).ok()?;
    serde_json::from_reader(file.take(256)).ok()
}

pub(crate) fn initial(app: &tauri::AppHandle) -> Toolbar {
    crate::user_file(app, FILE)
        .ok()
        .and_then(|path| load(&path))
        .unwrap_or_default()
}

fn save(path: &Path, toolbar: &Toolbar) -> anyhow::Result<()> {
    crate::config::write_atomic(path, &serde_json::to_vec(toolbar)?)
}

#[tauri::command]
pub(crate) async fn toolbar_save(
    window: tauri::WebviewWindow,
    toolbar: Toolbar,
) -> Result<(), Problem> {
    if window.label() != crate::CONSOLE {
        return Err(Problem::NoSession);
    }
    let path = crate::user_file(window.app_handle(), FILE)?;
    tauri::async_runtime::spawn_blocking(move || save(&path, &toolbar))
        .await
        .map_err(Problem::failed)?
        .map_err(Problem::failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_edge_and_pin_across_webviews() {
        let dir = std::env::temp_dir().join(format!("airhand-toolbar-{}", rand::random::<u64>()));
        let path = dir.join(FILE);
        assert_eq!(load(&path).unwrap_or_default().edge, Edge::Top);
        assert!(!Toolbar::default().pinned);
        for pinned in [true, false] {
            let toolbar = Toolbar {
                edge: Edge::Right,
                pinned,
            };
            save(&path, &toolbar).unwrap();
            assert_eq!(load(&path), Some(toolbar));
        }
        std::fs::write(&path, r#"{"edge":"invalid","pinned":true}"#).unwrap();
        assert!(load(&path).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
