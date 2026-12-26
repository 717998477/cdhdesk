//! 软件编码主力：x264 独立工作进程（无显卡虚拟机也能吃满多核）。
//!
//! OpenH264 的屏幕内容模式即使开多切片，单帧里也有约 20ms 的串行开销，最多只认 4 个线程，
//! 1080p 在 6 核无显卡虚拟机上只能跑到 33fps 左右。这里把 x264（ultrafast + zerolatency，
//! 切片线程 1:1 低延迟出帧）做成随安装包分发的 `x264-worker.exe`，通过 stdin/stdout 收发
//! 长度前缀的 I420 帧和 Annex B 码流，不依赖 MSVC 与 x264 的 ABI/运行库链接，也支持任意线程数。
//! 找不到工作进程（比如非 CI 的本地开发构建）时由上层自动回退 OpenH264。

use std::io::{BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use airhand_proto::session::{Codec, EncoderInfo};
use anyhow::{Result, anyhow, bail};
use yuvutils_rs::{YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix};

use super::{EncodedFrame, VideoEncoder};

const HANDSHAKE: u32 = 0x4841_4e44; // "HAND"

struct I420 {
    width: u32,
    height: u32,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

pub struct X264WorkerEncoder {
    child: Child,
    stdin: Box<dyn Write + Send>,
    stdout: BufReader<Box<dyn Read + Send>>,
    yuv: I420,
    info: EncoderInfo,
    kbps: u32,
}

fn worker_path() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("AIRHAND_X264_WORKER") {
        let p = std::path::PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let name = if cfg!(windows) { "x264-worker.exe" } else { "x264-worker" };
    let p = dir.join(name);
    p.is_file().then_some(p)
}

fn write_u32(w: &mut impl Write, v: u32) -> std::io::Result<()> {
    w.write_all(&v.to_le_bytes())
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

impl X264WorkerEncoder {
    /// `threads`：x264 编码线程数，0 = 自动（按 CPU 核数），1 = 单线程，>1 = 指定线程数。
    pub fn new(w: u32, h: u32, fps: u8, kbps: u32, threads: u16) -> Result<Self> {
        let path = worker_path().ok_or_else(|| anyhow!("x264 worker not found next to executable"))?;
        airhand_link::trace::line(
            "enc",
            format!(
                "软件编码：x264 多线程工作进程（{}），请求 {}（0=自动）线程，码率 {} kbps",
                path.display(),
                threads,
                kbps
            ),
        );
        let mut cmd = Command::new(&path);
        cmd.arg(w.to_string())
            .arg(h.to_string())
            .arg(fps.to_string())
            .arg(kbps.to_string())
            .arg(threads.to_string())
            .stderr(Stdio::null());
        #[cfg(windows)]
        let (mut child, stdin, stdout) = {
            use std::fs::File;
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            use std::os::windows::process::CommandExt;
            use windows::core::BOOL;
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::Security::SECURITY_ATTRIBUTES;
            use windows::Win32::System::Pipes::CreatePipe;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            // Windows 匿名管道默认只有 4 KiB 缓冲：一帧 1080p I420 有 2.5 MB，每帧要来回 600 多次
            // WriteFile/ReadFile，编码进程大半时间花在管道同步上。给足缓冲后整帧一次写入。
            let pipe = |size: usize| -> Result<(File, File)> {
                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: std::ptr::null_mut(),
                    bInheritHandle: BOOL(1),
                };
                let mut r = HANDLE::default();
                let mut w = HANDLE::default();
                unsafe { CreatePipe(&mut r, &mut w, Some(&sa), size as u32) }
                    .map_err(|e| anyhow!("CreatePipe({size}): {e}"))?;
                let r = unsafe { OwnedHandle::from_raw_handle(r.0) };
                let w = unsafe { OwnedHandle::from_raw_handle(w.0) };
                Ok((File::from(r), File::from(w)))
            };
            let (in_r, in_w) = pipe(4 * 1024 * 1024)?;
            let (out_r, out_w) = pipe(256 * 1024)?;
            cmd.stdin(Stdio::from(in_r))
                .stdout(Stdio::from(out_w))
                .creation_flags(CREATE_NO_WINDOW);
            let child = cmd.spawn().map_err(|e| anyhow!("spawn x264 worker: {e}"))?;
            (
                child,
                Box::new(in_w) as Box<dyn Write + Send>,
                Box::new(out_r) as Box<dyn Read + Send>,
            )
        };
        #[cfg(not(windows))]
        let (mut child, stdin, stdout) = {
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped());
            let mut child = cmd.spawn().map_err(|e| anyhow!("spawn x264 worker: {e}"))?;
            let stdin = child.stdin.take().ok_or_else(|| anyhow!("x264 worker stdin"))?;
            let stdout = child.stdout.take().ok_or_else(|| anyhow!("x264 worker stdout"))?;
            (
                child,
                Box::new(stdin) as Box<dyn Write + Send>,
                Box::new(stdout) as Box<dyn Read + Send>,
            )
        };
        let mut stdout = BufReader::with_capacity(256 * 1024, stdout);
        let hand = read_u32(&mut stdout).map_err(|e| anyhow!("x264 worker handshake: {e}"))?;
        if hand != HANDSHAKE {
            let _ = child.kill();
            let _ = child.wait();
            bail!("x264 worker handshake mismatch: {hand:#x}");
        }
        let (cw, ch) = (w.div_ceil(2) as usize, h.div_ceil(2) as usize);
        Ok(Self {
            child,
            stdin,
            stdout,
            yuv: I420 {
                width: w,
                height: h,
                y: vec![0; (w * h) as usize],
                u: vec![128; cw * ch],
                v: vec![128; cw * ch],
            },
            info: EncoderInfo {
                codec: Codec::H264,
                name: "x264".into(),
                hardware: false,
                width: w,
                height: h,
                stream: 0,
            },
            kbps,
        })
    }

    fn read_response(&mut self) -> Result<(bool, Vec<u8>)> {
        let len = read_u32(&mut self.stdout).map_err(|e| anyhow!("x264 worker read length: {e}"))?;
        let key = read_u32(&mut self.stdout).map_err(|e| anyhow!("x264 worker read key: {e}"))?;
        if len > 64 * 1024 * 1024 {
            bail!("x264 worker returned absurd frame size: {len}");
        }
        let mut data = vec![0u8; len as usize];
        if len > 0 {
            self.stdout
                .read_exact(&mut data)
                .map_err(|e| anyhow!("x264 worker read frame: {e}"))?;
        }
        Ok((key != 0, data))
    }
}

fn convert_bgra_to_i420(yuv: &mut I420, bgra: &[u8]) -> Result<()> {
    let (w, h) = (yuv.width, yuv.height);
    let cw = w.div_ceil(2);
    if w % 2 != 0 || h % 2 != 0 {
        let mut planar = YuvPlanarImageMut {
            y_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.y),
            y_stride: w,
            u_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.u),
            u_stride: cw,
            v_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.v),
            v_stride: cw,
            width: w,
            height: h,
        };
        return yuvutils_rs::bgra_to_yuv420(
            &mut planar,
            bgra,
            w * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .map_err(|e| anyhow!("color conversion failed: {e:?}"));
    }

    // 1080p 单线程 BGRA→I420 在每帧关键路径上要十几毫秒；按偶数行分条同时转。
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let want = threads.min((h / 64) as usize).max(1);
    if want <= 1 {
        let mut planar = YuvPlanarImageMut {
            y_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.y),
            y_stride: w,
            u_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.u),
            u_stride: cw,
            v_plane: yuvutils_rs::BufferStoreMut::Borrowed(&mut yuv.v),
            v_stride: cw,
            width: w,
            height: h,
        };
        return yuvutils_rs::bgra_to_yuv420(
            &mut planar,
            bgra,
            w * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .map_err(|e| anyhow!("color conversion failed: {e:?}"));
    }

    let rows_per = (((h as usize) + want - 1) / want + 1) & !1;
    let y_parts = yuv.y.chunks_mut(rows_per * w as usize);
    let u_parts = yuv.u.chunks_mut((rows_per / 2) * cw as usize);
    let v_parts = yuv.v.chunks_mut((rows_per / 2) * cw as usize);
    let b_parts = bgra.chunks(rows_per * w as usize * 4);
    let w4 = w * 4;
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (((yp, up), vp), bp) in y_parts.zip(u_parts).zip(v_parts).zip(b_parts) {
            handles.push(scope.spawn(move || -> Result<()> {
                let rows = (yp.len() / w as usize) as u32;
                let mut planar = YuvPlanarImageMut {
                    y_plane: yuvutils_rs::BufferStoreMut::Borrowed(yp),
                    y_stride: w,
                    u_plane: yuvutils_rs::BufferStoreMut::Borrowed(up),
                    u_stride: cw,
                    v_plane: yuvutils_rs::BufferStoreMut::Borrowed(vp),
                    v_stride: cw,
                    width: w,
                    height: rows,
                };
                yuvutils_rs::bgra_to_yuv420(
                    &mut planar,
                    bp,
                    w4,
                    YuvRange::Limited,
                    YuvStandardMatrix::Bt709,
                    YuvConversionMode::Balanced,
                )
                .map_err(|e| anyhow!("color conversion failed: {e:?}"))
            }));
        }
        let mut out = Ok(());
        for h in handles {
            match h.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => { out = Err(e); break; }
                Err(_) => { out = Err(anyhow!("color conversion thread panicked")); break; }
            }
        }
        out
    })
}

