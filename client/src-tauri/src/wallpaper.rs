//! 主页背景属于当前登录用户。主窗口的 WebView 每次都是新的，不能依赖它的 IndexedDB，
//! 也不能把个人照片交给 Windows 服务，或放进所有账户共享的安装目录。

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use airhand_link::Problem;
use anyhow::{Result, ensure};
use tauri::ipc::{InvokeBody, Request, Response};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const DEFAULT: &[u8] = b"smoke";

fn path(window: &tauri::WebviewWindow) -> Result<PathBuf, Problem> {
    if window.label() != crate::CONSOLE {
        return Err(Problem::NoSession);
    }
    #[cfg(windows)]
    {
        use tauri::Manager;
        let dir = window
            .path()
            .app_local_data_dir()
            .map_err(Problem::failed)?;
        Ok(dir.join("wallpaper"))
    }
    #[cfg(not(windows))]
    crate::config::path()
        .map(|p| p.with_file_name("wallpaper"))
        .ok_or_else(|| Problem::failed("no configuration directory"))
}

// 一个文件只存当前预设名或 WebView 缩放、重新编码的位图。只检查大小和签名，
// 解码仍在 WebView 内进行。没有自定义路径、原文件名或可执行的网页内容。
fn valid(data: &[u8]) -> bool {
    data.len() <= MAX_BYTES
        && (matches!(data, b"smoke" | b"aurora" | b"iris")
            || data.starts_with(b"\x89PNG\r\n\x1a\n")
            || (data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP")))
}

fn load(path: &Path) -> Result<Vec<u8>> {
    let file = match fs::File::open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(DEFAULT.to_vec()),
        other => other?,
    };
    let mut data = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
    ensure!(valid(&data), "invalid wallpaper");
    Ok(data)
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    ensure!(valid(data), "invalid wallpaper");
    if data == DEFAULT {
        return match fs::remove_file(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            other => Ok(other?),
        };
    }
    crate::config::write_atomic(path, data)
}

#[tauri::command]
pub(crate) async fn wallpaper_load(window: tauri::WebviewWindow) -> Result<Response, Problem> {
    let path = path(&window)?;
    tauri::async_runtime::spawn_blocking(move || load(&path))
        .await
        .map_err(Problem::failed)?
        .map(Response::new)
        .map_err(Problem::failed)
}

#[tauri::command]
pub(crate) async fn wallpaper_save(
    window: tauri::WebviewWindow,
    request: Request<'_>,
) -> Result<(), Problem> {
    let path = path(&window)?;
    let data = match request.body() {
        InvokeBody::Raw(bytes) if bytes.len() <= MAX_BYTES => bytes.clone(),
        _ => return Err(Problem::failed("invalid wallpaper payload")),
    };
    tauri::async_runtime::spawn_blocking(move || save(&path, &data))
        .await
        .map_err(Problem::failed)?
        .map_err(Problem::failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_survives_reopening_and_replaces_old_photos() {
        let dir = std::env::temp_dir().join(format!("airhand-wallpaper-{}", rand::random::<u64>()));
        let path = dir.join("wallpaper");
        assert_eq!(load(&path).unwrap(), DEFAULT);
        let webp = include_bytes!("../../src/components/smoke.webp");
        let png = include_bytes!("../icons/32x32.png");
        for data in [b"aurora".as_slice(), webp, png, b"iris"] {
            save(&path, data).unwrap();
            assert_eq!(load(&path).unwrap(), data);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        }
        assert!(save(&path, b"file:///photo.png").is_err());
        assert!(save(&path, b"<svg/>").is_err());
        assert_eq!(load(&path).unwrap(), b"iris");
        save(&path, DEFAULT).unwrap();
        save(&path, DEFAULT).unwrap();
        assert!(!path.exists());
        assert_eq!(load(&path).unwrap(), DEFAULT);
        fs::remove_dir(dir).unwrap();
    }
}
