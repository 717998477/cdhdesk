//! macOS 控制端：网络任务只移交压缩包，VideoToolbox 顺序解码，Metal 独立取最新画面。
//! 解码器不能漏参考帧；显示线程等 drawable 时，尚未显示的旧帧可以直接被下一帧替换。
mod sample;
#[cfg(target_os = "macos")]
mod surface;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use airhand_link::console::{NativeVideo, VideoNotify, VideoRect, VideoStatus};
use airhand_proto::media::{self, VideoHeader};
use airhand_proto::session::Codec;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[cfg(target_os = "macos")]
pub fn enabled() -> bool {
    std::env::var_os("AIRHAND_DISABLE_METAL").is_none()
}

#[cfg(target_os = "macos")]
pub fn decoder_script() -> String {
    let codecs = if enabled() {
        surface::codecs()
    } else {
        Vec::new()
    };
    format!("window.__AIRHAND_METAL_CODECS__ = {codecs:?};")
}

/// `WebviewWindow::set_background_color` 同时设置窗口和 WebView；只清除 WebView 的底色。
/// 窗口保持不透明，平时仍由网页绘制整张背景，不需要透明窗口或更改窗口样式。
#[cfg(target_os = "macos")]
pub fn clear_webview_background(window: &tauri::WebviewWindow) {
    if enabled() {
        let _ = window
            .as_ref()
            .set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    }
}

#[cfg(target_os = "macos")]
pub fn output(app: &tauri::AppHandle) -> Option<Arc<dyn NativeVideo>> {
    if !enabled() {
        return None;
    }
    let app = app.clone();
    Some(Arc::new(Output {
        slot: Mutex::default(),
        open: Arc::new(move |rect| surface::open(&app, rect)),
    }))
}

trait Decoder: Send + 'static {
    type Image: Send + 'static;
    fn configure(&mut self, config: &Config) -> bool;
    fn decode(&mut self, bytes: &[u8], pts: u64) -> Option<Self::Image>;
}

struct Picture<I> {
    image: I,
    width: u16,
    height: u16,
    decode_ms: f32,
}

trait Renderer<I> {
    fn layout(&mut self, rect: VideoRect);
    fn draw(&mut self, picture: &Picture<I>) -> bool;
    /// drawable 的呈现回调计数，不是网络包数或提交的命令缓冲数。
    fn presented(&self) -> Option<u64>;
}

struct Output<D: Decoder, R> {
    slot: Mutex<Option<Slot<D::Image>>>,
    open: Arc<dyn Fn(VideoRect) -> Option<(D, R)> + Send + Sync>,
}

/// 每次接管独立一份；不在锁内解码、等主线程、等 drawable 或释放旧像素缓冲。
struct Playback<I> {
    live: AtomicBool,
    prepared: AtomicBool,
    pending: Mutex<Pending<I>>,
    wake: Condvar,
    notify: VideoNotify,
}

struct Pending<I> {
    rect: Option<VideoRect>,
    picture: Option<Picture<I>>,
}

impl<I> Playback<I> {
    fn new(notify: VideoNotify) -> Self {
        Self {
            live: AtomicBool::new(true),
            prepared: AtomicBool::new(false),
            pending: Mutex::new(Pending {
                rect: None,
                picture: None,
            }),
            wake: Condvar::new(),
            notify,
        }
    }

    fn running(&self) -> bool {
        self.live.load(Ordering::Acquire)
    }

    fn stop(&self) -> bool {
        // 与 next 检查条件并进入等待互斥，避免切走标签后丢失唤醒、旧视图多留一个超时周期。
        let _pending = self.pending.lock().unwrap();
        let was_live = self.live.swap(false, Ordering::AcqRel);
        self.wake.notify_one();
        was_live
    }

    fn fail(&self, why: &'static str) {
        // 解码、显示、入队都可能同时失败，只有第一个失败者通知前端进行回退。
        if self.stop() {
            tracing::warn!("Metal: {why}, switching to WebCodecs");
            (self.notify)(VideoStatus::Failed);
        }
    }

    fn publish(&self, picture: Picture<I>) {
        let old = self.pending.lock().unwrap().picture.replace(picture);
        self.wake.notify_one();
        drop(old);
    }

    fn next(&self) -> Pending<I> {
        let (mut p, _) = self
            .wake
            .wait_timeout_while(
                self.pending.lock().unwrap(),
                Duration::from_millis(250),
                |p| self.running() && p.rect.is_none() && p.picture.is_none(),
            )
            .unwrap();
        Pending {
            rect: p.rect.take(),
            picture: p.picture.take(),
        }
    }
}

