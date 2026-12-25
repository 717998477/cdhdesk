//! 弹出窗口：控制台把对方的一个显示器放到单独的窗口里（多屏，见界面的 `client/src/lib/popout.ts`）。
//! 本机也有好几个显示器时，一个窗口放一个显示器，各自全屏。
//!
//! 界面用 `window.open("about:blank#popout-…")` 打开。Tauri 默认不让网页开新窗口，控制台窗口的
//! `on_new_window`（[`on_new_window`]）把它建成一个普通的 Tauri 窗口，和控制台共用同一个 WebView 环境：
//! 两边的网页互相能访问，窗口里的东西都由控制台建、控制台管（画面也还是控制台的 Worker 画的，
//! 不用另外连一次对方）。
//!
//! 网址 # 后面是界面选好的窗口 label：之后全屏、关闭都由控制台按它调这里的命令
//! （Windows 的网页全屏和窗口全屏分开处理，见 [`crate::fullscreen`]；`window.close()` 在 macOS 上没有反应，
//! 在 Linux 上只关掉网页、留下空窗口）。
//!
//! 显示器弹窗带系统标题栏。远程应用的画面本身已有标题栏，直接作为无边框的本地顶层窗口。

use tauri::webview::{Color, NewWindowFeatures, NewWindowResponse};
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tracing::warn;

/// 弹出窗口的 label 都以它开头（界面在网址的 # 后面给出完整的 label）
pub(crate) const PREFIX: &str = "popout-";
const APP_PREFIX: &str = "popout-app-";
/// 新窗口占它所在显示器可用区域的多少
const SHARE: f64 = 0.8;

/// 只为 `about:blank#popout-…` 创建窗口。“关于”里的项目链接交给系统浏览器，其他地址一律拒绝。
pub fn on_new_window(
    app: &AppHandle,
    url: Url,
    features: NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    if url.as_str() == "https://github.com/sqlpxc/airhand" {
        crate::update::open_url(url.as_str());
        return NewWindowResponse::Deny;
    }
    let Some(label) = label_of(&url) else {
        warn!(%url, "refusing to open a window");
        return NewWindowResponse::Deny;
    };
    if app.get_webview_window(&label).is_some() {
        warn!(label, "popout window already exists");
        return NewWindowResponse::Deny;
    }
    let application = label.starts_with(APP_PREFIX);
    let (min_w, min_h) = if application {
        (64., 40.)
    } else {
        (480., 300.)
    };
    // 先不显示：摆好位置再显示，免得先在控制台上面闪一下
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(blank()))
        // 和控制台共用 WebView 的环境（Windows）、配置（macOS）、关联的 webview（Linux），界面才能访问它
        .window_features(features)
        .title("Airhand")
        .decorations(!application)
        .min_inner_size(min_w, min_h)
        .visible(false)
        .disable_drag_drop_handler()
        .background_color(Color(5, 6, 10, 255))
        .theme(Some(tauri::Theme::Dark))
        // 标题由界面写在网页的 <title> 里（哪台电脑的第几个显示器，跟着界面语言）
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        });
    // 控制台是隐私模式（InPrivate）：弹出窗口要和它在同一个配置里，WebView2 才肯把它当作 window.open 的结果
    #[cfg(windows)]
    let builder = builder.incognito(true);
    match builder.build() {
        Ok(window) => {
            place(app, &window);
            let _ = window.show();
            let _ = window.set_focus();
            NewWindowResponse::Create { window }
        }
        Err(e) => {
            warn!("can't open a popout window: {e}");
            NewWindowResponse::Deny
        }
    }
}

fn blank() -> Url {
    Url::parse("about:blank").expect("about:blank is a valid URL")
}

/// `about:blank#popout-xxx` 里的 label（只允许小写字母、数字和 -，不太长）
fn label_of(url: &Url) -> Option<String> {
    if url.scheme() != "about" || url.path() != "blank" {
        return None;
    }
    let label = url.fragment()?;
    let rest = label.strip_prefix(PREFIX)?;
    let ok = !rest.is_empty()
        && label.len() <= 64
        && rest
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then(|| label.to_owned())
}

/// 界面给的 label 对应的弹出窗口（不是弹出窗口的 label 一律当作没有：这些命令不能拿来操作控制台）
pub fn window(app: &AppHandle, label: &str) -> Option<WebviewWindow> {
    if !label.starts_with(PREFIX) {
        return None;
    }
    app.get_webview_window(label)
}

/// 关掉所有弹出窗口（控制台关掉了、程序退出）
pub fn close_all(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(PREFIX) {
            let _ = window.destroy();
        }
    }
}

// WebView2 有时不传 window.open 的尺寸，有时给的是发起窗口的逻辑尺寸。
// 应用 label 带原始物理像素，按目标显示器的工作区等比限制，不做两次 DPI 换算。
fn app_size(label: &str) -> Option<[u32; 2]> {
    let (size, _) = label.strip_prefix(APP_PREFIX)?.split_once('-')?;
    let (width, height) = size.split_once('x')?;
    let size = [width.parse().ok()?, height.parse().ok()?];
    size.iter().all(|n| (1..=16384).contains(n)).then_some(size)
}

