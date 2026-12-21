//! 视频编码。
//!
//! * **硬件编码**（优先）：Windows Media Foundation 硬件 MFT（NVENC / Quick Sync / AMF），
//!   支持 H.264 / H.265 / AV1；macOS VideoToolbox，支持 H.264 / H.265；
//!   Linux GStreamer VA-API（Intel / AMD）与 NVENC（NVIDIA），支持 H.264 / H.265 / AV1。几乎不占用 CPU；
//! * **软件编码**：OpenH264 屏幕内容模式兜底。Windows / Linux 也可手动选择 libaom 真彩模式；
//! * **RIV Hybrid**：无损桌面 + 视频。Windows x64 在 NVIDIA 采集设备上按控制端能力选择 AV1、HEVC 或 H.264。
//!
//! 被控端只在画面变化时才编码，静止画面完全不占带宽。
//!
//! # 画面怎么到编码器
//!
//! * **GPU 零拷贝**（硬件编码、画面在 GPU 上时）：画面不离开显卡。Windows 用 `ID3D11VideoProcessor` 缩放并转成 NV12，
//!   `MFCreateDXGISurfaceBuffer` 直接交给硬件 MFT（见 mf.rs）；macOS 的 ScreenCaptureKit 采集时就按编码尺寸输出 NV12，
//!   `CVPixelBuffer` 原样交给 VideoToolbox（见 vt.rs、`capture/sck.rs`）。省掉了读回、大块拷贝、CPU 缩放和色彩转换
//!   （4K、Retina 屏上这些加起来每帧十几毫秒）；
//! * **CPU 回退**：软件编码、Linux（X11 采集在内存里，转换 NV12 后交给 GStreamer 硬件编码器）或显卡不支持零拷贝时，
//!   读出 BGRA，按需缩放并转换成 YUV 4:2:0（真彩模式直接转 4:4:4）。

#[cfg(any(windows, target_os = "linux"))]
mod av1;
#[cfg(any(windows, target_os = "linux"))]
mod av1_high;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod mf;
#[cfg(windows)]
pub(super) use mf::probe_adapter;
#[cfg(any(windows, target_os = "linux"))]
mod riv;
mod software;
mod x264_worker;
#[cfg(target_os = "macos")]
mod vt;

use std::sync::OnceLock;

use airhand_proto::session::{Codec, EncoderInfo, Notice, QualitySettings};
use anyhow::{Context, Result, anyhow, bail};
use fast_image_resize as fir;
use tracing::info;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use tracing::warn;

use super::capture::{Frame, GpuFrame};

/// 硬件编码器普遍支持的最大分辨率（同时也是 OpenH264 Level 5.2 的上限）
const MAX_LONG: u32 = 3840;
const MAX_SHORT: u32 = 2160;
const MIN_SIDE: u32 = 64;

/// 缩放时每条至少这么多行：太小的画面分条不划算
const MIN_STRIPE_ROWS: u32 = 128;

/// 缩放分成几条同时做（编码线程自己做其中一条）：一半的核，最多 4 条。
///
/// 缩放在每一帧的关键路径上（采集 → 缩放 → 色彩转换 → 编码 → 发送），省下的时间直接就是每帧的延迟。
/// 实测 Apple M1、30 fps、2880×1800 → 1728×1080：单线程约 18.5 ms，分 4 条约 9 ms；
/// 代价是 CPU 总时间多出约 80%（多出来的核频率低一些，有的落在能效核上）。只在画面变化、需要缩放时才有
fn resize_threads() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get() / 2)
            .clamp(1, 4)
    })
}

