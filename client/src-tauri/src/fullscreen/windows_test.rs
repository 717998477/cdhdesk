//! #383：单测里的模拟 Document 和单独的 WebView2 都没有 Tauri 自动切换窗口全屏的行为。
//! 在真实窗口里模拟单击，不连接远端、不移动系统鼠标。会短暂打开窗口并测试全屏按钮：
//! `cargo test --lib webview_fullscreen_stays_windowed -- --ignored`

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, ensure};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use windows::core::w;

// Tauri 初始化菜单需要 Common Controls v6。tauri-build 默认只给应用程序链接这个清单。
#[cfg(target_env = "msvc")]
#[link(name = "resource", kind = "static")]
unsafe extern "C" {}

const PAGE: &[u8] = br#"<!doctype html><script>
window.onpointerdown = async () => {
    try {
        await document.documentElement.requestFullscreen();
        await navigator.keyboard.lock();
        document.title = 'locked';
    } catch (e) { document.title = String(e); }
};
window.onload = () => document.title = 'ready';
</script>"#;

#[test]
#[ignore = "needs an interactive Windows desktop with WebView2"]
fn webview_fullscreen_stays_windowed() -> Result<()> {
    let app = tauri::Builder::default()
        .any_thread()
        .setup(|app| {
            app.wry_plugin(super::SeparateFullscreen);
            Ok(())
        })
        .register_uri_scheme_protocol("test", |_, _| {
            tauri::http::Response::builder()
                .header("Content-Type", "text/html")
                .body(PAGE)
                .unwrap()
        })
        .build(tauri::generate_context!())?;
    let dir = crate::ephemeral::new_dir();
    let data = dir.clone();
    let handle = app.handle().clone();
    let worker = std::thread::spawn(move || {
        let result = [crate::CONSOLE, "popout-test"]
            .into_iter()
            .try_for_each(|label| check_window(&handle, &data, label));
        for window in handle.webview_windows().values() {
            let _ = window.destroy();
        }
        handle.exit(0);
        result
    });
    app.run_return(|_, event| {
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
        }
    });
    crate::ephemeral::remove_with_retry(&dir, Duration::from_secs(3));
    worker.join().unwrap()
}

fn check_window(app: &AppHandle, dir: &Path, label: &str) -> Result<()> {
    let (tx, rx) = mpsc::channel();
    let click_error = tx.clone();
    let window = WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::CustomProtocol("test://localhost/".parse()?),
    )
    .skip_taskbar(true)
    .decorations(label != crate::CONSOLE)
    .inner_size(640., 480.)
    .data_directory(dir.to_owned())
    .incognito(true)
    .on_document_title_changed(move |_, title| {
        let _ = tx.send(title);
    })
    .build()?;
    let wait = |expected: &str| -> Result<()> {
        let title = rx.recv_timeout(Duration::from_secs(8))?;
        ensure!(
            title == expected,
            "{label}: expected {expected}, got {title}"
        );
        Ok(())
    };
    wait("ready")?;
    let bounds = || Ok::<_, tauri::Error>((window.outer_position()?, window.outer_size()?));
    let before = bounds()?;
    window.with_webview(move |wv| {
        if let Err(e) = click(wv) {
            let _ = click_error.send(format!("WebView2 click failed: {e}"));
        }
    })?;
    wait("locked")?;
    ensure!(
        !window.is_fullscreen()? && bounds()? == before,
        "{label} changed on click"
    );

    // 网页已全屏时仍能显式让窗口全屏。反过来，网页退锁也不该替界面切换窗口状态。
    let toggle = |on| {
        if label == crate::CONSOLE {
            crate::set_fullscreen(window.clone(), on)
        } else {
            crate::popout_set_fullscreen(app.clone(), label.to_owned(), on)
        }
    };
    toggle(true)?;
    ensure!(
        window.is_fullscreen()?,
        "{label} could not enter fullscreen"
    );
    window.eval(
        "navigator.keyboard.unlock();
         document.exitFullscreen().then(() => document.title = 'released')",
    )?;
    wait("released")?;
    ensure!(window.is_fullscreen()?, "{label} changed on unlock");
    toggle(false)?;
    ensure!(
        !window.is_fullscreen()?,
        "{label} could not leave fullscreen"
    );
    Ok(())
}

fn click(wv: tauri::webview::PlatformWebview) -> windows::core::Result<()> {
    // SAFETY: 在 WebView2 所在的主线程调用，参数是静态字符串，不保留控制器。
    unsafe {
        let view = wv.controller().CoreWebView2()?;
        for event in [
            w!(r#"{"type":"mousePressed","x":30,"y":30,"button":"left","clickCount":1}"#),
            w!(r#"{"type":"mouseReleased","x":30,"y":30,"button":"left","clickCount":1}"#),
        ] {
            view.CallDevToolsProtocolMethod(w!("Input.dispatchMouseEvent"), event, None)?;
        }
    }
    Ok(())
}
