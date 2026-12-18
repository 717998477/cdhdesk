//! 普通用户桌面上的分层窗口。用内存 DC 一次更新整层，不清屏再画，也不排除采集。
use super::{DisplayInfo, Stroke};
use anyhow::{Result, ensure};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BLACKNESS, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, DeleteDC, DeleteObject,
    GetDC, HBITMAP, HDC, PS_SOLID, PatBlt, Polyline, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, HWND_TOPMOST, MSG, PM_REMOVE, PeekMessageW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ULW_COLORKEY,
    UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

pub(super) fn pump() {
    let mut msg = MSG::default();
    for _ in 0..64 {
        if !unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            break;
        }
        unsafe { DispatchMessageW(&msg) };
    }
}

pub(super) struct Window {
    hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    origin: POINT,
    size: SIZE,
}

impl Window {
    pub fn new(d: &DisplayInfo) -> Result<Self> {
        // 绝不跟随输入线程切到 Winlogon、UAC 等安全桌面。
        ensure!(
            crate::host::desktop::user_desktop(),
            "not on the user desktop"
        );
        let size = SIZE {
            cx: d.width as i32,
            cy: d.height as i32,
        };
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_TRANSPARENT,
                w!("STATIC"),
                w!("Airhand"),
                WS_POPUP,
                d.x,
                d.y,
                size.cx,
                size.cy,
                None,
                None,
                None,
                None,
            )?;
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, size.cx, size.cy);
            ReleaseDC(None, screen);
            let window = Self {
                hwnd,
                dc,
                bitmap,
                origin: POINT { x: d.x, y: d.y },
                size,
            };
            ensure!(
                !dc.is_invalid()
                    && !bitmap.is_invalid()
                    && !SelectObject(dc, bitmap.into()).is_invalid(),
                "can't create the annotation surface"
            );
            Ok(window)
        }
    }

    pub fn paint(&self, strokes: &[&Stroke]) -> Result<()> {
        unsafe {
            let dc = self.dc;
            // 纯黑是透明色。笔迹加一圈暗边，在同色背景上也看得见。
            PatBlt(dc, 0, 0, self.size.cx, self.size.cy, BLACKNESS).ok()?;
            for s in strokes {
                let points: Vec<_> = s.points.iter().map(|&[x, y]| POINT { x, y }).collect();
                for (width, rgb) in s.pens() {
                    let pen = CreatePen(
                        PS_SOLID,
                        width as i32,
                        COLORREF((rgb.swap_bytes() >> 8).max(1)),
                    );
                    ensure!(!pen.is_invalid(), "can't create the annotation pen");
                    let old = SelectObject(dc, pen.into());
                    let result = Polyline(dc, &points);
                    SelectObject(dc, old);
                    let _ = DeleteObject(pen.into());
                    result.ok()?;
                }
            }
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&self.origin),
                Some(&self.size),
                Some(dc),
                Some(&POINT::default()),
                COLORREF(0),
                None,
                ULW_COLORKEY,
            )?;
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )?;
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}