/// 把 `src` 缩放进 `dst`（紧密排列的 `w`×`h` BGRA）：按输出的行分成几条，每条用自己的缩放器同时缩放。
///
/// 每条只裁出对应的源区域，卷积仍然会用到区域外的像素，所以结果与整幅缩放逐像素相同
///（见测试 `striped_resize_matches_whole`）。
fn resize_striped(
    src: &fir::images::ImageRef,
    (src_w, src_h): (u32, u32),
    dst: &mut [u8],
    (w, h): (u32, u32),
    resizers: &mut [fir::Resizer],
) -> Result<()> {
    let n = (resizers.len() as u32).min(h / MIN_STRIPE_ROWS).max(1);
    let rows = h.div_ceil(n);
    let scale = src_h as f64 / h as f64;
    let job = |r: &mut fir::Resizer, y0: u32, band: &mut [u8]| -> Result<()> {
        let rows = (band.len() / (w as usize * 4)) as u32;
        let mut img = fir::images::Image::from_slice_u8(w, rows, band, fir::PixelType::U8x4)
            .map_err(|e| anyhow!("invalid target image: {e}"))?;
        let opts = fir::ResizeOptions::new()
            .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::CatmullRom))
            .use_alpha(false)
            .crop(0.0, y0 as f64 * scale, src_w as f64, rows as f64 * scale);
        r.resize(src, &mut img, &opts).context("scaling failed")
    };
    let job = &job;
    let mut bands = dst
        .chunks_mut((rows * w * 4) as usize)
        .zip(resizers.iter_mut())
        .enumerate();
    let Some((_, (first, first_resizer))) = bands.next() else {
        return Ok(());
    };
    std::thread::scope(|s| {
        let others: Vec<_> = bands
            .map(|(i, (band, r))| {
                s.spawn(move || {
                    super::capture::raise_priority();
                    job(r, i as u32 * rows, band)
                })
            })
            .collect();
        let mine = job(first_resizer, 0, first);
        for t in others {
            t.join()
                .map_err(|_| anyhow!("a scaling thread panicked"))??;
        }
        mine
    })
}

#[derive(Default)]
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub key: bool,
    /// 编码器报告的长期参考帧（只有 [`VideoEncoder::ltr_slots`] 不为 0 的编码器才有）
    pub ltr: Option<LtrReport>,
}

/// 下一帧的长期参考帧控制（见 `airhand_link::refs`）。只对 [`VideoEncoder::ltr_slots`] 不为 0 的编码器有意义，
/// 编完那一帧就失效
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LtrControl {
    /// 把这一帧标成长期参考帧，放进这个槽位（替换掉槽位里原来的）
    pub mark: Option<u8>,
    /// 这一帧只参考这个槽位里的长期参考帧；之后的帧也不再参考这一帧之前的短期参考帧、别的槽位
    /// （参考帧失效：它们控制端可能没有）
    pub recover: Option<u8>,
}

/// 编码器报告的这一帧的长期参考帧（编码器在关键帧之后可能自己标几帧）
pub use airhand_link::refs::LtrReport;

pub trait VideoEncoder {
    fn info(&self) -> &EncoderInfo;
    /// 更新目标码率。支持动态码率的后端（OpenH264、libaom、Media Foundation、VideoToolbox、Linux NVENC）
    /// 会不重建编码器、不产生关键帧地直接生效；无法无关键帧调码率的后端（如 Linux VA-API）
    /// 可能延迟到持续变化或下次关键帧时再下发，并开启新 GOP（由 [`EncodedFrame::key`] 反映实际输出）。
    /// Linux NVENC 的码率持续变化一倍以上时还会按新码率重设 VBV，同样出一个关键帧。
    fn set_bitrate(&mut self, kbps: u32);
    /// 静止后是否需要用上一张采集再补画质。已经无损的桌面不用再读回、缩放。
    fn request_refinement(&mut self) -> bool {
        true
    }
    /// 能控制几个长期参考帧的槽位（0：不能，丢了帧只能编关键帧，见 `airhand_link::refs`）
    fn ltr_slots(&self) -> u8 {
        0
    }
    /// 下一帧的长期参考帧控制（[`Self::ltr_slots`] 为 0 时不用调用）
    fn set_ltr(&mut self, _ctl: LtrControl) {}
    /// 编码一帧 BGRA（尺寸已经等于输出尺寸，stride = width * 4）。
    fn encode(&mut self, bgra: &[u8], force_key: bool) -> Result<Option<EncodedFrame>>;
    /// 这个编码器直接编码 GPU 上的画面（[`Self::encode_gpu`]）。是的话只会收到同一路采集的画面
    fn takes_gpu(&self) -> bool {
        false
    }
    /// 编码 GPU 上的一帧：尺寸是采集的尺寸，编码器自己在 GPU 上缩放、转换颜色
    fn encode_gpu(&mut self, _frame: &GpuFrame, _force_key: bool) -> Result<Option<EncodedFrame>> {
        bail!("this encoder only takes frames in memory")
    }
}

