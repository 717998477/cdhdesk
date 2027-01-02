//! 两个方向的 UVC 端点。被控端收到控制端送来的 MJPEG；桌面控制台把解码后的画面交给
//! 本机的 NV12 摄像头。设备只在用户打开开关后存在，两端可以独立开关、同时使用。

use airhand_proto::session::CameraState;
use bytes::Bytes;
use tokio::sync::watch;

pub(crate) const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

pub(crate) struct Camera {
    pub generation: u32,
    frames: std::sync::mpsc::SyncSender<Bytes>,
    state: watch::Receiver<CameraState>,
}

impl Camera {
    pub fn push(&self, data: Bytes) {
        if *self.state.borrow() == CameraState::Streaming {
            // 不等 USB 或像素转换，至多有一帧在等工作线程。
            let _ = self.frames.try_send(data);
        }
    }

    pub async fn changed(&mut self) -> CameraState {
        match self.state.changed().await {
            Ok(()) => *self.state.borrow_and_update(),
            Err(_) => CameraState::Failed,
        }
    }

    pub fn webcam(generation: u32, width: u16, height: u16) -> Result<Self, CameraState> {
        #[cfg(any(windows, target_os = "linux"))]
        return usb::open(generation, None, width, height);
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (generation, width, height);
            Err(CameraState::Unsupported)
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub fn screen(w: u16, h: u16) -> Result<Self, CameraState> {
        usb::open(0, Some((w, h)), 0, 0)
    }
}

pub async fn changed(device: &mut Option<Camera>) -> CameraState {
    match device {
        Some(camera) => camera.changed().await,
        None => std::future::pending().await,
    }
}

#[cfg(any(windows, target_os = "linux"))]
mod usb {
    use super::*;
    use airhand_dock::{BackendKind, CameraConfig, ErrorKind, VideoFormat};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
    use std::time::Duration;
    use yuvutils_rs::{
        BufferStoreMut, YuvBiPlanarImageMut, YuvConversionMode, YuvRange, YuvStandardMatrix,
    };

    // 不让另一个会话顶掉正在共享的内容，也不允许大量开关请求并发插设备。
    static WEBCAM: AtomicBool = AtomicBool::new(false);
    static SCREEN: AtomicBool = AtomicBool::new(false);
    struct Slot(&'static AtomicBool);
    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }

    pub(super) fn open(generation: u32, size: Option<(u16, u16)>, width: u16, height: u16) -> Result<Camera, CameraState> {
        let slot = if size.is_some() { &SCREEN } else { &WEBCAM };
        if slot.swap(true, Ordering::AcqRel) {
            return Err(CameraState::Busy);
        }
        let slot = Slot(slot);
        let (frames, rx) = sync_channel(1);
        let (tx, state) = watch::channel(CameraState::Available);
        // 控制端在打开摄像头时通过 camera 命令指定虚拟 UVC 设备的分辨率；旧控制端/缺省回退 1280×720。
        let webcam_size = if size.is_none() {
            let w = if width == 0 { 1280 } else { width.clamp(160, 3840) } & !1;
            let h = if height == 0 { 720 } else { height.clamp(160, 3840) } & !1;
            Some((w.max(160), h.max(160)))
        } else {
            None
        };
        std::thread::Builder::new()
            .name("airhand-usb-video".into())
            .spawn(move || {
                let _slot = slot;
                if let Err(state) = run(size, webcam_size, rx, &tx) {
                    tx.send_replace(state);
                }
            })
            .map_err(|_| CameraState::Failed)?;
        Ok(Camera {
            generation,
            frames,
            state,
        })
    }

    fn failed(e: airhand_dock::Error) -> CameraState {
        tracing::warn!("can't plug a USB camera: {e}");
        match e.kind() {
            ErrorKind::BackendUnavailable | ErrorKind::DriverIncompatible => CameraState::NoDriver,
            ErrorKind::PermissionDenied | ErrorKind::Unsupported => CameraState::NoPermission,
            _ => CameraState::Failed,
        }
    }

