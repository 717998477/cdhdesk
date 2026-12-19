//! player.m 的所有权边界。解码、显示各持有独立的句柄，跨线程只传只读像素缓冲。
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::time::Duration;

use super::{Config, Decoder, Picture, Renderer, VideoRect};
use objc2_core_foundation::CFRetained;
use objc2_core_video::CVPixelBuffer;
use tauri::{AppHandle, Manager};

#[repr(C)]
struct Parameter {
    ptr: *const u8,
    len: usize,
}

unsafe extern "C" {
    fn ah_metal_decoders() -> u8;
    fn ah_metal_open(webview: *mut c_void, rect: VideoRect) -> *mut c_void;
    fn ah_metal_prepare(player: *mut c_void, source: *const u8, size: usize) -> bool;
    fn ah_metal_layout(player: *mut c_void, rect: VideoRect);
    fn ah_vt_open() -> *mut c_void;
    fn ah_vt_close(decoder: *mut c_void);
    fn ah_vt_configure(
        decoder: *mut c_void,
        codec: u8,
        width: u16,
        height: u16,
        params: *const Parameter,
    ) -> bool;
    fn ah_vt_decode(
        decoder: *mut c_void,
        data: *const u8,
        len: usize,
        pts: i64,
    ) -> *mut CVPixelBuffer;
    fn ah_metal_draw(
        player: *mut c_void,
        image: *mut CVPixelBuffer,
        width: u16,
        height: u16,
    ) -> bool;
    fn ah_metal_presented(player: *mut c_void) -> i64;
    fn ah_metal_close(player: *mut c_void);
}

pub(super) fn codecs() -> Vec<&'static str> {
    // SAFETY: 系统能力查询，无输入或跨调用的指针。
    let mask = unsafe { ah_metal_decoders() };
    ["h264", "h265", "av1"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, codec)| (mask & (1 << i) != 0).then_some(codec))
        .collect()
}

pub(super) struct Surface(NonNull<c_void>);
pub(super) struct VideoToolbox(NonNull<c_void>);
pub(super) struct Image(CFRetained<CVPixelBuffer>);

// SAFETY: 句柄只移交一次，不共享。player.m 把所有 NSView 操作派回主线程。
unsafe impl Send for Surface {}
// SAFETY: AHDecoder 初始化为空，移交后只在解码线程配置、使用和释放。
unsafe impl Send for VideoToolbox {}
// SAFETY: 同步解码结束后不再写入该缓冲，引用计数跨线程安全。
unsafe impl Send for Image {}

pub(super) fn open(app: &AppHandle, rect: VideoRect) -> Option<(VideoToolbox, Surface)> {
    let window = app.get_webview_window(crate::CONSOLE)?;
    let (tx, rx) = mpsc::sync_channel(1);
    window
        .with_webview(move |wv| {
            // SAFETY: with_webview 在主线程执行，调用期间 inner 是有效的 WKWebView。
            let ptr = unsafe { ah_metal_open(wv.inner().cast(), rect) };
            let _ = tx.send(NonNull::new(ptr).map(Surface));
        })
        .ok()?;
    let surface = rx.recv_timeout(Duration::from_secs(2)).ok()??;
    // 管线编译不占用 AppKit 主线程。着色器打进可执行文件，不依赖用户的 Xcode。
    let source = include_bytes!("video.metal");
    // SAFETY: 字节串在进程内一直有效。
    if !unsafe { ah_metal_prepare(surface.0.as_ptr(), source.as_ptr(), source.len()) } {
        return None;
    }
    // SAFETY: 只分配一个空的解码器，非空指针交给 VideoToolbox 独占。
    let decoder = VideoToolbox(NonNull::new(unsafe { ah_vt_open() })?);
    Some((decoder, surface))
}

impl Decoder for VideoToolbox {
    type Image = Image;

    fn configure(&mut self, config: &Config) -> bool {
        let params = config.parameters.each_ref().map(|p| Parameter {
            ptr: p.as_ptr(),
            len: p.len(),
        });
        // SAFETY: 三个参数集都至少存活到函数返回，CoreMedia 自己持有格式描述。
        unsafe {
            ah_vt_configure(
                self.0.as_ptr(),
                config.codec.code() as u8,
                config.width,
                config.height,
                params.as_ptr(),
            )
        }
    }

    fn decode(&mut self, bytes: &[u8], pts: u64) -> Option<Image> {
        // SAFETY: player.m 复制压缩样本，返回的非空像素缓冲持有一个 +1 引用。
        unsafe {
            let ptr = ah_vt_decode(self.0.as_ptr(), bytes.as_ptr(), bytes.len(), pts as i64);
            Some(Image(CFRetained::from_raw(NonNull::new(ptr)?)))
        }
    }
}

impl Drop for VideoToolbox {
    fn drop(&mut self) {
        // SAFETY: 与 ah_vt_open 配对，解码已同步完成。
        unsafe { ah_vt_close(self.0.as_ptr()) }
    }
}

impl Renderer<Image> for Surface {
    fn layout(&mut self, rect: VideoRect) {
        // SAFETY: 句柄有效，坐标按值传入。
        unsafe { ah_metal_layout(self.0.as_ptr(), rect) }
    }

    fn draw(&mut self, picture: &Picture<Image>) -> bool {
        // SAFETY: 显示线程独占句柄，命令缓冲另持有像素缓冲直到 GPU 完成。
        unsafe {
            ah_metal_draw(
                self.0.as_ptr(),
                CFRetained::as_ptr(&picture.image.0).as_ptr(),
                picture.width,
                picture.height,
            )
        }
    }

    fn presented(&self) -> Option<u64> {
        // SAFETY: 句柄有效，呈现计数和错误标志是原子量。
        u64::try_from(unsafe { ah_metal_presented(self.0.as_ptr()) }).ok()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: 唯一对应 ah_metal_open 的 +1 引用，且不再有 Rust 调用。
        unsafe { ah_metal_close(self.0.as_ptr()) }
    }
}