fn crop_only((src_w, src_h): (u32, u32), (w, h): (u32, u32)) -> bool {
    src_w >= w && src_h >= h && src_w - w <= 1 && src_h - h <= 1
}

/// 根据短边上限计算基础分辨率（偶数、不超过编码器上限）。`max_short = 0` 表示不限制。
pub fn target_size(src_w: u32, src_h: u32, max_short: u16) -> (u32, u32) {
    let (mut w, mut h) = (src_w as f64, src_h as f64);
    let short = w.min(h);
    if max_short > 0 && short > max_short as f64 {
        let f = max_short as f64 / short;
        w *= f;
        h *= f;
    }
    let (max_w, max_h) = if w >= h {
        (MAX_LONG, MAX_SHORT)
    } else {
        (MAX_SHORT, MAX_LONG)
    };
    let f = (max_w as f64 / w).min(max_h as f64 / h).min(1.0);
    w *= f;
    h *= f;
    let even = |v: f64| ((v.round() as u32) & !1).max(MIN_SIDE);
    (even(w), even(h))
}

/// 部分 Windows 硬解码器播放高度不是 8 的倍数的 AV1 时，画面顶部会发绿（#114）。
/// 只在本来就要缩放时对齐，不为此缩放原图（包括仅裁掉奇数宽高的 1 像素）。
fn codec_size(codec: Codec, src: (u32, u32), max_short: u16) -> (u32, u32) {
    let (src_w, src_h) = src;
    let (w, h) = target_size(src_w, src_h, max_short);
    // RIV Core 的条带掩码最多支持 2304 行。长边竖着时仍按原图比例缩放。
    if codec == Codec::Riv && h > 2304 {
        return (((w * 2304 / h) & !1).max(MIN_SIDE), 2304);
    }
    let aligned_h = h / 8 * 8;
    if codec != Codec::AV1 || aligned_h == h || crop_only(src, (w, h)) {
        return (w, h);
    }
    // 竖屏也对齐高度而不是短边。按原图比例取最接近的偶数宽度，不超过原来的上限。
    let width = src_w as f64 * aligned_h as f64 / src_h as f64;
    let aligned_w = (width / 2.0).round() as u32 * 2;
    (aligned_w.clamp(MIN_SIDE, w), aligned_h)
}

/// 普通 AV1 只在有硬件编码器时提供。真彩和 RIV 需要 BGRA 采集，macOS 的 NV12 采集不提供。
pub fn available_codecs() -> Vec<Codec> {
    static CACHE: OnceLock<Vec<Codec>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            #[allow(unused_mut)]
            let mut list = vec![Codec::H264];
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            for c in [Codec::H265, Codec::AV1] {
                if has_hardware(c) {
                    list.push(c);
                }
            }
            #[cfg(any(windows, target_os = "linux"))]
            list.extend([Codec::AV1High, Codec::Riv]);
            info!(?list, "available codecs");
            list
        })
        .clone()
}

/// 会话开始时要告诉控制端的、和编码有关的情况：Windows 被标记成了 Windows To Go，因此一个硬件编码器也列不出来
/// （[`Notice::WindowsToGo`]，控制端提示怎么办）。和 [`available_codecs`] 一样只算一次：要重启才会变
pub fn environment_notice() -> Option<Notice> {
    #[cfg(windows)]
    {
        static HIDDEN: OnceLock<bool> = OnceLock::new();
        let hidden = *HIDDEN.get_or_init(|| {
            // 有硬件编码器的话就没受影响（哪天 Windows 不再这样了也不乱报）
            let hidden = mf::windows_to_go() && !mf::has_hardware(Codec::H264);
            if hidden {
                warn!(
                    "Windows is marked as Windows To Go (HKLM\\SYSTEM\\CurrentControlSet\\Control\\PortableOperatingSystem), \
                     so Media Foundation lists no hardware encoders: software encoding only"
                );
            }
            hidden
        });
        hidden.then_some(Notice::WindowsToGo)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Windows 被标记成了 Windows To Go，用不了硬件编码（见 `mf::windows_to_go`）。只读注册表，托盘建菜单时也能马上用
#[cfg(windows)]
pub fn windows_to_go() -> bool {
    mf::windows_to_go()
}

#[cfg(windows)]
fn has_hardware(codec: Codec) -> bool {
    mf::has_hardware(codec)
}

#[cfg(target_os = "macos")]
fn has_hardware(codec: Codec) -> bool {
    vt::has_hardware(codec)
}

#[cfg(target_os = "linux")]
fn has_hardware(codec: Codec) -> bool {
    linux::has_hardware(codec)
}

#[cfg(windows)]
fn hardware_encoder(
    codec: Codec,
    (w, h): (u32, u32),
    fps: u8,
    kbps: u32,
    gpu: Option<&GpuFrame>,
) -> Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(mf::MfEncoder::new(codec, w, h, fps, kbps, gpu)?))
}

