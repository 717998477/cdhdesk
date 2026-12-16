//! wlr-screencopy：每路最多一个未完成的请求。第一帧立即复制，之后让合成器等待画面变化。
//! 等待超时保留请求，下次接着等，静止桌面不反复分配缓冲或请求刷新。

use std::fs::File;
use std::os::fd::AsFd;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use memmap2::Mmap;
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_output::Transform, wl_shm::Format};
use wayland_client::{Proxy, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    Event, Flags, ZwlrScreencopyFrameV1,
};

use super::{CaptureUpdate, Capturer, CursorVisibility, Frame, FramePool};
use crate::host::wayland::wlr::{Desktop, oriented};

#[derive(Clone, Copy, PartialEq)]
struct Spec {
    format: Format,
    width: u32,
    height: u32,
    stride: u32,
}

impl Spec {
    fn len(self) -> Result<usize> {
        use Format::*;
        ensure!(
            matches!(
                self.format,
                Xrgb8888
                    | Argb8888
                    | Xbgr8888
                    | Abgr8888
                    | Xrgb2101010
                    | Argb2101010
                    | Xbgr2101010
                    | Abgr2101010
            ),
            "unsupported wlr pixel format {:?}",
            self.format
        );
        let bytes = u64::from(self.stride) * u64::from(self.height);
        ensure!(
            self.width > 0
                && self.height > 0
                && u64::from(self.width) * 4 <= u64::from(self.stride)
                && bytes <= 512 << 20,
            "invalid wlr buffer dimensions"
        );
        Ok(bytes as usize)
    }

    fn unpack(self, src: &[u8], dst: &mut [u8], invert: bool, transform: Transform) {
        use Format::*;
        let (w, h) = (self.width as usize, self.height as usize);
        let out_w = oriented((self.width, self.height), transform).0 as usize;
        let swap = matches!(self.format, Xbgr8888 | Abgr8888 | Xbgr2101010 | Abgr2101010);
        let ten = matches!(
            self.format,
            Xrgb2101010 | Argb2101010 | Xbgr2101010 | Abgr2101010
        );
        for (row, bytes) in src.chunks_exact(self.stride as usize).enumerate() {
            let y = if invert { h - 1 - row } else { row };
            if !swap && !ten && transform == Transform::Normal {
                dst[y * w * 4..(y + 1) * w * 4].copy_from_slice(&bytes[..w * 4]);
                continue;
            }
            for (x, &pixel) in bytes[..w * 4].as_chunks::<4>().0.iter().enumerate() {
                let (dx, dy) = match transform {
                    Transform::_90 => (h - 1 - y, x),
                    Transform::_180 => (w - 1 - x, h - 1 - y),
                    Transform::_270 => (y, w - 1 - x),
                    Transform::Flipped => (w - 1 - x, y),
                    Transform::Flipped90 => (y, x),
                    Transform::Flipped180 => (x, h - 1 - y),
                    Transform::Flipped270 => (h - 1 - y, w - 1 - x),
                    _ => (x, y),
                };
                let mut bgra = if ten {
                    let p = u32::from_le_bytes(pixel);
                    [(p >> 2) as u8, (p >> 12) as u8, (p >> 22) as u8, 255]
                } else {
                    pixel
                };
                if swap {
                    bgra.swap(0, 2);
                }
                let i = (dy * out_w + dx) * 4;
                dst[i..i + 4].copy_from_slice(&bgra);
            }
        }
    }
}

struct Buffer {
    spec: Spec,
    buffer: WlBuffer,
    pixels: Mmap,
}

impl Buffer {
    fn new(desktop: &Desktop, spec: Spec) -> Result<Self> {
        let len = spec.len()?;
        let file = File::from(memfd_create("airhand-frame", MemfdFlags::CLOEXEC)?);
        file.set_len(len as u64)?;
        // 只读匿名共享内存。仅在 ready 之后、下一次 copy 之前借出切片。
        let pixels = unsafe { Mmap::map(&file)? };
        let q = &desktop.queue;
        let pool = desktop.shm.create_pool(file.as_fd(), len as i32, q, ());
        let buffer = pool.create_buffer(
            0,
            spec.width as i32,
            spec.height as i32,
            spec.stride as i32,
            spec.format,
            q,
            (),
        );
        pool.destroy();
        Ok(Self {
            spec,
            buffer,
            pixels,
        })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

struct Pending {
    frame: ZwlrScreencopyFrameV1,
    events: mpsc::Receiver<Event>,
    spec: Option<Spec>,
    invert: bool,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.frame.destroy();
    }
}

pub struct Capture {
    desktop: Arc<Desktop>,
    index: usize,
    pending: Option<Pending>,
    buffer: Option<Buffer>,
    first: bool,
    last: Option<Arc<Frame>>,
    drawing: bool,
}

impl Capture {
    pub fn open(desktop: &Arc<Desktop>, index: u8) -> Result<Self> {
        let mut cap = Self {
            desktop: desktop.clone(),
            index: index as usize,
            pending: None,
            buffer: None,
            first: true,
            last: None,
            drawing: false,
        };
        ensure!(cap.wait(Duration::from_secs(4))?, "no first wlr frame");
        Ok(cap)
    }

