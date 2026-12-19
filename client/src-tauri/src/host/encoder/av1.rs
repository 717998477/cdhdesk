#![forbid(unsafe_code)]
//! Media Foundation、GStreamer 和 libaom 输出的 AV1 OBU 码流。

/// 读取单个 AV1 OBU 头与长度，返回 `(obu_type, payload_len, next_offset)`。
pub(super) fn parse_obu(data: &[u8], offset: usize) -> Option<(u8, usize, usize)> {
    let mut i = offset;
    let hdr = *data.get(i)?;
    i += 1;
    // AV1 spec §5.3.2: obu_forbidden_bit (MSB) 必须为 0
    if hdr & 0x80 != 0 {
        return None;
    }
    let obu_type = (hdr >> 3) & 0x0f;
    let has_ext = (hdr >> 2) & 1 != 0;
    let has_size = (hdr >> 1) & 1 != 0;
    if has_ext {
        if i >= data.len() {
            return None;
        }
        i += 1;
    }
    if !has_size {
        return Some((obu_type, data.len() - i, data.len()));
    }
    // AV1 spec §4.10.5: leb128() 最多 8 字节，使用 u64 累加并限制在 u32::MAX 内
    let mut size = 0u64;
    let mut shift = 0u32;
    let mut done = false;
    while i < data.len() && shift < 56 {
        let b = data[i];
        i += 1;
        size |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            done = true;
            break;
        }
        shift += 7;
    }
    if !done || size > u64::from(u32::MAX) {
        return None;
    }
    let size = usize::try_from(size).ok()?;
    if size > data.len().saturating_sub(i) {
        return None;
    }
    Some((obu_type, size, i + size))
}

/// AV1 访问单元是否是带序列头的关键帧：先有非空 Sequence Header OBU（`obu_type == 1`），
/// 之后第一个帧 / 帧头 OBU（`obu_type == 6 | 3`）是 `KEY_FRAME`（不是 `show_existing_frame`）。
/// 只看有没有序列头和帧不够：编码器可以在每一帧前都重复序列头，帧本身却是帧间帧。
pub(super) fn is_keyframe(data: &[u8]) -> bool {
    let mut i = 0usize;
    // Sequence Header 的 `reduced_still_picture_header`：为 1 时帧头里没有 frame_type，所有帧都是关键帧
    let mut reduced_still = None;
    while i < data.len() {
        let Some((obu_type, size, next)) = parse_obu(data, i) else {
            return false;
        };
        let payload = &data[next - size..next];
        match obu_type {
            // seq_profile f(3)、still_picture f(1)、reduced_still_picture_header f(1)
            1 if size > 0 => reduced_still = Some(payload[0] & 0x08 != 0),
            3 | 6 if size > 0 => {
                // 帧在序列头之前：这个访问单元解码不了
                let Some(reduced) = reduced_still else {
                    return false;
                };
                // uncompressed_header()：show_existing_frame f(1)、frame_type f(2)（KEY_FRAME = 0）
                return reduced || (payload[0] & 0x80 == 0 && (payload[0] >> 5) & 0x03 == 0);
            }
            _ => {}
        }
        i = next;
    }
    false
}
