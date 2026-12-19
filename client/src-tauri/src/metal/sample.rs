//! 把 Airhand 的一帧改成 CoreMedia 的样本。只处理压缩数据，不接触解码后的像素。
//! 与 ios/Airhand/Controller/VideoDecoder.swift 使用同一套格式。
use airhand_proto::session::Codec;

/// H.264: SPS/PPS；HEVC: VPS/SPS/PPS；AV1: av1C。后续关键帧参数没变时复用解码器。
pub type Parameters = [Vec<u8>; 3];

pub struct Sample {
    pub parameters: Parameters,
    pub bytes: Vec<u8>,
}

pub fn parse(codec: Codec, data: &[u8]) -> Option<Sample> {
    let mut sample = Sample {
        parameters: Default::default(),
        bytes: Vec::with_capacity(data.len()),
    };
    match codec {
        Codec::H264 | Codec::H265 => annex_b(&mut sample, data, codec == Codec::H265)?,
        Codec::AV1 => av1(&mut sample, data)?,
        _ => return None,
    }
    (!sample.bytes.is_empty()).then_some(sample)
}

fn annex_b(sample: &mut Sample, data: &[u8], hevc: bool) -> Option<()> {
    // 同时接受 3、4 字节的起始码；下一个起始码前多余的 0 不属于前一个 NAL。
    let mut start = None;
    let mut i = 0;
    while i < data.len() {
        if data[i] != 1 || i < 2 || data[i - 2..i] != [0, 0] {
            i += 1;
            continue;
        }
        if let Some(s) = start {
            let mut end = i - 2;
            while end > s && data[end - 1] == 0 {
                end -= 1;
            }
            nal(sample, &data[s..end], hevc)?;
        }
        i += 1;
        start = Some(i);
    }
    nal(sample, &data[start?..], hevc)
}

fn nal(sample: &mut Sample, data: &[u8], hevc: bool) -> Option<()> {
    let header = *data.first()?;
    if header & 0x80 != 0 || (hevc && data.len() < 2) {
        return None;
    }
    let t = if hevc {
        (header >> 1) & 63
    } else {
        header & 31
    };
    let first = if hevc { 32 } else { 7 };
    let delimiter = if hevc { 35 } else { 9 };
    if (first..delimiter).contains(&t) {
        if data.len() > u16::MAX as usize {
            return None;
        }
        let set = &mut sample.parameters[(t - first) as usize];
        if set.is_empty() {
            set.extend_from_slice(data);
        }
    } else if t != delimiter {
        sample
            .bytes
            .extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
        sample.bytes.extend_from_slice(data);
    }
    Some(())
}

fn av1(sample: &mut Sample, mut data: &[u8]) -> Option<()> {
    while !data.is_empty() {
        let header = data[0];
        if header & 0x81 != 0 {
            return None;
        }
        let mut pos = 1 + usize::from(header & 4 != 0);
        let end = if header & 2 != 0 {
            let mut size = 0u64;
            for shift in (0..56).step_by(7) {
                let b = *data.get(pos)?;
                pos += 1;
                size |= u64::from(b & 127) << shift;
                if b & 128 == 0 {
                    break;
                }
                if shift == 49 {
                    return None;
                }
            }
            pos.checked_add(usize::try_from(size).ok()?)?
        } else {
            data.len()
        };
        let obu = data.get(..end)?;
        let payload = obu.get(pos..)?;
        let kind = (header >> 3) & 15;
        if kind == 1 && sample.parameters[0].is_empty() {
            if obu.len() > u16::MAX as usize {
                return None;
            }
            let mut record = av1_config(payload)?.to_vec();
            record.extend_from_slice(obu);
            sample.parameters[0] = record;
        }
        if kind != 2 {
            sample.bytes.extend_from_slice(obu); // 不带 temporal delimiter
        }
        data = &data[end..];
    }
    Some(())
}

/// Airhand 的 AV1 编码器输出 Main、8 bit、4:2:0。取第一个 operating point 的级别和 tier。
fn av1_config(data: &[u8]) -> Option<[u8; 4]> {
    let mut pos = 0;
    let mut bits = |n: usize| -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            let b = *data.get(pos / 8)?;
            value = (value << 1) | u32::from((b >> (7 - pos % 8)) & 1);
            pos += 1;
        }
        Some(value)
    };
    if bits(3)? != 0 {
        return None;
    }
    bits(1)?; // still_picture
    let reduced = bits(1)? != 0;
    if !reduced {
        if bits(1)? != 0 {
            bits(32)?;
            bits(32)?;
            if bits(1)? != 0 {
                let mut zeros = 0;
                while zeros < 32 && bits(1)? == 0 {
                    zeros += 1;
                }
                if zeros < 32 {
                    bits(zeros)?;
                }
            }
            if bits(1)? != 0 {
                bits(5)?;
                bits(32)?;
                bits(10)?;
            }
        }
        bits(1)?; // initial_display_delay_present_flag
        bits(5)?; // operating_points_cnt_minus_1
        bits(12)?;
    }
    let level = bits(5)? as u8;
    let tier = if !reduced && level > 7 {
        bits(1)? as u8
    } else {
        0
    };
    Some([0x81, level, (tier << 7) | 0x0c, 0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_sets_are_ordered_and_not_in_the_sample() {
        let h264 = [
            0, 0, 0, 1, 9, 1, 0, 0, 1, 0x68, 2, 0, 0, 0, 1, 0x67, 3, 0, 0, 1, 0x65, 4,
        ];
        let s = parse(Codec::H264, &h264).unwrap();
        assert_eq!(s.parameters, [vec![0x67, 3], vec![0x68, 2], vec![]]);
        assert_eq!(s.bytes, [0, 0, 0, 2, 0x65, 4]);
        let hevc = [
            0, 0, 1, 64, 1, 0, 0, 1, 66, 1, 0, 0, 1, 68, 1, 0, 0, 1, 70, 1, 0, 0, 1, 38, 1, 0, 0,
            3, 1,
        ];
        let s = parse(Codec::H265, &hevc).unwrap();
        assert_eq!(s.parameters, [vec![64, 1], vec![66, 1], vec![68, 1]]);
        assert_eq!(s.bytes, [0, 0, 0, 6, 38, 1, 0, 0, 3, 1]);
    }

    #[test]
    fn av1_sequence_header_and_temporal_delimiter() {
        let data = [0x12, 0, 0x0a, 4, 0, 0, 0, 0x40, 0x32, 2, 7, 7];
        let s = parse(Codec::AV1, &data).unwrap();
        assert_eq!(s.parameters[0], [0x81, 8, 12, 0, 0x0a, 4, 0, 0, 0, 0x40]);
        assert_eq!(s.bytes, data[2..]);
    }

    #[test]
    fn malformed_samples_fail_closed() {
        for bytes in [&[0, 0, 1][..], &[0, 0, 1, 7], &[0, 0, 1, 0, 0, 1], &[1, 2]] {
            assert!(parse(Codec::H264, bytes).is_none());
        }
        for bytes in [
            &[0x0a, 8, 1][..],
            &[0x0a, 1, 0],
            &[0x0a, 0x80],
            &[0x32, 0xff, 0xff, 0xff, 0x7f],
        ] {
            assert!(parse(Codec::AV1, bytes).is_none());
        }
    }
}