fn fit([width, height]: [u32; 2], area: PhysicalSize<u32>, max_scale: f64) -> PhysicalSize<u32> {
    let scale = max_scale
        .min(f64::from(area.width) / f64::from(width))
        .min(f64::from(area.height) / f64::from(height));
    PhysicalSize::new(
        ((f64::from(width) * scale).round() as u32).max(1),
        ((f64::from(height) * scale).round() as u32).max(1),
    )
}

/// 应用在控制台所在的显示器上打开；多屏桌面优先使用空闲的其他显示器。
fn place(app: &AppHandle, window: &WebviewWindow) {
    let monitors = window.available_monitors().unwrap_or_default();
    let console = app
        .get_webview_window(crate::CONSOLE)
        .and_then(|c| c.current_monitor().ok().flatten());
    let taken: Vec<Monitor> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| label.starts_with(PREFIX) && label != window.label())
        .filter_map(|(_, w)| w.current_monitor().ok().flatten())
        .collect();
    let same = |a: &Monitor, b: &Monitor| a.position() == b.position() && a.size() == b.size();
    let not_console = |m: &&Monitor| console.as_ref().is_none_or(|c| !same(m, c));
    let size = app_size(window.label());
    let target = size.and(console.as_ref()).or_else(|| {
        monitors
            .iter()
            .filter(not_console)
            .find(|m| !taken.iter().any(|t| same(m, t)))
            .or_else(|| monitors.iter().find(not_console))
            .or(console.as_ref())
    });
    let Some(target) = target else {
        return;
    };
    let area = target.work_area();
    let (w, h) = match size {
        Some(s) => {
            let available = PhysicalSize::new(area.size.width * 9 / 10, area.size.height * 9 / 10);
            let size = fit(s, available, 1.);
            (size.width, size.height)
        }
        _ => (
            (f64::from(area.size.width) * SHARE).round() as u32,
            (f64::from(area.size.height) * SHARE).round() as u32,
        ),
    };
    let x = area.position.x + (area.size.width.saturating_sub(w) / 2) as i32;
    let y = area.position.y + (area.size.height.saturating_sub(h) / 2) as i32;
    // 先挪过去再改大小：两个显示器的缩放不一样时，挪过去之后系统会按新的缩放改一次大小
    let _ = window.set_position(PhysicalPosition::new(x, y));
    let _ = window.set_size(PhysicalSize::new(w, h));
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum AppAction {
    Drag,
    Minimize,
    Fit { size: [u32; 2], maximized: bool },
}

/// 操作的是弹出的应用，不是发起调用的控制台。远端不能指定本地屏幕位置。
pub(crate) fn app_action(app: &AppHandle, label: &str, action: AppAction) -> tauri::Result<()> {
    let Some(w) = window(app, label).filter(|_| label.starts_with(APP_PREFIX)) else {
        return Ok(());
    };
    match action {
        AppAction::Drag => w.start_dragging(),
        AppAction::Minimize => w.minimize(),
        AppAction::Fit { size, maximized } => {
            if !size.iter().all(|n| (1..=16384).contains(n)) || w.is_minimized()? {
                return Ok(());
            }
            let Some(monitor) = w.current_monitor()? else {
                return Ok(());
            };
            let area = monitor.work_area();
            let target = fit(size, area.size, if maximized { f64::INFINITY } else { 1. });
            // 两端工作区比例不同时，按实际画面占满一边，不裁掉按钮，也不把画面拉宽。
            if maximized && target == area.size {
                return w.maximize();
            }
            if w.is_maximized()? {
                w.unmaximize()?;
            }
            let pos = w.outer_position()?;
            let axis = |start: i32, current: i32, available: u32, used: u32| {
                let free = available.saturating_sub(used) as i32;
                if maximized {
                    start + free / 2
                } else {
                    current.clamp(start, start + free)
                }
            };
            let x = axis(area.position.x, pos.x, area.size.width, target.width);
            let y = axis(area.position.y, pos.y, area.size.height, target.height);
            if (x, y) != (pos.x, pos.y) {
                w.set_position(PhysicalPosition::new(x, y))?;
            }
            w.set_size(target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_size_is_physical_and_fits_without_a_second_frame() {
        assert_eq!(app_size("popout-app-1244x972-k2x9-3"), Some([1244, 972]));
        assert_eq!(app_size("popout-1244x972-k2x9-3"), None);
        assert_eq!(app_size("popout-app-0x972-k2x9-3"), None);
        assert_eq!(app_size("popout-app-999999x972-k2x9-3"), None);
        let area = PhysicalSize::new(1920, 1080);
        assert_eq!(fit([1244, 972], area, 1.), PhysicalSize::new(1244, 972));
        assert_eq!(fit([2400, 1800], area, 1.), PhysicalSize::new(1440, 1080));
        assert_eq!(fit([1280, 720], area, f64::INFINITY), area);
    }

    #[test]
    fn only_popout_labels_are_accepted() {
        let label = |s: &str| label_of(&Url::parse(s).unwrap());
        assert_eq!(
            label("about:blank#popout-k2x9-3").as_deref(),
            Some("popout-k2x9-3")
        );
        assert_eq!(label("about:blank"), None);
        assert_eq!(label("about:blank#popout-"), None);
        assert_eq!(label("about:blank#main"), None);
        assert_eq!(label("about:blank#popout-A"), None);
        assert_eq!(label("about:blank#popout-a/b"), None);
        assert_eq!(label("https://example.com/#popout-a"), None);
        assert_eq!(
            label(&format!("about:blank#popout-{}", "a".repeat(64))),
            None
        );
    }
}
