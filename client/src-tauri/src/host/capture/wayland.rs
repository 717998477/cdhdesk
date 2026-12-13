//! 只从桌面门户给的 PipeWire 连接、指定的节点读。appsink 只留最新帧，不在 GStreamer
//! 里按播放时间排队。合成器能画光标时直接让它画，两种订阅共用同一帧。

use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use gstreamer as gst;
use gstreamer_app::AppSink;
use gstreamer_video::{VideoFrameRef, VideoInfo, prelude::*};

use super::{CaptureUpdate, Capturer, CursorVisibility, Frame, FramePool};
use crate::host::wayland::Session;

pub struct PipeWireCapturer {
    pipeline: gst::Pipeline,
    sink: AppSink,
    // pipewiresrc 借用 fd（内部 dup），到管线停下之后才关。
    _remote: OwnedFd,
    session: Arc<Session>,
    index: usize,
    first: Option<gst::Sample>,
    last: Option<Arc<Frame>>,
    drawing: bool,
}

impl PipeWireCapturer {
    pub fn open(session: &Arc<Session>, index: u8) -> Result<Self> {
        let index = index as usize;
        let stream = session.streams.get(index).context("screen not shared")?;
        let remote = session.remote()?;
        let src = gst::ElementFactory::make("pipewiresrc")
            .property("fd", remote.as_raw_fd())
            .build()
            .context("install gstreamer1.0-pipewire")?;
        // 新版门户给的不复用的 object.serial 优先；旧版的 path 是节点 ID，不是 serial。
        if let Some(serial) = stream.serial
            && src.has_property("target-object", None)
        {
            src.set_property("target-object", serial.to_string());
        } else {
            src.set_property("path", stream.node.to_string());
        }
        let (pipeline, sink) = pipeline(&src)?;
        let mut cap = Self {
            pipeline,
            sink,
            _remote: remote,
            session: session.clone(),
            index,
            first: None,
            last: None,
            drawing: false,
        };
        cap.pipeline.set_state(gst::State::Playing)?;
        // 协商失败常常是异步的。收到第一帧才算打开成功，持续失败由 capture_loop 报告。
        cap.first = Some(
            cap.pull(Duration::from_secs(5))?
                .context("no frames from PipeWire")?,
        );
        Ok(cap)
    }

    fn pull(&self, timeout: Duration) -> Result<Option<gst::Sample>> {
        let sample = self
            .sink
            .try_pull_sample(gst::ClockTime::from_nseconds(timeout.as_nanos() as u64));
        if let Some(bus) = self.pipeline.bus() {
            while let Some(message) = bus.pop() {
                match message.view() {
                    gst::MessageView::Error(e) => bail!("PipeWire capture: {}", e.error()),
                    gst::MessageView::Eos(_) => bail!("the PipeWire stream ended"),
                    _ => {}
                }
            }
        }
        Ok(sample)
    }
}

impl Drop for PipeWireCapturer {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Capturer for PipeWireCapturer {
    fn next(
        &mut self,
        timeout: Duration,
        pool: &mut FramePool,
        draw: bool,
    ) -> Result<CaptureUpdate> {
        let mut update = CaptureUpdate::default();
        let sample = match self.first.take() {
            Some(first) => Some(first),
            None => self.pull(timeout)?,
        };
        if let Some(sample) = sample {
            let frame = copy_frame(&sample, pool)?;
            self.session.streams[self.index].set_pixels((frame.width, frame.height));
            update.cursor_visibility = Some(if self.session.embedded {
                CursorVisibility::InFrame
            } else {
                CursorVisibility::Shown
            });
            self.last = Some(frame.clone());
            update.frame = Some(frame);
        }
        if draw && (!self.drawing || update.frame.is_some()) {
            update.drawn = self.last.clone();
        }
        self.drawing = draw;
        Ok(update)
    }
}

fn pipeline(src: &gst::Element) -> Result<(gst::Pipeline, AppSink)> {
    let pipeline = gst::Pipeline::new();
    let convert = gst::ElementFactory::make("videoconvert").build()?;
    let caps = gst::Caps::builder("video/x-raw")
        .field("format", gst::List::new(["BGRx", "BGRA"]))
        .build();
    let sink = AppSink::builder()
        .caps(&caps)
        .max_buffers(1)
        .drop(true)
        .sync(false)
        .enable_last_sample(false)
        .wait_on_eos(false)
        .build();
    let elements = [src, &convert, sink.upcast_ref()];
    pipeline.add_many(elements)?;
    gst::Element::link_many(elements)?;
    Ok((pipeline, sink))
}

/// 用 VideoFrame 映射，不能假设 PipeWire 的行步长等于宽度乘四，或第一个像素在缓冲区开头。
fn copy_frame(sample: &gst::Sample, pool: &mut FramePool) -> Result<Arc<Frame>> {
    let info = VideoInfo::from_caps(sample.caps().context("missing video caps")?)?;
    let buffer = sample.buffer().context("missing video buffer")?;
    let image = VideoFrameRef::from_buffer_ref_readable(buffer, &info)?;
    let (w, h) = (image.width(), image.height());
    let row = w as usize * 4;
    let stride = usize::try_from(image.plane_stride()[0])?;
    ensure!(
        w > 0 && h > 0 && stride >= row,
        "invalid PipeWire frame dimensions"
    );
    let data = image.plane_data(0)?;
    ensure!(
        data.len() >= (h as usize - 1) * stride + row,
        "incomplete PipeWire frame"
    );
    let mut frame = pool.checkout(w, h);
    let f = Arc::get_mut(&mut frame).expect("unique frame");
    f.captured = Instant::now();
    let dst = f.pixels_mut();
    if stride == row {
        dst.copy_from_slice(&data[..row * h as usize]);
    } else {
        for (out, input) in dst.chunks_exact_mut(row).zip(data.chunks(stride)) {
            out.copy_from_slice(&input[..row]);
        }
    }
    pool.keep(&frame);
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_to_packed_bgra() {
        gst::init().unwrap();
        let src = gst::ElementFactory::make("videotestsrc")
            .property_from_str("pattern", "red")
            .property("num-buffers", 1i32)
            .build()
            .unwrap();
        let (pipeline, sink) = pipeline(&src).unwrap();
        pipeline.set_state(gst::State::Playing).unwrap();
        let sample = sink.try_pull_sample(gst::ClockTime::from_seconds(3));
        pipeline.set_state(gst::State::Null).unwrap();
        let frame = copy_frame(&sample.unwrap(), &mut FramePool::default()).unwrap();
        let pixels = frame.pixels().unwrap();
        assert_eq!(
            pixels.len(),
            frame.width as usize * frame.height as usize * 4
        );
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [0, 0, 255])
        );
    }
}