#[cfg(target_os = "macos")]
fn hardware_encoder(
    codec: Codec,
    (w, h): (u32, u32),
    fps: u8,
    kbps: u32,
    gpu: Option<&GpuFrame>,
) -> Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(vt::VtEncoder::new(codec, w, h, fps, kbps, gpu)?))
}

#[cfg(target_os = "linux")]
fn hardware_encoder(
    codec: Codec,
    (w, h): (u32, u32),
    fps: u8,
    kbps: u32,
    _gpu: Option<&GpuFrame>,
) -> Result<Box<dyn VideoEncoder>> {
    Ok(Box::new(linux::LinuxHwEncoder::new(
        codec, w, h, fps, kbps,
    )?))
}

fn codec_name(c: Codec) -> &'static str {
    match c {
        Codec::H264 => "H.264",
        Codec::H265 => "H.265",
        Codec::AV1 => "AV1",
        Codec::AV1High => "AV1 4:4:4",
        Codec::Riv => "RIV",
        Codec::Unknown(_) => "未知",
    }
}

/// 缩放 + 编码。持有可复用的缩放缓冲区。
pub struct Encoder {
    inner: Box<dyn VideoEncoder>,
    /// 每条一个（见 [`resize_striped`]），缓冲区逐帧复用
    resizers: Vec<fir::Resizer>,
    scaled: Vec<u8>,
    src_w: u32,
    src_h: u32,
    fps: u8,
    max_short: u16,
    codec: Codec,
    riv_decoders: riv_hybrid::VideoSet,
    /// 创建时画面来自哪一路 GPU 采集（[`GpuFrame::source`]）。采集重新打开了就重建：
    /// GPU 零拷贝的编码器只能处理创建时那个设备上的画面，内存里的编码器也趁这个机会试试 GPU 零拷贝
    source: Option<u64>,
    /// 直接编码 GPU 上的画面（GPU 零拷贝）
    gpu: bool,
    /// 软件编码（OpenH264）的内部线程数：0 自动，1 单线程，>1 固定线程数。只对软件编码器有意义
    threads: u16,
}

