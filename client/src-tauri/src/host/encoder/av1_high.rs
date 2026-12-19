//! 真彩模式：桌面的 BGRA 直接转成 I444，交给 libaom 的 AV1 High 实时编码器。
//! 三个平面都是原尺寸，白底上一个像素宽的彩色笔画也不需要和背景共用色度（#133）。

use airhand_proto::session::{Codec, EncoderInfo};
use anyhow::{Context, Result, ensure};
use libaom_sys as aom;
use yuvutils_rs::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix,
};

use super::{EncodedFrame, VideoEncoder, av1};

pub(super) struct Av1HighEncoder {
    ctx: aom::aom_codec_ctx_t,
    cfg: aom::aom_codec_enc_cfg_t,
    info: EncoderInfo,
    pixels: Vec<u8>,
    pts: i64,
}

fn check(status: aom::aom_codec_err_t) -> Result<()> {
    ensure!(status == aom::AOM_CODEC_OK, "libaom error {status}");
    Ok(())
}

impl Av1HighEncoder {
    pub(super) fn new((w, h): (u32, u32), fps: u8, kbps: u32) -> Result<Self> {
        // libaom 复制配置，初始化成功后由 Drop 释放上下文（包括下面设置选项失败的情况）。
        let (ctx, cfg) = unsafe {
            let iface = aom::aom_codec_av1_cx();
            let mut cfg = std::mem::zeroed();
            check(aom::aom_codec_enc_config_default(
                iface,
                &mut cfg,
                aom::AOM_USAGE_REALTIME,
            ))?;
            cfg.g_profile = 1; // High: 4:4:4
            cfg.g_w = w;
            cfg.g_h = h;
            cfg.g_threads =
                std::thread::available_parallelism().map_or(1, |n| n.get().min(8) as u32);
            cfg.g_timebase = aom::aom_rational {
                num: 1,
                den: fps.into(),
            };
            // 不前瞻、不丢帧，静止前的最后一次变化也必须立即出帧。
            cfg.g_lag_in_frames = 0;
            cfg.rc_dropframe_thresh = 0;
            cfg.rc_end_usage = aom::AOM_CBR;
            cfg.rc_target_bitrate = kbps;
            cfg.kf_mode = aom::AOM_KF_DISABLED;
            let mut ctx = std::mem::zeroed();
            check(aom::aom_codec_enc_init_ver(
                &mut ctx,
                iface,
                &cfg,
                0,
                aom::AOM_ENCODER_ABI_VERSION as i32,
            ))
            .context("initializing AV1 High")?;
            (ctx, cfg)
        };
        let mut encoder = Self {
            ctx,
            cfg,
            info: EncoderInfo {
                codec: Codec::AV1High,
                name: "libaom AV1 4:4:4".into(),
                hardware: false,
                width: w,
                height: h,
                stream: 0,
            },
            pixels: vec![0; w as usize * h as usize * 3],
            pts: 0,
        };
        // 这些控制项的可变参数在 aomcx.h 里都是 int。码流的颜色标记和下面的转换一致。
        for (id, value) in [
            (aom::AOME_SET_CPUUSED, 10),
            (aom::AV1E_SET_TUNE_CONTENT, aom::AOM_CONTENT_SCREEN),
            (aom::AV1E_SET_COLOR_PRIMARIES, aom::AOM_CICP_CP_BT_709),
            (
                aom::AV1E_SET_TRANSFER_CHARACTERISTICS,
                aom::AOM_CICP_TC_BT_709,
            ),
            (aom::AV1E_SET_MATRIX_COEFFICIENTS, aom::AOM_CICP_MC_BT_709),
            (aom::AV1E_SET_COLOR_RANGE, aom::AOM_CR_STUDIO_RANGE),
        ] {
            check(unsafe { aom::aom_codec_control(&mut encoder.ctx, id as i32, value as i32) })
                .with_context(|| format!("setting libaom option {id}"))?;
        }
        Ok(encoder)
    }

    fn convert(&mut self, bgra: &[u8]) -> Result<()> {
        let (w, h) = (self.info.width, self.info.height);
        let len = w as usize * h as usize;
        let (y, uv) = self.pixels.split_at_mut(len);
        let (u, v) = uv.split_at_mut(len);
        let mut image = YuvPlanarImageMut {
            y_plane: BufferStoreMut::Borrowed(y),
            u_plane: BufferStoreMut::Borrowed(u),
            v_plane: BufferStoreMut::Borrowed(v),
            y_stride: w,
            u_stride: w,
            v_stride: w,
            width: w,
            height: h,
        };
        yuvutils_rs::bgra_to_yuv444(
            &mut image,
            bgra,
            w * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .context("converting BGRA to I444")
    }
}

impl Drop for Av1HighEncoder {
    fn drop(&mut self) {
        unsafe { aom::aom_codec_destroy(&mut self.ctx) };
    }
}

impl VideoEncoder for Av1HighEncoder {
    fn info(&self) -> &EncoderInfo {
        &self.info
    }

