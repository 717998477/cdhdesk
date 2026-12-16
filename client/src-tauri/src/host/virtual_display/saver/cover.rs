//! 每个显示器一个不激活、鼠标穿透的本地窗口。先设置并读回捕获排除，再显示：
//! DXGI 仍然复制下面的桌面，控制端的鼠标事件也落到下面的窗口。

use std::cell::RefCell;

use anyhow::{Context, Result, ensure};
use arboard::ImageData;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute, DwmIsCompositionEnabled,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLACK_BRUSH, BeginPaint, DIB_RGB_COLORS, EndPaint,
    EnumDisplayMonitors, FillRect, GetStockObject, HALFTONE, HBRUSH, HDC, HMONITOR, PAINTSTRUCT,
    SRCCOPY, SetBrushOrgEx, SetStretchBltMode, StretchDIBits, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetWindowDisplayAffinity, GetWindowRect, HTTRANSPARENT, HWND_TOPMOST, IsIconic,
    IsWindowVisible, LWA_ALPHA, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowPos,
    UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WM_NCHITTEST, WM_PAINT, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

const CLASS: PCWSTR = w!("AirhandPrivacyScreen");

thread_local! {
    // 只有管理线程创建窗口，所有屏共用一份像素。窗口过程不用解引用来自窗口消息的指针。
    static IMAGE: RefCell<Option<ImageData<'static>>> = const { RefCell::new(None) };
}

pub(super) struct Cover {
    module: HINSTANCE,
    windows: Vec<Window>,
}

impl Cover {
    pub fn new(mut image: Option<ImageData<'static>>) -> Result<Self> {
        ensure!(
            unsafe { DwmIsCompositionEnabled()? }.as_bool(),
            "desktop composition is off"
        );
        let module = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
        let class = WNDCLASSW {
            hInstance: module,
            lpszClassName: CLASS,
            lpfnWndProc: Some(window_proc),
            hbrBackground: black(),
            ..Default::default()
        };
        ensure!(
            unsafe { RegisterClassW(&class) } != 0,
            "can't register the privacy screen"
        );
        if let Some(img) = &mut image {
            on_black(img.bytes.to_mut());
        }
        IMAGE.set(image);
        Ok(Self {
            module,
            windows: Vec::new(),
        })
    }

    pub fn pump(&self) {
        // 每一轮都要有机会处理关闭、断线和退出，不能被窗口消息一直占着。
        let mut msg = MSG::default();
        for _ in 0..64 {
            if !unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                break;
            }
            unsafe { DispatchMessageW(&msg) };
        }
    }

    pub fn refresh(&mut self) -> Result<()> {
        let rects = monitors()?;
        if self
            .windows
            .iter()
            .map(|w| w.rect)
            .ne(rects.iter().copied())
            || self.windows.iter().any(Window::hidden)
        {
            // 插拔、旋转、切换 Windows 虚拟桌面：新的一组全部盖好才销毁旧的。
            self.windows = rects
                .into_iter()
                .map(|r| Window::new(self.module, r))
                .collect::<Result<_>>()?;
            // 窗口已经画好，还要等 DWM 合成后才能告诉控制端已开启。
            unsafe { DwmFlush() }.context("presenting the privacy screen")?;
        } else {
            for window in &self.windows {
                window.raise()?;
            }
        }
        Ok(())
    }
}

/// RGBA → 不透明的 BGRX。透明像素也只露出黑底，不会露出桌面。
fn on_black(bytes: &mut [u8]) {
    for p in bytes.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        let alpha = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
        p[3] = 255;
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        self.windows.clear();
        IMAGE.set(None);
        let _ = unsafe { UnregisterClassW(CLASS, Some(self.module)) };
    }
}

fn monitors() -> Result<Vec<RECT>> {
    unsafe extern "system" fn visit(_: HMONITOR, _: HDC, rect: *mut RECT, data: LPARAM) -> BOOL {
        // EnumDisplayMonitors 同步调用；data 是下面这次调用独占的 Vec。
        unsafe { (*(data.0 as *mut Vec<RECT>)).push(*rect) };
        true.into()
    }
    let mut rects: Vec<RECT> = Vec::new();
    let data = LPARAM((&mut rects as *mut Vec<RECT>) as isize);
    ensure!(
        unsafe { EnumDisplayMonitors(None, None, Some(visit), data) }.as_bool()
            && !rects.is_empty(),
        "can't enumerate local monitors"
    );
    rects.sort_unstable_by_key(|r| (r.left, r.top, r.right, r.bottom));
    rects.dedup();
    Ok(rects)
}

struct Window {
    hwnd: HWND,
    rect: RECT,
}

