//! 每个桌面会话一份临时标注，画在被控端的透明、鼠标穿透窗口上。正常的桌面采集
//! 会把这些窗口带回控制端；不改原应用，不往视频编码管线里加工作。
//!
//! 首笔才开绘图线程。控制通道按顺序修改有界的历史，线程只取最新快照，慢的窗口
//! 操作不阻塞会话。撤回控制权、换屏或会话被取消时丢掉发送端，线程销毁自己的窗口。

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use airhand_proto::session::{Annotation, DisplayInfo, HostMsg, StreamView};
use anyhow::Result;
use tracing::warn;

#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "x11.rs"]
mod native;

const MAX_STROKES: usize = 128;
const MAX_POINTS: usize = 16384;

#[derive(Default)]
pub(super) struct Annotations {
    generation: u32,
    offered: bool,
    worker: Option<Worker>,
}

impl Annotations {
    /// 换屏，即使新显示器与旧显示器同号，也不能把路上的笔迹画过去。
    pub fn update(&mut self, allowed: bool, reset: bool) -> Option<HostMsg> {
        let allowed = allowed && self.worker.as_ref().is_none_or(|w| !w.thread.is_finished());
        if self.offered == allowed && !(allowed && reset) {
            return None;
        }
        self.worker = None;
        self.offered = allowed;
        if allowed {
            self.generation = self.generation.wrapping_add(1).max(1);
        }
        Some(HostMsg::Annotation {
            generation: if allowed { self.generation } else { 0 },
        })
    }

    pub fn apply(
        &mut self,
        generation: u32,
        action: Annotation,
        displays: &[DisplayInfo],
        view: &[StreamView],
    ) {
        if !self.offered || generation != self.generation {
            return;
        }
        let stroke = match action {
            Annotation::Stroke {
                display,
                color,
                width,
                points,
            } => {
                let Some(d) = displays.get(display as usize) else {
                    return;
                };
                if !view.iter().any(|v| v.display == display) || d.width == 0 || d.height == 0 {
                    return;
                }
                Some(Stroke {
                    display: d.clone(),
                    color,
                    width,
                    points: points
                        .into_iter()
                        .map(|(x, y)| [pixel(x, d.width), pixel(y, d.height)])
                        .collect(),
                })
            }
            Annotation::Undo => None,
            Annotation::Clear => {
                self.clear();
                return;
            }
        };
        if self.worker.is_none() && stroke.is_some() {
            match Worker::start() {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => warn!("can't start the annotation thread: {e}"),
            }
        }
        if let Some(worker) = &self.worker {
            let mut history = worker.history.lock().unwrap();
            if let Some(stroke) = stroke {
                history.push(stroke);
            } else {
                history.strokes.pop_back();
            }
            worker.wake();
        }
    }

    fn clear(&mut self) {
        if let Some(worker) = &self.worker {
            worker.history.lock().unwrap().strokes.clear();
            worker.wake();
        }
    }
}

fn pixel(value: u16, size: u32) -> i32 {
    ((value as u64 * (size - 1) as u64 + 32767) / 65535) as i32
}

struct Stroke {
    display: DisplayInfo,
    color: u32,
    width: u8,
    points: Vec<[i32; 2]>,
}

impl Stroke {
    fn pens(&self) -> [(u8, u32); 2] {
        [(self.width + 2, 0x242424), (self.width, self.color)]
    }
}

#[derive(Default)]
struct History {
    strokes: VecDeque<Arc<Stroke>>,
}

impl History {
    fn push(&mut self, stroke: Stroke) {
        self.strokes.push_back(Arc::new(stroke));
        let mut points = self.strokes.iter().map(|s| s.points.len()).sum::<usize>();
        while self.strokes.len() > MAX_STROKES || points > MAX_POINTS {
            points -= self.strokes.pop_front().unwrap().points.len();
        }
    }
}

