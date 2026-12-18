//! 窗口归 AppKit 主线程所有。绘图线程等主队列画完再释放这一版的折线。
use super::{DisplayInfo, Stroke};
use anyhow::{Result, ensure};
use std::ffi::c_void;

#[repr(C)]
struct Path {
    points: *const [i32; 2],
    count: usize,
    color: u32,
    width: u32,
}

unsafe extern "C" {
    fn ah_annotation_open(display: u32) -> *mut c_void;
    fn ah_annotation_paint(window: *mut c_void, paths: *const Path, count: usize, scale: f64);
    fn ah_annotation_close(window: *mut c_void);
}

pub(super) struct Window {
    window: *mut c_void,
    scale: f64,
}

impl Window {
    pub fn new(d: &DisplayInfo) -> Result<Self> {
        let display = crate::host::macos::display(d.index)?;
        let window = unsafe { ah_annotation_open(display.id) };
        ensure!(!window.is_null(), "can't open the annotation window");
        Ok(Self {
            window,
            scale: display.scale(),
        })
    }

    pub fn paint(&self, strokes: &[&Stroke]) -> Result<()> {
        let paths: Vec<_> = strokes
            .iter()
            .flat_map(|s| {
                s.pens().map(|(width, color)| Path {
                    points: s.points.as_ptr(),
                    count: s.points.len(),
                    width: width as u32,
                    color,
                })
            })
            .collect();
        unsafe { ah_annotation_paint(self.window, paths.as_ptr(), paths.len(), self.scale) };
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { ah_annotation_close(self.window) };
    }
}