struct Slot<I> {
    ch: u32,
    generation: u32,
    playback: Arc<Playback<I>>,
    tx: mpsc::SyncSender<Input>,
    budget: Arc<Semaphore>,
}

struct Input(VideoHeader, Vec<u8>, OwnedSemaphorePermit);

impl<I> Slot<I> {
    fn push(&self, header: VideoHeader, packet: Vec<u8>) {
        let permit = self
            .budget
            .clone()
            .try_acquire_many_owned(packet.len() as u32);
        if !permit.is_ok_and(|permit| self.tx.try_send(Input(header, packet, permit)).is_ok()) {
            self.playback.fail("compressed input queue full");
        }
    }
}

impl<I> Drop for Slot<I> {
    fn drop(&mut self) {
        self.playback.stop();
    }
}

impl<D: Decoder, R: Renderer<D::Image> + 'static> NativeVideo for Output<D, R> {
    fn layout(&self, ch: u32, generation: u32, rect: VideoRect, notify: VideoNotify) {
        if !(rect.w > 0.0
            && rect.h > 0.0
            && rect.x >= -0.01
            && rect.y >= -0.01
            && rect.x + rect.w <= 1.01
            && rect.y + rect.h <= 1.01)
        {
            self.close(ch);
            notify(VideoStatus::Failed);
            return;
        }
        let mut slot = self.slot.lock().unwrap();
        if let Some(current) = slot.as_ref()
            && (current.ch, current.generation) == (ch, generation)
        {
            current.playback.pending.lock().unwrap().rect = Some(rect);
            current.playback.wake.notify_one();
            return;
        }
        *slot = None;
        let (tx, rx) = mpsc::sync_channel(24);
        let playback = Arc::new(Playback::new(notify));
        let run = playback.clone();
        let open = self.open.clone();
        let result = std::thread::Builder::new()
            .name("airhand-metal".into())
            .spawn(move || {
                if !run.running() {
                    return;
                }
                let Some((decoder, mut renderer)) = open(rect) else {
                    run.fail("cannot open native output");
                    return;
                };
                if !run.running() {
                    return;
                }
                let decoding = run.clone();
                if std::thread::Builder::new()
                    .name("airhand-vt".into())
                    .spawn(move || {
                        if let Err(why) = decode(decoder, rx, &decoding) {
                            decoding.fail(why);
                        }
                    })
                    .is_err()
                {
                    run.fail("cannot start decoder thread");
                    return;
                }
                // 首次编译管线可能比在途窗口还慢。准备好才接管，之前 Worker 照常解码和确认。
                run.prepared.store(true, Ordering::Release);
                (run.notify)(VideoStatus::Prepared);
                if let Err(why) = render(&mut renderer, &run) {
                    run.fail(why);
                }
            });
        if result.is_err() {
            playback.fail("cannot start display thread");
            return;
        }
        *slot = Some(Slot {
            ch,
            generation,
            playback,
            tx,
            budget: Arc::new(Semaphore::new(media::MAX_VIDEO_PACKET)),
        });
    }

    fn close(&self, ch: u32) {
        let mut slot = self.slot.lock().unwrap();
        if slot.as_ref().is_some_and(|s| s.ch == ch) {
            *slot = None;
        }
    }

    fn submit(&self, ch: u32, header: &VideoHeader, packet: Vec<u8>) -> Result<(), Vec<u8>> {
        let slot = self.slot.lock().unwrap();
        let Some(s) = slot.as_ref().filter(|s| {
            s.ch == ch && s.playback.running() && s.playback.prepared.load(Ordering::Acquire)
        }) else {
            return Err(packet);
        };
        s.push(*header, packet);
        Ok(())
    }
}

struct Config {
    codec: Codec,
    width: u16,
    height: u16,
    parameters: sample::Parameters,
}

fn decode<D: Decoder>(
    mut decoder: D,
    rx: mpsc::Receiver<Input>,
    run: &Playback<D::Image>,
) -> Result<(), &'static str> {
    let mut config: Option<Config> = None;
    let mut decode_ms = 0.0;
    while run.running() {
        let Input(h, packet, _permit) = match rx.recv_timeout(Duration::from_millis(250)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Ok(input) => input,
        };
        if !run.running() {
            break;
        }
        if config.is_none() && !h.key {
            continue; // 接管时还在路上的增量帧
        }
        let data = media::payload(&packet).ok_or("invalid video packet")?;
        let sample = sample::parse(h.codec, data).ok_or("invalid bitstream")?;
        let same_format = config
            .as_ref()
            .is_some_and(|c| (c.codec, c.width, c.height) == (h.codec, h.width, h.height));
        // 后续 IDR 可以省去相同的参数集；换格式或尺寸后不能沿用。
        let new_params = h.key
            && !sample.parameters.iter().all(Vec::is_empty)
            && config
                .as_ref()
                .is_some_and(|c| c.parameters != sample.parameters);
        if !same_format || new_params {
            if !h.key {
                return Err("format change without a keyframe");
            }
            let new = Config {
                codec: h.codec,
                width: h.width,
                height: h.height,
                parameters: sample.parameters,
            };
            if !decoder.configure(&new) {
                return Err("unsupported decoder configuration");
            }
            config = Some(new);
            decode_ms = 0.0;
        }
        let start = Instant::now();
        let image = decoder
            .decode(&sample.bytes, h.capture_us)
            .ok_or("VideoToolbox decode failed")?;
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        decode_ms = if decode_ms == 0.0 {
            ms
        } else {
            decode_ms * 0.9 + ms * 0.1
        };
        run.publish(Picture {
            image,
            width: h.width,
            height: h.height,
            decode_ms,
        });
    }
    Ok(())
}

