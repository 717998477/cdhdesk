/* x264 编码工作进程：stdin/stdout 二进制协议，供 Airhand 软件编码调用。
 * 请求：[u32 type][u32 value][u32 len] (+ len 字节)
 *   type 0 编码：value bit0=强制关键帧，len=YUV420 帧字节数
 *   type 1 改码率：value=目标码率(bps)
 *   type 2 退出
 * 响应：[u32 len][u32 key] (+ len 字节 Annex B 码流)
 */
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include "x264.h"

#ifdef _WIN32
#include <io.h>
#include <fcntl.h>
#endif

static int read_full(void *p, size_t n) {
    uint8_t *b = (uint8_t *)p;
    while (n > 0) {
        size_t r = fread(b, 1, n, stdin);
        if (r == 0) return 0;
        b += r; n -= r;
    }
    return 1;
}
static int write_full(const void *p, size_t n) {
    const uint8_t *b = (const uint8_t *)p;
    while (n > 0) {
        size_t w = fwrite(b, 1, n, stdout);
        if (w == 0) return 0;
        b += w; n -= w;
    }
    return fflush(stdout) == 0;
}
static int read_u32(uint32_t *v) {
    uint8_t b[4];
    if (!read_full(b, 4)) return 0;
    *v = (uint32_t)b[0] | ((uint32_t)b[1] << 8) | ((uint32_t)b[2] << 16) | ((uint32_t)b[3] << 24);
    return 1;
}
static int write_u32(uint32_t v) {
    uint8_t b[4] = { (uint8_t)v, (uint8_t)(v >> 8), (uint8_t)(v >> 16), (uint8_t)(v >> 24) };
    return write_full(b, 4);
}

int main(int argc, char **argv) {
    if (argc < 6) {
        fprintf(stderr, "usage: x264-worker width height fps kbps threads\n");
        return 2;
    }
    int width = atoi(argv[1]), height = atoi(argv[2]), fps = atoi(argv[3]);
    int kbps = atoi(argv[4]), threads = atoi(argv[5]);
    if (width <= 0 || height <= 0 || fps <= 0 || kbps <= 0) return 2;
    if (width & 1) width++;
    if (height & 1) height++;

#ifdef _WIN32
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    /* 帧直接从管道读进调用方的缓冲，不再经过 stdio 的 4KB 中间缓冲。 */
    setvbuf(stdin, NULL, _IONBF, 0);

    x264_param_t param;
    if (x264_param_default_preset(&param, "ultrafast", "zerolatency") < 0) return 3;
    param.i_width = width;
    param.i_height = height;
    param.i_csp = X264_CSP_I420;
    param.i_fps_num = fps;
    param.i_fps_den = 1;
    param.i_threads = threads > 0 ? threads : 0;
    param.b_sliced_threads = (threads == 1) ? 0 : 1;
    param.b_vfr_input = 0;
    param.i_keyint_max = fps * 300;
    param.i_keyint_min = fps;
    param.b_open_gop = 0;
    param.b_intra_refresh = 0;
    param.rc.i_rc_method = X264_RC_ABR;
    param.rc.i_bitrate = kbps;
    param.rc.i_vbv_max_bitrate = kbps;
    param.rc.i_vbv_buffer_size = kbps >= 2000 ? kbps / 4 : 500;
    param.rc.f_vbv_buffer_init = 1.0f;
    param.rc.b_filler = 0;
    param.rc.i_lookahead = 0;
    param.i_sync_lookahead = 0;
    param.i_scenecut_threshold = 0;
    param.b_repeat_headers = 1;
    param.b_annexb = 1;
    param.b_aud = 0;
    param.i_log_level = X264_LOG_NONE;

    x264_t *enc = x264_encoder_open(&param);
    if (!enc) {
        fprintf(stderr, "x264_encoder_open failed\n");
        return 4;
    }
    if (!write_u32(0x48414e44u)) return 4; /* "HAND"：告诉调用方编码器就绪 */

    size_t cw = (size_t)(width / 2), ch = (size_t)(height / 2);
    size_t ysz = (size_t)width * (size_t)height;
    size_t csz = cw * ch;
    uint8_t *buf = (uint8_t *)malloc(ysz + 2 * csz);
    uint8_t *out = NULL;
    size_t out_cap = 0;
    if (!buf) return 5;

    x264_picture_t pic, outpic;
    x264_picture_init(&pic);
    x264_picture_init(&outpic);
    pic.img.i_csp = X264_CSP_I420;
    pic.img.i_plane = 3;
    pic.img.i_stride[0] = width;
    pic.img.i_stride[1] = (int)cw;
    pic.img.i_stride[2] = (int)cw;
    pic.img.plane[0] = buf;
    pic.img.plane[1] = buf + ysz;
    pic.img.plane[2] = buf + ysz + csz;

    int64_t pts = 0;
    uint32_t type, value, len;
    while (read_u32(&type) && read_u32(&value) && read_u32(&len)) {
        if (type == 2) break;
        if (type == 1) {
            int kbps2 = (int)(value / 1000);
            if (kbps2 < 100) kbps2 = 100;
            x264_param_t cur;
            x264_encoder_parameters(enc, &cur);
            cur.rc.i_rc_method = X264_RC_ABR;
            cur.rc.i_bitrate = kbps2;
            cur.rc.i_vbv_max_bitrate = kbps2;
            cur.rc.i_vbv_buffer_size = kbps2 >= 2000 ? kbps2 / 4 : 500;
            x264_encoder_reconfig(enc, &cur);
            write_u32(0); write_u32(0);
            continue;
        }
        if (type != 0 || len != (uint32_t)(ysz + 2 * csz) || !read_full(buf, len)) break;
        pic.i_type = (value & 1) ? X264_TYPE_IDR : X264_TYPE_AUTO;
        pic.i_pts = pts++;
        x264_picture_t *o = &outpic;
        x264_nal_t *nals = NULL;
        int nal_count = 0;
        int frame_size = x264_encoder_encode(enc, &nals, &nal_count, &pic, o);
        if (frame_size < 0) {
            write_u32(0); write_u32(0);
            break;
        }
        if (frame_size > 0) {
            if ((size_t)frame_size > out_cap) {
                out_cap = (size_t)frame_size + 65536;
                out = (uint8_t *)realloc(out, out_cap);
                if (!out) break;
            }
            int off = 0;
            for (int i = 0; i < nal_count; i++) {
                memcpy(out + off, nals[i].p_payload, (size_t)nals[i].i_payload);
                off += nals[i].i_payload;
            }
            uint32_t key = (o->b_keyframe || o->i_type == X264_TYPE_IDR) ? 1 : 0;
            if (!write_u32((uint32_t)off) || !write_u32(key) || (off > 0 && !write_full(out, (size_t)off))) break;
        } else {
            if (!write_u32(0) || !write_u32(0)) break;
        }
    }
    x264_encoder_close(enc);
    free(buf);
    free(out);
    return 0;
}