impl VideoEncoder for X264WorkerEncoder {
    fn info(&self) -> &EncoderInfo {
        &self.info
    }

    fn set_bitrate(&mut self, kbps: u32) {
        if kbps == self.kbps {
            return;
        }
        self.kbps = kbps;
        let bps = kbps.saturating_mul(1000);
        let r = (|| -> Result<()> {
            write_u32(&mut self.stdin, 1)?;
            write_u32(&mut self.stdin, bps)?;
            write_u32(&mut self.stdin, 0)?;
            self.stdin.flush()?;
            let _ = self.read_response()?;
            Ok(())
        })();
        if let Err(e) = r {
            airhand_link::trace::line("enc", format!("x264 改码率失败：{e:#}"));
        }
    }


    fn encode(&mut self, bgra: &[u8], force_key: bool) -> Result<Option<EncodedFrame>> {
        convert_bgra_to_i420(&mut self.yuv, bgra)?;

        let total = self.yuv.y.len() + self.yuv.u.len() + self.yuv.v.len();
        write_u32(&mut self.stdin, 0)?;
        write_u32(&mut self.stdin, u32::from(force_key))?;
        write_u32(&mut self.stdin, total as u32)?;
        self.stdin.write_all(&self.yuv.y)?;
        self.stdin.write_all(&self.yuv.u)?;
        self.stdin.write_all(&self.yuv.v)?;
        self.stdin.flush()?;

        let (key, data) = self.read_response()?;
        if data.is_empty() {
            return Ok(None);
        }
        Ok(Some(EncodedFrame {
            data,
            key,
            ltr: None,
        }))
    }
}

impl Drop for X264WorkerEncoder {
    fn drop(&mut self) {
        let _ = write_u32(&mut self.stdin, 2);
        let _ = write_u32(&mut self.stdin, 0);
        let _ = write_u32(&mut self.stdin, 0);
        let _ = self.stdin.flush();
        let deadline = Instant::now() + std::time::Duration::from_millis(150);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