impl Encoder {
    /// 为 `frame` 这样的画面创建编码器：按"请求的格式 → H.264 硬件 → OpenH264"顺序尝试。
    /// 画面在 GPU 上且 `allow_gpu` 时，硬件编码器先试 GPU 零拷贝（见模块说明）。
    ///
    /// 格式的优先级（AV1 > HEVC > H.264）由控制端按双方都支持的格式来选（见 [`available_codecs`]），
    /// RIV 单独协商视频层，没有共同格式时保留无损桌面，不退到普通 H.264。
    pub fn new(
        frame: &Frame,
        s: &QualitySettings,
        kbps: u32,
        allow_hw: bool,
        allow_gpu: bool,
        threads: u16,
    ) -> Result<Self> {
        let started = std::time::Instant::now();
        let (src_w, src_h) = (frame.width, frame.height);
        let size = |codec| codec_size(codec, (src_w, src_h), s.max_short);
        let gpu = frame.gpu.as_ref().filter(|_| allow_gpu);
        let riv_decoders = riv_hybrid::VideoSet::from_bits(s.riv_video_mask);
        #[allow(unused_mut)]
        let mut inner: Option<Box<dyn VideoEncoder>> = None;

        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        for codec in std::iter::once(s.codec)
            .chain((!matches!(s.codec, Codec::H264 | Codec::Riv)).then_some(Codec::H264))
        {
            if codec == Codec::Riv {
                #[cfg(any(windows, target_os = "linux"))]
                {
                    inner = Some(riv::open(
                        size(codec),
                        s.fps,
                        kbps,
                        gpu.filter(|_| allow_hw),
                        riv_decoders,
                    )?);
                }
                break;
            }
            // 现有硬件入口都只接收 4:2:0，不能用它们来满足真彩请求。
            if codec == Codec::AV1High {
                #[cfg(any(windows, target_os = "linux"))]
                match av1_high::Av1HighEncoder::new(size(codec), s.fps, kbps) {
                    Ok(e) => {
                        inner = Some(Box::new(e));
                        break;
                    }
                    Err(e) => warn!("AV1 4:4:4 encoder unavailable: {e:#}"),
                }
                continue;
            }
            if !allow_hw || (codec != Codec::H264 && !available_codecs().contains(&codec)) {
                continue;
            }
            match hardware_encoder(codec, size(codec), s.fps, kbps, gpu) {
                Ok(e) => {
                    // AMD 的 H.264 MFT（AMDh264Encoder）产出的码流在控制端无法正常解码：
                    // 即使 LTR 已关闭，P 帧仍会被丢弃/花屏（见 0.6.44 实测日志）。
                    // 跳过 AMD H.264 硬件，交给下方的 x264 多线程软件编码。
                    #[cfg(windows)]
                    if codec == Codec::H264 && mf::is_amd_vendor(&e.info().name) {
                        airhand_link::trace::line(
                            "enc",
                            format!(
                                "编码器 {}：AMD 的 H.264 硬件码流控制端无法正常解码，跳过，改用软件编码",
                                e.info().name
                            ),
                        );
                        continue;
                    }
                    inner = Some(e);
                    break;
                }
                Err(e) => {
                    warn!(?codec, "hardware encoder unavailable: {e:#}");
                    airhand_link::trace::line(
                        "enc",
                        format!(
                            "编码 {} 的硬件编码器不可用，尝试下一个：{e:#}",
                            codec_name(codec)
                        ),
                    );
                }
            }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = (allow_hw, gpu);

        let inner = match inner {
            Some(e) => e,
            None if s.codec == Codec::Riv => bail!("RIV requires a BGRA capture"),
            None => {
                let (w, h) = size(Codec::H264);
                match x264_worker::X264WorkerEncoder::new(w, h, s.fps, kbps, threads) {
                    Ok(e) => Box::new(e) as Box<dyn VideoEncoder>,
                    Err(e) => {
                        tracing::warn!("x264 worker unavailable, falling back to OpenH264: {e:#}");
                        airhand_link::trace::line(
                            "enc",
                            format!("x264 工作进程不可用，回退 OpenH264：{e:#}"),
                        );
                        Box::new(
                            software::OpenH264Encoder::new(w, h, s.fps, kbps, threads)
                                .context("OpenH264")?,
                        )
                    }
                }
            }
        };
        let gpu = gpu.is_some() && inner.takes_gpu();
        let i = inner.info();
        let took_ms = started.elapsed().as_millis() as u64;
        info!(encoder = %i.name, hw = i.hardware, gpu, codec = ?i.codec, src_w, src_h, w = i.width, h = i.height, kbps, threads, took_ms, "encoder created");
        airhand_link::trace::line(
            "enc",
            format!(
                "实际编码器：{}（{}） {}x{}@{}fps {} kbps，耗时 {} ms",
                i.name,
                if i.hardware { "硬件" } else { "软件" },
                i.width,
                i.height,
                s.fps,
                kbps,
                took_ms
            ),
        );
        Ok(Self {
            inner,
            resizers: (0..resize_threads()).map(|_| fir::Resizer::new()).collect(),
            scaled: Vec::new(),
            src_w,
            src_h,
            fps: s.fps,
            max_short: s.max_short,
            codec: s.codec,
            riv_decoders,
            source: frame.gpu.as_ref().map(GpuFrame::source),
            gpu,
            threads,
        })
    }

    /// 画面的尺寸、来源或需要重建编码器的参数发生变化时返回 false。
    /// `threads` 只对软件编码（OpenH264）有意义：硬件编码器不因它重建。
    pub fn compatible(&self, frame: &Frame, s: &QualitySettings, threads: u16) -> bool {
        self.src_w == frame.width
            && self.src_h == frame.height
            && self.source == frame.gpu.as_ref().map(GpuFrame::source)
            && self.fps == s.fps
            && self.max_short == s.max_short
            && self.codec == s.codec
            && (self.inner.info().hardware || self.threads == threads)
            && (s.codec != Codec::Riv
                || self.riv_decoders == riv_hybrid::VideoSet::from_bits(s.riv_video_mask))
    }

    pub fn info(&self) -> &EncoderInfo {
        self.inner.info()
    }

    /// 为什么需要重建（[`Self::compatible`] 为 false 的那些差别的说明），只用于日志
    pub fn rebuild_reason(&self, frame: &Frame, s: &QualitySettings, threads: u16) -> String {
        let (nw, nh) = target_size(frame.width, frame.height, s.max_short);
        let i = self.info();
        let mut parts = Vec::new();
        if (i.width, i.height) != (nw, nh) {
            parts.push(format!("尺寸 {}x{}→{nw}x{nh}", i.width, i.height));
        }
        if self.fps != s.fps {
            parts.push(format!("帧率 {}→{}", self.fps, s.fps));
        }
        if self.codec != s.codec {
            parts.push(format!("编码 {:?}→{:?}", self.codec, s.codec));
        }
        if self.source != frame.gpu.as_ref().map(GpuFrame::source) {
            parts.push("采集源换了（重新打开了采集）".to_string());
        }
        if !self.inner.info().hardware && self.threads != threads {
            parts.push(format!("软件编码线程 {}→{threads}", self.threads));
        }
        if parts.is_empty() {
            parts.push("未知".to_string());
        }
        parts.join(" ")
    }

    /// 直接接收采集纹理（GPU 零拷贝）。RIV 的无损路径仍会按需读回像素。
    pub fn uses_gpu(&self) -> bool {
        self.gpu
    }

    pub fn set_bitrate(&mut self, kbps: u32) {
        self.inner.set_bitrate(kbps);
    }

    pub fn request_refinement(&mut self) -> bool {
        self.inner.request_refinement()
    }

    /// 见 [`VideoEncoder::ltr_slots`]
    pub fn ltr_slots(&self) -> u8 {
        self.inner.ltr_slots()
    }

    /// 见 [`VideoEncoder::set_ltr`]
    pub fn set_ltr(&mut self, ctl: LtrControl) {
        self.inner.set_ltr(ctl);
    }

    pub fn encode(&mut self, frame: &Frame, force_key: bool) -> Result<Option<EncodedFrame>> {
        if self.gpu
            && let Some(g) = &frame.gpu
        {
            return self.inner.encode_gpu(g, force_key);
        }
        let (w, h) = (self.inner.info().width, self.inner.info().height);
        let data = frame.pixels()?;
        // 尺寸一致（或仅因奇数尺寸多出 1 像素）时直接使用原图，不缩放
        let crop_only = crop_only((frame.width, frame.height), (w, h));
        let bgra: &[u8] = if crop_only && frame.width == w {
            &data[..(w * h * 4) as usize]
        } else if crop_only {
            // 宽度为奇数：逐行裁掉最后一列
            self.scaled.resize((w * h * 4) as usize, 0);
            let (src_row, dst_row) = (frame.width as usize * 4, w as usize * 4);
            for y in 0..h as usize {
                self.scaled[y * dst_row..(y + 1) * dst_row]
                    .copy_from_slice(&data[y * src_row..y * src_row + dst_row]);
            }
            &self.scaled
        } else {
            let src =
                fir::images::ImageRef::new(frame.width, frame.height, data, fir::PixelType::U8x4)
                    .map_err(|e| anyhow!("invalid source image: {e}"))?;
            self.scaled.resize((w * h * 4) as usize, 0);
            resize_striped(
                &src,
                (frame.width, frame.height),
                &mut self.scaled,
                (w, h),
                &mut self.resizers,
            )?;
            &self.scaled
        };
        self.inner.encode(bgra, force_key)
    }
}

/// 在 Annex-B 码流中查找 NAL 类型（用于判断是否包含参数集 / 关键帧）。
#[cfg_attr(
    not(any(windows, target_os = "macos", target_os = "linux")),
    allow(dead_code)
)]
pub(crate) fn annexb_nal_types(data: &[u8], hevc: bool) -> impl Iterator<Item = u8> + '_ {
    let mut i = 0usize;
    std::iter::from_fn(move || {
        while i + 3 < data.len() {
            if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
                let b = data[i + 3];
                i += 3;
                return Some(if hevc { (b >> 1) & 0x3f } else { b & 0x1f });
            }
            i += 1;
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(target_size(1920, 1080, 0), (1920, 1080));
        assert_eq!(target_size(1921, 1081, 0), (1920, 1080));
        assert_eq!(target_size(5120, 2880, 0), (3840, 2160));
        assert_eq!(target_size(1440, 2560, 0), (1440, 2560));
        assert_eq!(target_size(3840, 2160, 1080), (1920, 1080));
        assert_eq!(target_size(2560, 1600, 1080), (1728, 1080));
        assert_eq!(target_size(1280, 720, 1080), (1280, 720));
        assert_eq!(target_size(1080, 1920, 720), (720, 1280));
    }

    #[test]
    fn only_downscaled_av1_aligns_height_to_eight() {
        let av1 = |w, h, limit| codec_size(Codec::AV1, (w, h), limit);
        assert_eq!(av1(3840, 2160, 1530), (2716, 1528)); // #114
        assert_eq!(av1(3840, 2160, 1531), (2716, 1528));
        assert_eq!(av1(2160, 3840, 1084), (1080, 1920));
        assert_eq!(av1(3440, 1440, 1080), (2580, 1080));
        assert_eq!(av1(1600, 900, 0), (1600, 900));
        assert_eq!(av1(1601, 901, 1080), (1600, 900));
        assert_eq!(av1(100, 108, 64), (64, 64));
        for codec in [Codec::H264, Codec::H265] {
            assert_eq!(codec_size(codec, (3840, 2160), 1530), (2720, 1530));
        }
    }

    #[test]
    fn nal_scan() {
        let d = [0, 0, 0, 1, 0x67, 9, 0, 0, 1, 0x68, 0, 0, 0, 1, 0x65, 1];
        assert_eq!(
            annexb_nal_types(&d, false).collect::<Vec<_>>(),
            vec![7, 8, 5]
        );
    }

    fn synthetic(w: u32, h: u32) -> Frame {
        let mut data = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                data[i] = (x % 256) as u8;
                data[i + 1] = (y % 256) as u8;
                data[i + 2] = ((x / 8 + y / 8) % 2 * 255) as u8;
                data[i + 3] = 255;
            }
        }
        Frame::from_pixels(w, h, data, std::time::Instant::now())
    }

    fn check(codec: Codec, allow_hw: bool) -> Option<String> {
        let frame = synthetic(1281, 721);
        let s = QualitySettings {
            codec,
            max_short: 0,
            ..Default::default()
        };
        let mut enc = Encoder::new(&frame, &s, 3000, allow_hw, true, 0).unwrap();
        assert!(!enc.uses_gpu());
        if enc.info().codec != codec {
            return None;
        }
        assert_eq!((enc.info().width, enc.info().height), (1280, 720));
        let mut got_key = false;
        for i in 0..10 {
            if let Some(f) = enc.encode(&frame, i == 0).unwrap() {
                got_key |= f.key;
                assert!(!f.data.is_empty());
            }
        }
        enc.set_bitrate(1000);
        let _ = enc.encode(&frame, true).unwrap();
        assert!(got_key, "{codec:?} 没有产生关键帧");
        Some(enc.info().name.clone())
    }

    /// 分条缩放与整幅缩放逐像素相同（条与条之间没有接缝）
    #[test]
    fn striped_resize_matches_whole() {
        let src = synthetic(2880, 1800);
        let img =
            fir::images::ImageRef::new(2880, 1800, src.pixels().unwrap(), fir::PixelType::U8x4)
                .unwrap();
        for (w, h) in [
            (1728u32, 1080u32),
            (1590, 994),
            (1554, 972),
            (576, 360),
            (320, 200),
        ] {
            let mut whole = vec![0u8; (w * h * 4) as usize];
            let mut one = [fir::Resizer::new()];
            resize_striped(&img, (2880, 1800), &mut whole, (w, h), &mut one).unwrap();
            for n in [2, 3, 4] {
                let mut striped = vec![1u8; whole.len()];
                let mut rs: Vec<_> = (0..n).map(|_| fir::Resizer::new()).collect();
                resize_striped(&img, (2880, 1800), &mut striped, (w, h), &mut rs).unwrap();
                assert!(striped == whole, "{w}x{h} 分 {n} 条与整幅缩放不同");
            }
        }
    }

    #[test]
    fn software_h264() {
        assert_eq!(check(Codec::H264, false).as_deref(), Some("OpenH264"));
    }

    #[test]
    fn riv_works_on_bgra_hosts_without_hardware_and_bounds_portrait_height() {
        assert_eq!(codec_size(Codec::Riv, (2160, 3840), 0), (1296, 2304));
        let frame = synthetic(640, 360);
        let settings = QualitySettings {
            codec: Codec::Riv,
            riv_video_mask: riv_hybrid::VideoSet::ALL.bits(),
            ..Default::default()
        };
        let supported = cfg!(any(windows, target_os = "linux"));
        assert_eq!(available_codecs().contains(&Codec::Riv), supported);
        let opened = Encoder::new(&frame, &settings, 4000, false, false);
        if !supported {
            assert!(opened.is_err());
            return;
        }
        let mut encoder = opened.unwrap();
        assert_eq!(encoder.info().codec, Codec::Riv);
        let first = encoder.encode(&frame, true).unwrap().unwrap();
        assert!(first.key);
        let session = riv_hybrid::Session::parse(&first.data[..riv_hybrid::HEADER]).unwrap();
        assert_eq!(session.video(), Some(riv_hybrid::Video::H264));
        assert!(encoder.compatible(&frame, &settings));
        let lossless = QualitySettings {
            riv_video_mask: 0,
            ..settings
        };
        assert!(!encoder.compatible(&frame, &lossless));
        let mut encoder = Encoder::new(&frame, &lossless, 4000, false, false).unwrap();
        let key = encoder.encode(&frame, true).unwrap().unwrap();
        let header = airhand_proto::media::VideoHeader {
            codec: Codec::Riv,
            width: 640,
            height: 360,
            key: true,
            ..Default::default()
        };
        let decode = crate::console::riv_decoder();
        let mut out = Vec::new();
        decode(&header, &first.data, &mut out);
        assert!(out.starts_with(&session.header()));
        out.clear();
        decode(&header, &key.data, &mut out);
        assert_eq!(
            out.len(),
            riv_hybrid::HEADER + riv_hybrid::CANVAS_HEADER + 640 * 360 * 4
        );
        let next = riv_hybrid::Session::parse(&out[..riv_hybrid::HEADER]).unwrap();
        assert_eq!(next.video(), None);
        assert_ne!(next.id(), session.id());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn true_color_does_not_require_hardware_or_reuse_a_420_encoder() {
        let frame = synthetic(640, 360);
        let mut s = QualitySettings {
            codec: Codec::AV1High,
            max_short: 270,
            ..Default::default()
        };
        for allow_hw in [false, true] {
            let mut enc = Encoder::new(&frame, &s, 4000, allow_hw, true, 0).unwrap();
            let info = enc.info();
            assert_eq!(info.codec, Codec::AV1High);
            assert!(!info.hardware && !enc.uses_gpu());
            assert_eq!((info.width, info.height), (480, 270));
            assert!(enc.encode(&frame, true).unwrap().unwrap().key);
            assert!(enc.compatible(&frame, &s, 0));
            for codec in [Codec::H264, Codec::AV1] {
                assert!(!enc.compatible(&frame, &QualitySettings { codec, ..s }, 0));
            }
        }
        s.codec = Codec::AV1;
        let main = Encoder::new(&frame, &s, 4000, false, false, 0).unwrap();
        assert_eq!(main.info().codec, Codec::H264, "never auto-select 4:4:4");
    }

    #[test]
    fn scaled_av1_uses_the_size_of_the_selected_encoder() {
        let frame = synthetic(1280, 720);
        let s = QualitySettings {
            codec: Codec::AV1,
            max_short: 450,
            ..Default::default()
        };
        for allow_hw in [false, true] {
            let mut enc = Encoder::new(&frame, &s, 3000, allow_hw, false, 0).unwrap();
            let info = enc.info();
            let size = match info.codec {
                Codec::AV1 => (796, 448),
                Codec::H264 => (800, 450),
                other => panic!("unexpected codec: {other:?}"),
            };
            assert_eq!((info.width, info.height), size, "{}", info.name);
            assert!(enc.encode(&frame, true).unwrap().unwrap().key);
        }
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    fn hardware_all() {
        for c in available_codecs()
            .into_iter()
            .filter(|&c| !matches!(c, Codec::AV1High | Codec::Riv))
        {
            match check(c, true) {
                Some(name) => println!("{c:?}: {name}"),
                None => println!("{c:?}: 回退到其他编码器"),
            }
        }
    }
}