    fn run(
        size: Option<(u16, u16)>,
        webcam_size: Option<(u16, u16)>,
        rx: Receiver<Bytes>,
        tx: &watch::Sender<CameraState>,
    ) -> Result<(), CameraState> {
        let dock = super::super::dock::get().map_err(failed)?;
        if dock.backend() == BackendKind::Uinput {
            return Err(CameraState::NoPermission);
        }
        let config = match size {
            Some((w, h)) => CameraConfig::default()
                .product("Airhand Screen")
                .serial("AIRHANDSCREEN1")
                .format(VideoFormat::Nv12)
                .size(w, h)
                .fps(60),
            None => {
                let (w, h) = webcam_size.unwrap_or((1280, 720));
                CameraConfig::default()
                    .product("Airhand Camera")
                    .serial("AIRHANDCAMERA1")
                    .format(VideoFormat::Mjpeg)
                    .size(w, h)
                    .fps(30)
            }
        };
        let camera = airhand_dock::Camera::with_config(config).map_err(failed)?;
        if tx.is_closed() {
            return Ok(());
        }
        let plugged = dock.plug(&camera).map_err(failed)?;
        tracing::info!("camera: virtual {} plugged", if size.is_some() { "screen" } else { "webcam" });
        let mut nv12 = Vec::new();
        let mut last = None;
        while !tx.is_closed() {
            if !plugged.is_connected() {
                return Err(CameraState::Failed);
            }
            let reading = camera.is_streaming();
            if last != Some(reading) {
                if !reading {
                    camera.clear();
                }
                let next = if reading {
                    CameraState::Streaming
                } else {
                    CameraState::Ready
                };
                tracing::info!(?next, "camera: state changed");
                tx.send_replace(next);
                last = Some(reading);
            }
            let data = match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(frame) if reading && !tx.is_closed() => frame,
                Err(RecvTimeoutError::Disconnected) => break,
                _ => continue,
            };
            if let Some((w, h)) = size {
                // NV12 直接交给设备；I420 只重排色度，缩放后的 RGBA 走 SIMD。
                if data.first() == Some(&0) {
                    camera.write(&data[1..]).map_err(failed)?;
                } else {
                    convert(&data, w, h, &mut nv12)?;
                    camera.swap_frame(&mut nv12).map_err(failed)?;
                }
            } else {
                // 来自网络的数据，再由 dock 检查 JPEG 的帧头、尺寸和上限；坏帧不进设备。
                if let Err(e) = camera.write(&data) {
                    static ONCE: AtomicBool = AtomicBool::new(false);
                    if !ONCE.swap(true, Ordering::Relaxed) {
                        tracing::warn!(bytes = data.len(), "camera: frame rejected: {e}");
                    }
                }
            }
        }
        camera.clear();
        Ok(())
    }

    fn convert(data: &[u8], w: u16, h: u16, nv12: &mut Vec<u8>) -> Result<(), CameraState> {
        let len = usize::from(w) * usize::from(h);
        nv12.resize(len + len / 2, 0);
        let (y, uv) = nv12.split_at_mut(len);
        let w = u32::from(w);
        match data.split_first() {
            Some((1, pixels)) if pixels.len() == len + len / 2 => {
                y.copy_from_slice(&pixels[..len]);
                let (u, v) = pixels[len..].split_at(len / 4);
                for ((pair, &u), &v) in uv.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
                    *pair = [u, v];
                }
                Ok(())
            }
            Some((2, pixels)) if pixels.len() == len * 4 => {
                let mut dst = YuvBiPlanarImageMut {
                    y_plane: BufferStoreMut::Borrowed(y),
                    y_stride: w,
                    uv_plane: BufferStoreMut::Borrowed(uv),
                    uv_stride: w,
                    width: w,
                    height: u32::from(h),
                };
                yuvutils_rs::rgba_to_yuv_nv12(
                    &mut dst,
                    pixels,
                    w * 4,
                    YuvRange::Limited,
                    YuvStandardMatrix::Bt709,
                    YuvConversionMode::Balanced,
                )
                .map_err(|_| CameraState::Failed)
            }
            _ => Err(CameraState::Failed),
        }
    }

    #[cfg(test)]
    #[test]
    fn screen_formats_are_bounded_and_chroma_is_interleaved() {
        let mut pixels = vec![];
        convert(
            &[1, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 20, 21],
            4,
            2,
            &mut pixels,
        )
        .unwrap();
        assert_eq!(pixels, [1, 2, 3, 4, 5, 6, 7, 8, 10, 20, 11, 21]);
        assert!(convert(&[2, 0, 0], 4, 2, &mut pixels).is_err());
        let mut black = vec![0; 1 + 4 * 4 * 2];
        black[0] = 2;
        convert(&black, 4, 2, &mut pixels).unwrap();
        assert_eq!(pixels, [16, 16, 16, 16, 16, 16, 16, 16, 128, 128, 128, 128]);
    }
}