fn render<I>(renderer: &mut impl Renderer<I>, run: &Playback<I>) -> Result<(), &'static str> {
    let mut presented = 0;
    let mut observed = 0;
    let mut last_report = Instant::now();
    let mut waiting = None;
    let mut last = None;
    let mut size = None;
    while run.running() {
        let Pending { rect, picture } = run.next();
        if !run.running() {
            break;
        }
        let redraw = picture.is_some() || rect.is_some();
        if let Some(rect) = rect {
            renderer.layout(rect);
        }
        if picture.is_some() {
            last = picture;
        }
        if let Some(frame) = &last
            && redraw
        {
            if !renderer.draw(frame) {
                return Err("Metal draw failed");
            }
            if !run.running() {
                break;
            }
            waiting.get_or_insert_with(Instant::now);
            if size != Some((frame.width, frame.height)) {
                size = Some((frame.width, frame.height));
                // 先提交首帧，再让网页露出原生层。不能等 presented 回调才取消遮挡：
                // 合成器有权丢弃被完全挡住的 drawable。
                (run.notify)(VideoStatus::Ready {
                    width: frame.width,
                    height: frame.height,
                });
            }
        }
        let count = renderer.presented().ok_or("Metal command failed")?;
        if count != observed {
            observed = count;
            waiting = None;
        }
        if waiting.is_some_and(|t: Instant| t.elapsed() > Duration::from_secs(2)) {
            return Err("no drawable presented");
        }
        let dt = last_report.elapsed().as_secs_f32();
        if dt >= 1.0 {
            (run.notify)(VideoStatus::Stats {
                decode_ms: last.as_ref().map_or(0.0, |p| p.decode_ms),
                presented_fps: (count - presented) as f32 / dt,
            });
            last_report = Instant::now();
            presented = count;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct FakeDecoder {
        configurations: Arc<AtomicUsize>,
    }

    impl Decoder for FakeDecoder {
        type Image = u64;

        fn configure(&mut self, config: &Config) -> bool {
            self.configurations.fetch_add(1, Ordering::Relaxed);
            config.parameters[0] == [0x67, 1] && config.parameters[1] == [0x68, 2]
        }

        fn decode(&mut self, bytes: &[u8], pts: u64) -> Option<u64> {
            (bytes == [0, 0, 0, 2, 0x65, 3]).then_some(pts)
        }
    }

    struct FakeDisplay(u64);

    impl Renderer<u64> for FakeDisplay {
        fn layout(&mut self, _: VideoRect) {}

        fn draw(&mut self, _: &Picture<u64>) -> bool {
            self.0 += 1;
            true
        }

        fn presented(&self) -> Option<u64> {
            Some(self.0)
        }
    }

    const RECT: VideoRect = VideoRect {
        x: 0.,
        y: 0.,
        w: 1.,
        h: 1.,
    };

    #[test]
    fn only_the_active_channel_is_taken_and_decoder_failure_releases_it() {
        let (tx, rx) = mpsc::channel();
        let notify: VideoNotify = Arc::new(move |s| {
            let _ = tx.send(s);
        });
        let event = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let configs = Arc::new(AtomicUsize::new(0));
        let count = configs.clone();
        let output = Output {
            slot: Mutex::default(),
            open: Arc::new(move |_| {
                Some((
                    FakeDecoder {
                        configurations: count.clone(),
                    },
                    FakeDisplay(0),
                ))
            }),
        };
        let key = VideoHeader {
            key: true,
            width: 1920,
            height: 1080,
            ..Default::default()
        };
        let send = |ch, header: VideoHeader| {
            let mut packet = header.encode().to_vec();
            packet.extend_from_slice(&[0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x65, 3]);
            output.submit(ch, &header, packet)
        };
        assert!(send(1, key).is_err());
        output.layout(1, 1, RECT, notify.clone());
        assert!(matches!(event(), VideoStatus::Prepared));
        assert!(send(2, key).is_err());
        // 切换时收到的增量帧只确认；新关键帧才开始解码。
        let delta = VideoHeader {
            key: false,
            reference: Some(5),
            ..key
        };
        output.submit(1, &delta, delta.encode().to_vec()).unwrap();
        send(1, key).unwrap();
        assert!(matches!(
            event(),
            VideoStatus::Ready {
                width: 1920,
                height: 1080
            }
        ));
        output.layout(1, 1, RECT, notify.clone());
        output.close(2);
        send(1, key).unwrap();
        send(1, delta).unwrap(); // 带 TLV 的长头
        send(
            1,
            VideoHeader {
                width: 1280,
                height: 720,
                ..key
            },
        )
        .unwrap();
        assert!(matches!(
            event(),
            VideoStatus::Ready {
                width: 1280,
                height: 720
            }
        ));
        assert_eq!(configs.load(Ordering::Relaxed), 2);
        output.submit(1, &key, key.encode().to_vec()).unwrap();
        assert!(matches!(event(), VideoStatus::Failed));
        assert!(send(1, key).is_err());
        output.layout(1, 2, RECT, notify);
        assert!(matches!(event(), VideoStatus::Prepared));
        output.close(1);
        assert!(send(1, key).is_err());
    }

    #[test]
    fn bounded_queue_does_not_block_the_network_or_repeat_failure() {
        let (tx, _rx) = mpsc::sync_channel(1);
        let (events, rx) = mpsc::channel();
        let slot = Slot::<u64> {
            ch: 7,
            generation: 1,
            playback: Arc::new(Playback::new(Arc::new(move |s| events.send(s).unwrap()))),
            tx,
            budget: Arc::new(Semaphore::new(2)),
        };
        slot.push(VideoHeader::default(), vec![1]);
        slot.push(VideoHeader::default(), vec![2]);
        slot.playback.fail("simultaneous render error");
        assert!(!slot.playback.running());
        assert!(matches!(rx.try_recv(), Ok(VideoStatus::Failed)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn blocked_draw_does_not_block_decoding_and_only_the_latest_frame_survives() {
        struct Blocked {
            drawn: mpsc::Sender<u64>,
            resume: mpsc::Receiver<()>,
            count: u64,
        }
        impl Renderer<u64> for Blocked {
            fn layout(&mut self, _: VideoRect) {}
            fn draw(&mut self, picture: &Picture<u64>) -> bool {
                self.drawn.send(picture.image).unwrap();
                if self.count == 0 {
                    self.resume.recv_timeout(Duration::from_secs(2)).unwrap();
                }
                self.count += 1;
                true
            }
            fn presented(&self) -> Option<u64> {
                Some(self.count)
            }
        }
        let run = Playback::new(Arc::new(|_| {}));
        let (drawn, events) = mpsc::channel();
        let (resume, wait) = mpsc::channel();
        let event = || events.recv_timeout(Duration::from_secs(2)).unwrap();
        let mut display = Blocked {
            drawn,
            resume: wait,
            count: 0,
        };
        std::thread::scope(|scope| {
            let rendering = scope.spawn(|| render(&mut display, &run));
            run.publish(Picture {
                image: 0,
                width: 1280,
                height: 720,
                decode_ms: 0.,
            });
            assert_eq!(event(), 0);
            let (tx, rx) = mpsc::channel();
            for pts in 1..=10 {
                let h = VideoHeader {
                    key: pts == 1,
                    capture_us: pts,
                    width: 1920,
                    height: 1080,
                    ..Default::default()
                };
                let mut packet = h.encode().to_vec();
                if h.key {
                    packet.extend_from_slice(&[0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2]);
                }
                packet.extend_from_slice(&[0, 0, 1, 0x65, 3]);
                let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
                tx.send(Input(h, packet, permit)).unwrap();
            }
            drop(tx);
            // 解码完成时显示线程仍在等第一个 drawable。
            decode(
                FakeDecoder {
                    configurations: Arc::default(),
                },
                rx,
                &run,
            )
            .unwrap();
            assert_eq!(
                run.pending.lock().unwrap().picture.as_ref().unwrap().image,
                10
            );
            resume.send(()).unwrap();
            assert_eq!(event(), 10);
            // 静止桌面改变布局也能重画，且无需等解码线程。
            run.pending.lock().unwrap().rect = Some(RECT);
            run.wake.notify_one();
            assert_eq!(event(), 10);
            run.stop();
            rendering.join().unwrap().unwrap();
        });
    }
}
