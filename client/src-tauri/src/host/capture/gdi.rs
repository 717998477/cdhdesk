//! 没有可用显示器时的兜底采集：GDI 截图（`BitBlt`）。
//!
//! 桌面复制（[`super::dxgi`]）要求那个会话里挂着一块真实/虚拟显示器，而且桌面正在合成。
//! 无头虚拟机、断开之后没人接回来的远程桌面会话常常不满足：`DuplicateOutput` 直接失败，
//! 控制端看到的就是黑屏。这里用最古老的 `GetDC(NULL)` + `BitBlt` 截当前桌面：
//!
//! * 没有显示器也能截到画面（Windows 至少有一块「Microsoft 基本显示适配器」）；
//! * 拿不到帧时不会报错退出，只是这一帧没有变化，采集线程照常跑，显示器一出现就自己切回桌面复制；
//! * 画面在内存里（[`Frame::from_pixels`]），编码走 CPU 上传到 GPU，性能不如桌面复制，只当兜底用。

#![allow(non_snake_case)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use airhand_proto::session::DisplayInfo;
use anyhow::{Context, Result};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ, ReleaseDC, SRCCOPY,
};
use windows::Win32::Graphics::Gdi::{HBITMAP, ROP_CODE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use super::{CaptureUpdate, Capturer, Frame, FramePool};

/// 虚拟桌面的范围（多显示器时是并起来的那一大块），没有显示器时是系统给的那块基本显示适配器
fn desktop_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        (x, y, w, h)
    }
}

/// 兜底用的显示器列表：桌面复制列不出来的时候，把整块桌面当成一块显示器
pub fn displays() -> Vec<DisplayInfo> {
    let (x, y, w, h) = desktop_rect();
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    vec![DisplayInfo {
        index: 0,
        name: "Desktop".to_string(),
        x,
        y,
        width: w as u32,
        height: h as u32,
        primary: true,
    }]
}

pub struct GdiCapturer {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut core::ffi::c_void,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    /// 上一帧的像素：没变化就不出新帧（桌面复制也是这个语义）
    last: Option<Vec<u8>>,
}

// 句柄和内存指针只在采集线程里用
unsafe impl Send for GdiCapturer {}

impl GdiCapturer {
    pub fn open(index: u8) -> Result<Self> {
        // 登录界面、锁屏在安全桌面上：线程不切过去，BitBlt 抓到的是空桌面（全黑）
        crate::host::desktop::follow();
        if index != 0 {
            anyhow::bail!("GDI fallback captures the whole desktop only (display {index})");
        }
        let (x, y, w, h) = desktop_rect();
        if w <= 0 || h <= 0 {
            anyhow::bail!("the desktop has no size ({w}x{h})");
        }
        let (width, height) = (w as u32, h as u32);
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                anyhow::bail!("GetDC failed");
            }
            let mem = CreateCompatibleDC(Some(screen));
            if mem.is_invalid() {
                anyhow::bail!("CreateCompatibleDC failed");
            }
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // 负的高度：自上而下，和 BGRA 帧的排列一致
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .context("CreateDIBSection")?;
            if bits.is_null() {
                anyhow::bail!("CreateDIBSection gave no pixels");
            }
            let old = windows::Win32::Graphics::Gdi::SelectObject(mem, HGDIOBJ(bmp.0));
            Ok(Self {
                screen,
                mem,
                bmp,
                old,
                bits,
                x,
                y,
                width,
                height,
                last: None,
            })
        }
    }

    fn grab(&self) -> Result<Vec<u8>> {
        unsafe {
            BitBlt(
                self.mem,
                0,
                0,
                self.width as i32,
                self.height as i32,
                Some(self.screen),
                self.x,
                self.y,
                ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
            )
            .context("BitBlt")?;
            let len = self.width as usize * self.height as usize * 4;
            let src = std::slice::from_raw_parts(self.bits as *const u8, len);
            Ok(src.to_vec())
        }
    }
}

/// 看门狗复核：DXGI/WGC 没给新帧时，屏幕到底是真的静止，还是采集器漏掉了更新？
/// 只比较 BGR：GDI 的 DIB 和 DXGI 对 alpha 字节的填写不一致，不能把 alpha 差异当成画面变化。
pub fn differs_from(index: u8, previous: &Frame) -> Result<bool> {
    let probe = GdiCapturer::open(index)?;
    let current = probe.grab()?;
    if (probe.width, probe.height) != (previous.width, previous.height) {
        return Ok(true);
    }
    let previous = previous.pixels()?;
    Ok(current
        .chunks_exact(4)
        .zip(previous.chunks_exact(4))
        .any(|(a, b)| a[..3] != b[..3]))
}

impl Drop for GdiCapturer {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::SelectObject(self.mem, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem);
            let _ = ReleaseDC(None, self.screen);
        }
    }
}

impl Capturer for GdiCapturer {
    fn next(
        &mut self,
        timeout: Duration,
        _pool: &mut FramePool,
        _draw: bool,
    ) -> Result<CaptureUpdate> {
        let started = Instant::now();
        loop {
            let data = self.grab()?;
            if self.last.as_deref() != Some(data.as_slice()) {
                self.last = Some(data.clone());
                let frame = Frame::from_pixels(self.width, self.height, data, Instant::now());
                return Ok(CaptureUpdate {
                    frame: Some(Arc::new(frame)),
                    ..Default::default()
                });
            }
            if started.elapsed() >= timeout {
                return Ok(CaptureUpdate::default());
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}