    fn set_bitrate(&mut self, kbps: u32) {
        if self.cfg.rc_target_bitrate != kbps {
            let mut cfg = self.cfg;
            cfg.rc_target_bitrate = kbps;
            if unsafe { aom::aom_codec_enc_config_set(&mut self.ctx, &cfg) } == aom::AOM_CODEC_OK {
                self.cfg = cfg;
            } else {
                tracing::warn!(kbps, "libaom rejected the new bitrate");
            }
        }
    }

    fn encode(&mut self, bgra: &[u8], force_key: bool) -> Result<Option<EncodedFrame>> {
        self.convert(bgra)?;
        let flags = if force_key {
            aom::AOM_EFLAG_FORCE_KF
        } else {
            0
        };
        // I444，行对齐为 1：wrap 借用 pixels 中连续的三个 w×h 平面，只到这次同步编码结束。
        unsafe {
            let mut img = std::mem::zeroed();
            let wrapped = aom::aom_img_wrap(
                &mut img,
                aom::AOM_IMG_FMT_I444,
                self.info.width,
                self.info.height,
                1,
                self.pixels.as_mut_ptr(),
            );
            ensure!(!wrapped.is_null(), "can't wrap I444 image");
            let status = aom::aom_codec_encode(&mut self.ctx, &img, self.pts, 1, flags as _);
            aom::aom_img_free(&mut img);
            check(status).context("encoding AV1 High")?;
        }
        self.pts += 1;

        // 单层、零前瞻：每次恰好一个画面包。其他统计包忽略，在下次调用 libaom 前复制码流。
        let mut iter = std::ptr::null();
        loop {
            let pkt = unsafe { aom::aom_codec_get_cx_data(&mut self.ctx, &mut iter).as_ref() }
                .context("libaom returned no frame")?;
            if pkt.kind != aom::AOM_CODEC_CX_FRAME_PKT {
                continue;
            }
            let frame = unsafe { pkt.data.frame };
            ensure!(!frame.buf.is_null() && frame.sz > 0, "empty AV1 frame");
            let data = unsafe { std::slice::from_raw_parts(frame.buf.cast::<u8>(), frame.sz) };
            let key = frame.flags & aom::AOM_FRAME_IS_KEY != 0;
            ensure!(!force_key || key, "libaom ignored a keyframe request");
            ensure!(
                !key || av1::is_keyframe(data),
                "AV1 keyframe missing sequence header"
            );
            return Ok(Some(EncodedFrame {
                data: data.to_vec(),
                key,
                ltr: None,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_stroke_keeps_its_own_chroma_and_stream_is_high_profile() {
        // 非 16 的倍数，顺带检查三个平面的步长。
        let (w, h) = (254, 130);
        let mut encoder = Av1HighEncoder::new((w, h), 30, 4000).unwrap();
        let len = (w * h) as usize;
        let mut bgra = vec![255; len * 4];
        for row in bgra.chunks_exact_mut(w as usize * 4) {
            row[65 * 4..66 * 4].copy_from_slice(&[0, 0, 255, 255]);
        }
        let frame = encoder.encode(&bgra, true).unwrap().unwrap();
        let i = w as usize * 63 + 65;
        for (offset, expected) in [(0, 63), (len, 102), (2 * len, 240)] {
            assert!(encoder.pixels[i + offset].abs_diff(expected) <= 1);
        }
        assert_eq!(encoder.pixels[i - 1 + 2 * len], 128); // 左边是白底，不染红
        assert!(frame.key && av1::is_keyframe(&frame.data));
        let mut i = 0;
        loop {
            let (kind, size, next) = av1::parse_obu(&frame.data, i).unwrap();
            if kind == 1 {
                assert_eq!(frame.data[next - size] >> 5, 1, "seq_profile must be High");
                break;
            }
            i = next;
        }

        encoder.set_bitrate(2000);
        assert_eq!(encoder.cfg.rc_target_bitrate, 2000);
        assert!(!encoder.encode(&bgra, false).unwrap().unwrap().key);
        assert!(encoder.encode(&bgra, true).unwrap().unwrap().key);
    }
}
