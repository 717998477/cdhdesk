// 桌面端的原生 Rust 和浏览器的 riv-web 都使用 RIV CanvasDecoder 的同一份显示更新。
import { imageSize, type VideoImage } from "./fit.ts";
import type { Codec } from "./api";
import type { RivBackend } from "./riv-module";

interface Decoder {
  memory: WebAssembly.Memory;
  open_stream(codec: number): boolean;
  reserve(length: number): number;
  decode(key: boolean, width: number, height: number): number;
  output_len(): number;
}

let backend: RivBackend | undefined;
export function installRiv(value: RivBackend) { backend = value; }

const SESSION_HEADER = 19;
type VideoCodec = "av1" | "h265" | "h264";
const VIDEO_IDS = new Map<number, VideoCodec>([[2, "av1"], [3, "h265"], [4, "h264"]]);

/** riv_hybrid::VideoSet：能力位直接对应 RIV 会话头里的视频编号，不指定优先级。 */
export function rivVideoMask(decoders: readonly Codec[]): number {
  let mask = 0;
  for (const [id, codec] of VIDEO_IDS) {
    if (decoders.includes(codec)) mask |= 1 << id;
  }
  return mask;
}

export class RivDecoder {
  private wasm?: Decoder;
  private codec?: VideoCodec | null; // 未收到会话头 / 纯无损 / 视频格式
  private patch?: { x: number; y: number; w: number; h: number; pixels: Uint8ClampedArray<ArrayBuffer> };
  private video = { x: 0, y: 0, w: 0, h: 0 };
  private width = 0;
  private height = 0;
  private ctx: OffscreenCanvasRenderingContext2D | null = null;
  private overlay: VideoImage | null = null;

  constructor() {
    if (!backend) throw new Error("RIV decoder unavailable");
    if (backend !== "native") {
      this.wasm = new WebAssembly.Instance(backend).exports as unknown as Decoder;
    }
  }

  /** 先验证整条记录，返回需要 WebCodecs 解码的部分。present 之前不能提交下一条记录。 */
  apply(key: boolean, width: number, height: number, data: Uint8Array) {
    if (!width || !height || width > 3840 || height > 2304 || width * height > 3840 * 2160) {
      throw new Error("invalid RIV dimensions");
    }
    if (key) {
      // 关键帧可能只有桌面。先保存会话头的格式，供之后首次出现的视频窗口使用。
      if (data.length < SESSION_HEADER) throw new Error("missing RIV session header");
      const id = data[14];
      this.codec = id === 0 ? null : VIDEO_IDS.get(id);
      if (this.codec === undefined || (this.wasm && !this.wasm.open_stream(id))) throw new Error("invalid RIV video codec");
      // 原生已校验会话头，Wasm 仍需收到完整记录并验证。
      if (!this.wasm) data = data.subarray(SESSION_HEADER);
    }
    if (this.codec === undefined) throw new Error("missing RIV session");
    if (this.wasm) {
      const { memory, reserve, decode, output_len } = this.wasm;
      const input = reserve(data.byteLength);
      if (!input) throw new Error("invalid RIV packet length");
      new Uint8Array(memory.buffer, input, data.byteLength).set(data);
      const ptr = decode(key, width, height);
      if (!ptr) throw new Error("invalid RIV record or missing reference");
      data = new Uint8Array(memory.buffer, ptr, output_len());
    }
    if (data.length < 20) throw new Error("missing RIV canvas update");
    const view = new DataView(data.buffer, data.byteOffset, 20);
    const read = (i: number) => view.getUint16(i, true);
    const [dx, dy, dw, dh, x, y, w, h] = [0, 2, 4, 6, 8, 10, 12, 14].map(read);
    const end = 20 + dw * dh * 4;
    if (dx + dw > width || dy + dh > height || x + w > width || y + h > height ||
        end > data.length || (!!dw !== !!dh) || (!!w !== !!h) || (!w && data.length !== end) ||
        (this.codec === null && (w || (key && (dw !== width || dh !== height))))) {
      throw new Error("invalid RIV canvas update");
    }
    this.width = width;
    this.height = height;
    this.video = { x, y, w, h };
    this.patch = dw ? {
      x: dx, y: dy, w: dw, h: dh,
      pixels: new Uint8ClampedArray(data.buffer as ArrayBuffer, data.byteOffset + 20, end - 20),
    } : undefined;
    return this.codec && end < data.length
      ? { codec: this.codec, width: w, height: h, key: !!view.getUint32(16, true), data: data.subarray(end) }
      : null;
  }

  /** 仅在整条记录就绪后绘制。桌面单独更新时，仍叠上上一次解码的视频窗口。 */
  present(frame?: VideoImage): VideoImage {
    const { width, height, patch, video: { w, h, x, y } } = this;
    if (frame) {
      const [fw, fh] = imageSize(frame);
      if (fw !== w || fh !== h) {
        if ("close" in frame) frame.close();
        throw new Error("wrong RIV video dimensions");
      }
    }
    if (frame || !w) this.close();
    if (frame && w === width && h === height) return frame;
    if (frame) this.overlay = frame;
    if (w && !this.overlay) throw new Error("missing RIV video window");
    this.ctx ??= new OffscreenCanvas(width, height).getContext("2d", { alpha: false });
    if (!this.ctx) throw new Error("no RIV canvas");
    if (patch) this.ctx.putImageData(new ImageData(patch.pixels, patch.w, patch.h), patch.x, patch.y);
    this.patch = undefined;
    if (this.overlay) this.ctx.drawImage(this.overlay, x, y);
    return this.ctx.canvas;
  }

  close() {
    if (this.overlay && "close" in this.overlay) this.overlay.close();
    this.overlay = null;
  }
}