struct Worker {
    history: Arc<Mutex<History>>,
    changed: mpsc::SyncSender<()>,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    fn start() -> Result<Self> {
        let history = Arc::new(Mutex::new(History::default()));
        let shared = history.clone();
        let (changed, rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("annotations".into())
            .spawn(move || {
                if let Err(e) = super::dpi_aware(|| run(rx, shared)) {
                    warn!("can't display annotations: {e:#}");
                }
            })?;
        Ok(Self {
            history,
            changed,
            thread,
        })
    }

    fn wake(&self) {
        // 已经有一次唤醒在等，绘图线程也会拿到最新的全部笔迹。
        let _ = self.changed.try_send(());
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // 即使还有一次唤醒没处理，也不要重画旧笔迹。
        self.history.lock().unwrap().strokes.clear();
    }
}

fn run(rx: mpsc::Receiver<()>, history: Arc<Mutex<History>>) -> Result<()> {
    let mut windows = HashMap::new();
    loop {
        #[cfg(windows)]
        let changed = if windows.is_empty() {
            rx.recv().is_ok()
        } else {
            native::pump();
            match rx.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(()) => true,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => false,
            }
        };
        #[cfg(not(windows))]
        let changed = rx.recv().is_ok();
        if !changed {
            return Ok(());
        }
        let snapshot = history.lock().unwrap().strokes.clone();
        let mut by_display = HashMap::<u8, Vec<&Stroke>>::new();
        for stroke in &snapshot {
            by_display
                .entry(stroke.display.index)
                .or_default()
                .push(stroke);
        }
        windows.retain(|i, _| by_display.contains_key(i));
        for (i, strokes) in by_display {
            if let std::collections::hash_map::Entry::Vacant(e) = windows.entry(i) {
                e.insert(native::Window::new(&strokes[0].display)?);
            }
            windows[&i].paint(&strokes)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_stale_layout_unseen_display_and_viewers() {
        let mut marks = Annotations::default();
        let displays = [super::super::session::fallback_display()];
        let stroke = || Annotation::Stroke {
            display: 0,
            color: 0xff0000,
            width: 3,
            points: vec![(0, 0), (1, 1)],
        };
        let view = [StreamView::display(0)];
        assert!(matches!(
            marks.update(true, false),
            Some(HostMsg::Annotation { generation: 1 })
        ));
        marks.apply(1, stroke(), &displays, &[]);
        assert!(marks.worker.is_none());
        assert!(marks.update(true, false).is_none());
        assert!(matches!(
            marks.update(true, true),
            Some(HostMsg::Annotation { generation: 2 })
        ));
        marks.apply(1, stroke(), &displays, &view);
        assert!(marks.worker.is_none());
        assert!(matches!(
            marks.update(false, false),
            Some(HostMsg::Annotation { generation: 0 })
        ));
        marks.apply(2, stroke(), &displays, &view);
        assert!(marks.worker.is_none());
    }

    #[test]
    fn maps_edges_and_bounds_the_history() {
        assert_eq!(
            [pixel(0, 1920), pixel(32768, 1920), pixel(65535, 1920)],
            [0, 960, 1919]
        );
        let mut history = History::default();
        for i in 0..=MAX_STROKES {
            history.push(Stroke {
                display: super::super::session::fallback_display(),
                color: i as u32,
                width: 3,
                points: vec![[0, 0]; 2],
            });
        }
        assert_eq!(history.strokes.front().unwrap().color, 1);
        for _ in 0..8 {
            history.push(Stroke {
                display: super::super::session::fallback_display(),
                color: 1,
                width: 3,
                points: vec![[0, 0]; 2048],
            });
        }
        assert_eq!(history.strokes.len(), 8);
    }

    /// 在已解锁的 Windows 桌面或 Xvfb 里运行。不注入输入，只检查一小块区域的采集像素。
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore]
    fn annotations_in_desktop_capture() {
        use crate::host::capture;
        use std::time::{Duration, Instant};

        let main = capture::displays().into_iter().find(|d| d.primary).unwrap();
        let screen = DisplayInfo {
            x: main.x + 64,
            y: main.y + 64,
            width: 100,
            height: 60,
            ..main.clone()
        };
        let sub = capture::subscribe(main.index, 30, 0, false);
        let mut seq = 0;
        let mut wait_for = |red: bool, green: bool| {
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until {
                sub.slot()
                    .wait_change(seq, 0, Duration::from_millis(50), false);
                if let Some((s, f)) = sub.slot().try_newer(seq, false) {
                    seq = s;
                    let pos = ((94 * f.width + 114) * 4) as usize;
                    let [b, g, r, _] = f.pixels().unwrap()[pos..pos + 4] else {
                        unreachable!()
                    };
                    if red == (r > 200 && g < 40 && b < 40)
                        && green == (g > 200 && r < 40 && b < 40)
                    {
                        return;
                    }
                }
            }
            panic!(
                "didn't see red={red} green={green}: {:?}",
                sub.slot().error()
            );
        };
        let mut board = Annotations::default();
        board.update(true, false);
        let stroke = |color| Annotation::Stroke {
            display: 0,
            color,
            width: 8,
            points: vec![(0, 32768), (65535, 32768)],
        };
        let displays = [screen];
        let mut send = |action| board.apply(1, action, &displays, &[StreamView::display(0)]);
        #[cfg(windows)]
        let hit = || {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;
            super::super::dpi_aware(|| unsafe {
                WindowFromPoint(POINT {
                    x: main.x + 114,
                    y: main.y + 94,
                })
            })
        };
        #[cfg(windows)]
        let before = hit();
        send(stroke(0xff0000));
        wait_for(true, false);
        #[cfg(windows)]
        assert_eq!(hit(), before, "the annotation intercepted a click");
        send(stroke(0x00ff00));
        wait_for(false, true);
        send(Annotation::Undo);
        wait_for(true, false);
        send(Annotation::Clear);
        wait_for(false, false);
        send(stroke(0xff0000));
        wait_for(true, false);
        drop(board);
        wait_for(false, false);
    }
}