    fn wait(&mut self, timeout: Duration) -> Result<bool> {
        let d = &self.desktop;
        if self.pending.is_none() {
            let (output, _) = d.outputs.get(self.index).context("missing wlr output")?;
            ensure!(output.is_alive(), "wlr output removed");
            let (tx, events) = mpsc::channel();
            let frame = d.manager.capture_output(1, output, &d.queue, tx);
            self.pending = Some(Pending {
                frame,
                events,
                spec: None,
                invert: false,
            });
            d.connection.flush()?;
        }
        let pending = self.pending.as_mut().unwrap();
        let deadline = Instant::now() + timeout;
        loop {
            let event = match pending
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(event) => event,
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(false),
                Err(e) => return Err(e.into()),
            };
            match event {
                Event::Buffer {
                    format,
                    width,
                    height,
                    stride,
                } => {
                    let format = format.into_result().ok().context("unknown wlr format")?;
                    pending.spec = Some(Spec {
                        format,
                        width,
                        height,
                        stride,
                    });
                    if pending.frame.version() >= 3 {
                        continue; // v3 在 BufferDone 才能复制
                    }
                }
                Event::BufferDone => {}
                Event::Flags {
                    flags: WEnum::Value(flags),
                } => {
                    pending.invert = flags.contains(Flags::YInvert);
                    continue;
                }
                Event::Ready { .. } => return Ok(true),
                Event::Failed => bail!("wlr screencopy failed"),
                _ => continue,
            }
            let spec = pending
                .spec
                .context("wlr did not offer a shared memory buffer")?;
            if self.buffer.as_ref().is_none_or(|b| b.spec != spec) {
                self.buffer = Some(Buffer::new(d, spec)?);
            }
            let buffer = &self.buffer.as_ref().unwrap().buffer;
            if !self.first && pending.frame.version() >= 2 {
                pending.frame.copy_with_damage(buffer);
            } else {
                pending.frame.copy(buffer);
            }
            d.connection.flush()?;
        }
    }
}

impl Capturer for Capture {
    fn next(
        &mut self,
        timeout: Duration,
        pool: &mut FramePool,
        draw: bool,
    ) -> Result<CaptureUpdate> {
        let mut update = CaptureUpdate::default();
        if self.first || self.wait(timeout)? {
            self.first = false;
            let pending = self.pending.take().context("missing wlr frame")?;
            let buffer = self.buffer.as_ref().context("missing wlr buffer")?;
            let transform = self.desktop.outputs[self.index].1;
            let (w, h) = oriented((buffer.spec.width, buffer.spec.height), transform);
            let mut frame = pool.checkout(w, h);
            let f = Arc::get_mut(&mut frame).expect("unique frame");
            f.captured = Instant::now();
            buffer
                .spec
                .unpack(&buffer.pixels, f.pixels_mut(), pending.invert, transform);
            pool.keep(&frame);
            self.last = Some(frame.clone());
            update.frame = Some(frame);
            update.cursor_visibility = Some(CursorVisibility::InFrame);
        }
        if draw && (!self.drawing || update.frame.is_some()) {
            update.drawn = self.last.clone();
        }
        self.drawing = draw;
        Ok(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wlr_stride_inversion_rotation_and_channel_order() {
        let s = Spec {
            width: 1,
            height: 2,
            stride: 8,
            format: Format::Abgr8888,
        };
        let src = [1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0];
        let mut dst = [0; 8];
        s.unpack(&src, &mut dst, true, Transform::Normal);
        assert_eq!(dst, [6, 5, 4, 255, 3, 2, 1, 255]);
        s.unpack(&src, &mut dst, true, Transform::_90);
        assert_eq!(dst, [3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!(oriented((1, 2), Transform::_90), (2, 1));
    }

    #[test]
    fn wlr_ten_bit_and_invalid_sizes() {
        let s = Spec {
            width: 1,
            height: 1,
            stride: 4,
            format: Format::Xrgb2101010,
        };
        let mut dst = [0; 4];
        s.unpack(
            &((1023u32 << 20) | (512 << 10) | 4).to_le_bytes(),
            &mut dst,
            false,
            Transform::Normal,
        );
        assert_eq!(dst, [1, 128, 255, 255]);
        assert!(Spec { stride: 3, ..s }.len().is_err());
        assert!(
            Spec {
                height: u32::MAX,
                ..s
            }
            .len()
            .is_err()
        );
    }
}