impl Window {
    fn new(module: HINSTANCE, rect: RECT) -> Result<Self> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                CLASS,
                w!("Airhand"),
                WS_POPUP,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                None,
                None,
                Some(module),
                None,
            )
        }
        .context("creating a privacy screen")?;
        let window = Self { hwnd, rect };
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
                .context("excluding the privacy screen from capture")?;
        }
        window.raise()?;
        ensure!(
            unsafe { UpdateWindow(hwnd) }.as_bool() && !window.hidden(),
            "the privacy screen is not visible"
        );
        Ok(window)
    }

    fn hidden(&self) -> bool {
        let mut cloaked = 0u32;
        unsafe {
            !IsWindowVisible(self.hwnd).as_bool()
                || IsIconic(self.hwnd).as_bool()
                || (DwmGetWindowAttribute(
                    self.hwnd,
                    DWMWA_CLOAKED,
                    (&mut cloaked as *mut u32).cast(),
                    size_of::<u32>() as u32,
                )
                .is_ok()
                    && cloaked != 0)
        }
    }

    fn raise(&self) -> Result<()> {
        let r = self.rect;
        let mut affinity = 0;
        let mut actual = RECT::default();
        unsafe {
            GetWindowDisplayAffinity(self.hwnd, &mut affinity)?;
            ensure!(
                affinity == WDA_EXCLUDEFROMCAPTURE.0,
                "Windows didn't exclude the privacy screen"
            );
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            GetWindowRect(self.hwnd, &mut actual)?;
        }
        ensure!(actual == r, "the privacy screen doesn't cover the monitor");
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

fn black() -> HBRUSH {
    HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            let mut r = RECT::default();
            if GetClientRect(hwnd, &mut r).is_ok() {
                FillRect(dc, &r, black());
                IMAGE.with_borrow(|image| {
                    if let Some(img) = image {
                        draw(dc, r, img);
                    }
                });
            }
            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// 等比居中，留黑边。
fn fit(w: i32, h: i32, width: i32, height: i32) -> (i32, i32, i32, i32) {
    let scale = (w as f64 / width as f64).min(h as f64 / height as f64);
    let dw = (width as f64 * scale).round() as i32;
    let dh = (height as f64 * scale).round() as i32;
    ((w - dw) / 2, (h - dh) / 2, dw, dh)
}

fn draw(dc: HDC, r: RECT, img: &ImageData<'_>) {
    // StretchDIBits 根据尺寸读内存，不接收缓冲区长度。
    if img
        .width
        .checked_mul(img.height)
        .and_then(|n| n.checked_mul(4))
        != Some(img.bytes.len())
    {
        return;
    }
    let (width, height) = (img.width as i32, img.height as i32);
    let (x, y, w, h) = fit(r.right, r.bottom, width, height);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        SetStretchBltMode(dc, HALFTONE);
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        StretchDIBits(
            dc,
            x,
            y,
            w,
            h,
            0,
            0,
            width,
            height,
            Some(img.bytes.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{capture, desktop, dpi_aware};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
    use windows::Win32::UI::WindowsAndMessaging::{
        IsWindow, WINDOW_STYLE, WS_VISIBLE, WindowFromPoint,
    };

    #[test]
    fn image_keeps_its_aspect_ratio_on_each_display() {
        assert_eq!(fit(3840, 2160, 800, 600), (480, 0, 2880, 2160));
        assert_eq!(fit(1080, 1920, 1920, 1080), (0, 656, 1080, 608));
        assert_eq!(fit(1920, 1080, 3840, 2160), (0, 0, 1920, 1080));
    }

    #[test]
    fn even_a_transparent_image_is_opaque() {
        let mut rgba = [1, 2, 3, 255, 255, 20, 0, 128, 1, 2, 3, 0];
        on_black(&mut rgba);
        assert_eq!(rgba, [3, 2, 1, 255, 0, 10, 128, 255, 0, 0, 0, 255]);
    }

    /// 需要已解锁的 Windows 桌面。只遮住测试窗口，不挡键鼠、不改显示设置。
    /// 黑色和自定义屏保下的白窗口都应当能被 DXGI 看到，也能被鼠标命中。
    #[test]
    #[ignore]
    fn privacy_screen_is_not_captured() {
        dpi_aware(|| {
            check_cover(None, 0);
            check_cover(
                Some(ImageData {
                    width: 4,
                    height: 3,
                    bytes: [255, 0, 0, 255].repeat(12).into(),
                }),
                0xff,
            );
        });
    }

    fn check_cover(image: Option<ImageData<'static>>, color: u32) {
        assert!(desktop::user_desktop());
        let primary = capture::displays().into_iter().find(|d| d.primary).unwrap();
        let mut cover = Cover::new(image).unwrap();
        let rect = RECT {
            left: 50,
            top: 50,
            right: 370,
            bottom: 290,
        };
        let white = Window {
            rect,
            hwnd: unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                    w!("STATIC"),
                    w!("Airhand test"),
                    WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6 | 0x100), // SS_WHITERECT | SS_NOTIFY
                    50,
                    50,
                    320,
                    240,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap(),
        };
        unsafe {
            let _ = UpdateWindow(white.hwnd);
        }
        cover.windows.push(Window::new(cover.module, rect).unwrap());
        unsafe { DwmFlush().unwrap() };
        let hwnd = cover.windows[0].hwnd;
        let pixel = unsafe {
            let dc = GetDC(Some(hwnd));
            let pixel = GetPixel(dc, 150, 100);
            ReleaseDC(Some(hwnd), dc);
            pixel
        };
        assert_eq!(pixel, COLORREF(color), "local cover");
        assert_eq!(
            unsafe { WindowFromPoint(POINT { x: 200, y: 150 }) },
            white.hwnd
        );
        let sub = capture::subscribe(primary.index, 30, 0, false);
        let until = Instant::now() + Duration::from_secs(3);
        let mut seq = 0;
        while Instant::now() < until {
            sub.slot()
                .wait_change(seq, 0, Duration::from_millis(50), false);
            if let Some((s, f)) = sub.slot().try_newer(seq, false) {
                seq = s;
                let pos = ((150 * f.width + 200) * 4) as usize;
                if f.pixels().unwrap()[pos..pos + 3].iter().all(|v| *v > 230) {
                    drop(cover);
                    assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
                    return;
                }
            }
        }
        panic!(
            "DXGI didn't see the white window under the privacy screen: {:?}",
            sub.slot().error()
        );
    }
}
