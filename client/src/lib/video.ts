// 一个会话的画面（在 Worker 里，见 console-worker.ts）：WebCodecs 解码器、音画同步的推迟队列、绘制到 OffscreenCanvas。
// 连接、重连和编码格式的协商在主线程的 RemoteSession 里。
//
// 本地缩小或开启画面增强时，按显示大小在显卡上重采样、按需锐化（见 enhance.ts）。
// 最后一帧留着：显示区域变了、开关增强时画面静止也能马上重画。
import type { Codec } from "./api";
import type { AvSync } from "./avsync";
import { annexBToAvc, avcC, codecString, h264NeedsAvc, markH264NeedsAvc } from "./codec.ts";
import { enhance as enhanceFrame, renderPlan, type Area, type EnhanceLevel } from "./enhance.ts";
import { imageSize, type VideoImage } from "./fit.ts";
import type { VideoHeader } from "./media.ts";
import { RivDecoder } from "./riv.ts";

interface PendingVideo {
  key: boolean;
  codec: Codec;
  seq: number;
  width: number;
  height: number;
  hostUs: number;
  data: Uint8Array;
  due: number;
}
interface VideoOptions {
  canvas: OffscreenCanvas;
  ctx: OffscreenCanvasRenderingContext2D;
  sync: AvSync;
  requestKeyframe(): void;
  unsupported(codec: Codec, rivVideo?: Codec): void;
  recovered(): void;
  /** 画面的大小（像素）变了 */
  resized(w: number, h: number): void;
  /** 一帧解码完成（不包括布局变化导致的重画） */
  presented?(): void;
  /** 增强（默认用 enhance.ts 的；测试里换掉）：返回画好的 canvas，null 时照原来的方法画 */
  enhance?: typeof enhanceFrame;
}

// macOS 上 AV1 硬解可能把整个缓冲区（例如 1920×1088）当成可见画面，桌面在左上角（#198）。
// 包头是实际编码尺寸。只处理未裁剪、未缩放且能完整容纳桌面的帧，避免重复裁剪。
function hasExposedPadding(frame: VideoFrame, width: number, height: number): boolean {
  const { displayWidth: w, displayHeight: h } = frame;
  if ((w === width && h === height) || width <= 0 || height <= 0 || w < width || h < height) return false;
  const r = frame.visibleRect;
  return frame.codedWidth === w && frame.codedHeight === h &&
    r?.x === 0 && r.y === 0 && r.width === w && r.height === h;
}

const MAX_QUEUED = 120;
const MAX_BYTES = 32 * 1024 * 1024;
const MAX_DECODING = 8;
const OUTPUT_TIMEOUT_MS = 2_000;
// 部分硬解会攒多帧才输出首张 H.264（例如旧版 NVENC 没有标注零重排）。
// RIV 合成要等这一张，无法用后续帧填满解码器。H.264 用原 IDR 重试软解，
// HEVC / AV1 则撤回对应能力，让被控端重新选择视频层。
const RIV_FIRST_PICTURE_MS = 250;
export class VideoPlayer {
  decodeAvg = 0;
  private options: VideoOptions;
  private decoder: VideoDecoder | null = null;
  private riv: RivDecoder | null = null;
  /** RIV 的视频解码是异步的，出图之前不要让下一条记录覆盖这一帧的无损底图。 */
  private rivPending: number | null = null;
  private rivSoftware = false;
  private rivStartupTimer: ReturnType<typeof setTimeout> | undefined;
  private configKey = "";
  private codec: Codec = "h264";
  private avc = false;
  private waitKey = true;
  private decoded = 0;
  private outputTimer: ReturnType<typeof setTimeout> | undefined;
  private pending = new Map<number, number>();
  private queue: PendingVideo[] = [];
  private queuedBytes = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** 最后画的一帧（重画用） */
  private last: VideoImage | null = null;
  private presented = false;
  private frameW = 0;
  private frameH = 0;
  /** 显示区域（设备像素；null = 1:1 显示）和增强的强度，见 setLayout */
  private area: Area | null = null;
  private level: EnhanceLevel = "off";
  /** 增强的结果画不上去（浏览器不支持把 WebGL 的 canvas 画到 2D canvas 上）：之后不再增强 */
  private enhanceBroken = false;

  constructor(options: VideoOptions) { this.options = options; }

  /** 借用到下一帧为止，不要 close。 */
  get latest(): VideoImage | null { return this.presented ? this.last : null; }

  private releaseLast() {
    if (this.last && "close" in this.last) this.last.close();
    this.last = null;
  }

  private closeDecoder() {
    clearTimeout(this.rivStartupTimer);
    this.rivStartupTimer = undefined;
    const decoder = this.decoder;
    this.decoder = null; // reject any late callback from the old decoder
    if (decoder && decoder.state !== "closed") decoder.close();
    clearTimeout(this.outputTimer);
    this.outputTimer = undefined;
    this.pending.clear();
    this.decoded = 0;
  }

  reset() {
    // 旧帧只允许在原画布上重画；重新绑定后的 USB 输出必须等本次连接自己的首帧。
    this.presented = false;
    this.closeDecoder();
    this.closeRiv();
    this.rivSoftware = false;
    this.configKey = "";
    this.waitKey = true;
    clearTimeout(this.timer);
    this.timer = undefined;
    this.queue = [];
    this.queuedBytes = 0;
  }

  /** 画面不要了：连最后一帧也放掉 */
  dispose() {
    this.reset();
    this.releaseLast();
    // 原生播放器退出后复用原 canvas，期间码流的尺寸可能已经变过。
    this.frameW = this.frameH = this.decodeAvg = 0;
  }

  /**
   * 画面怎么显示：显示区域 `area`（设备像素；null = 按原尺寸绘制）、增强的强度（off = 不锐化）。
   * 变了就用最后一帧马上重画（画面静止时被控端不再发新的帧）
   */
  setLayout(area: Area | null, level: EnhanceLevel) {
    if (this.level === level && this.area?.w === area?.w && this.area?.h === area?.h && this.area?.fixed === area?.fixed) return;
    this.area = area ? { ...area } : null;
    this.level = level;
    if (this.last) this.render(this.last);
  }

  /** 一个画面包：头 + 码流（见 media.ts） */
  push(h: VideoHeader, data: Uint8Array) {
    const hostUs = h.captureUs;
    const v: PendingVideo = {
      key: h.key, codec: h.codec, seq: h.seq, width: h.width, height: h.height, hostUs, data, due: 0,
    };
    // 恢复帧或切换编码不等已经过时的 RIV 窗口出图，旧回调会被 closeDecoder 拦下。
    if (v.key && this.rivPending !== null) this.reset();
    if (v.key) this.waitKey = false;
    else if (this.waitKey) { this.options.requestKeyframe(); return; }
    const now = performance.now();
    v.due = this.options.sync.onVideo(hostUs, now, this.decodeAvg);
    this.pump();
    if (this.rivPending === null && this.queue.length === 0 && v.due <= now + 1) { this.decode(v); return; }
    this.queue.push(v);
    this.queuedBytes += v.data.byteLength;
    // RIV 在 Worker 内串行提交，不能只看 WebCodecs 的队列。音画同步时只算已经到期的帧。
    const behind = this.rivPending !== null && this.queue.length > MAX_DECODING &&
      this.queue[this.queue.length - MAX_DECODING - 1].due <= now + 1;
    if (behind || this.queue.length > MAX_QUEUED || this.queuedBytes > MAX_BYTES) {
      // Do not burst 120 stale frames into the decoder after a stalled UI.
      // 高帧率下可能在首图超时前就排满。下一次刷新直接用软件解；两条路径都
      // 不出图时只撤回此视频格式，避免「等首图 → 排满 → 重新要关键帧」循环。
      const stalled = this.rivPending !== null && !this.decoded;
      if (stalled && (this.codec !== "h264" || this.rivSoftware)) { this.unsupported(this.codec); return; }
      const software = stalled || this.rivSoftware;
      this.reset();
      this.rivSoftware = software;
      this.options.requestKeyframe();
    } else this.schedule();
  }

  private pump = () => {
    clearTimeout(this.timer);
    this.timer = undefined;
    const now = performance.now();
    while (this.rivPending === null && this.queue.length && this.queue[0].due <= now + 1) {
      const v = this.queue.shift()!;
      this.queuedBytes -= v.data.byteLength;
      this.decode(v);
    }
    this.schedule();
  };
  private schedule() {
    if (this.rivPending !== null || this.timer !== undefined || !this.queue.length) return;
    this.timer = setTimeout(this.pump, Math.max(0, this.queue[0].due - performance.now()));
  }
  flush() {
    for (const v of this.queue) v.due = 0;
    this.pump();
  }

  private unsupported(codec: Codec) {
    const outer = this.riv ? "riv" : codec;
    const rivVideo = this.riv && codec !== "riv" ? codec : undefined;
    const retryAvc = codec === "h264" && !this.rivSoftware && !h264NeedsAvc();
    this.reset();
    if (retryAvc) markH264NeedsAvc();
    else this.options.unsupported(outer, rivVideo);
    this.options.requestKeyframe();
  }

  private decoderFailed() {
    if (this.decoded === 0 || this.riv) this.unsupported(this.codec);
    else { this.reset(); this.options.requestKeyframe(); }
  }

  /**
   * decodeQueueSize 降到 0 只说明解码器接收了输入，不保证输出。每一路独立看进度，
   * 不能靠下一帧触发检查（静止后可能不再来帧），也不能把没有新输入的静止画面当作卡住。
   */
  private watchOutput() {
    if (this.outputTimer !== undefined) return;
    const before = this.decoded;
    this.outputTimer = setTimeout(() => {
      this.outputTimer = undefined;
      if (!this.pending.size) return;
      if (this.decoded !== before) { this.watchOutput(); return; }
      console.warn("video decoder stopped producing frames", this.codec, this.decoded);
      // RIV 一次只提交一个访问单元，不能等第十帧。
      if (this.riv) { this.unsupported(this.codec); return; }
      // 一开始只有少量输入，解码器可能还在缓冲。先补关键帧，仍等至少 10 帧才判定格式不支持。
      if (this.decoded === 0 && this.pending.size < 10) { this.options.requestKeyframe(); return; }
      this.decoderFailed();
    }, OUTPUT_TIMEOUT_MS);
  }

  private closeRiv() {
    this.riv?.close();
    this.riv = null;
    this.rivPending = null;
  }

  private decode(v: PendingVideo) {
    const started = performance.now();
    if (v.codec === "riv") {
      try {
        if (v.key) {
          this.closeDecoder();
          this.closeRiv();
          this.riv = new RivDecoder();
        }
        if (!this.riv) throw new Error("missing RIV session");
        const unit = this.riv.apply(v.key, v.width, v.height, v.data);
        const timestamp = v.seq * 1000;
        if (!unit) {
          const image = this.riv.present();
          this.pending.set(timestamp, started);
          if (this.decoded++ === 0) this.options.recovered();
          this.draw(image, timestamp);
          return;
        }
        if (unit.key) this.closeDecoder();
        this.rivPending = timestamp;
        const video: PendingVideo = { ...v, ...unit };
        if (video.codec !== "h264") this.rivSoftware = false;
        this.decodeVideo(video, started);
        if (unit.key && !this.rivSoftware && this.rivPending === timestamp) {
          this.rivStartupTimer = setTimeout(() => {
            if (this.rivPending !== timestamp) return;
            if (video.codec !== "h264") { this.unsupported(video.codec); return; }
            this.closeDecoder();
            this.rivSoftware = true;
            // 只重放视频单元，不重复提交 RIV 记录或移动无损参考图。
            this.decodeVideo(video, performance.now());
          }, RIV_FIRST_PICTURE_MS);
        }
      } catch (e) {
        console.warn("can't decode RIV", e);
        if (v.key) this.unsupported("riv");
        else { this.reset(); this.options.requestKeyframe(); }
      }
      return;
    }
    if (this.riv) {
      this.closeDecoder();
      this.closeRiv();
    }
    this.rivSoftware = false;
    this.decodeVideo(v, started);
  }

  private decodeVideo(v: PendingVideo, started: number) {
    let data = v.data;
    if (v.key) {
      const codec = codecString(v.codec, v.data);
      let description: Uint8Array | undefined;
      if (v.codec === "h264" && h264NeedsAvc()) {
        const conv = annexBToAvc(v.data);
        if (!conv.sps || !conv.pps) {
          if (this.riv) this.unsupported("h264");
          else { this.waitKey = true; this.options.requestKeyframe(); }
          return;
        }
        description = avcC(conv.sps, conv.pps);
        data = conv.data;
      }
      const key = `${codec}/${v.width}x${v.height}/${description?.join(",") ?? "annexb"}`;
      if (!this.decoder || this.decoder.state === "closed" || key !== this.configKey) {
        if (!this.configure(v.codec, codec, v.width, v.height, key, description)) return;
      }
    } else if (this.waitKey || !this.decoder || this.decoder.state === "closed") {
      if (this.riv) this.reset();
      else this.waitKey = true;
      this.options.requestKeyframe();
      return;
    }
    const decoder = this.decoder!;
    if (decoder.decodeQueueSize > MAX_DECODING) { this.reset(); this.options.requestKeyframe(); return; }
    if (this.avc && !v.key) data = annexBToAvc(data).data;
    const timestamp = v.seq * 1000;
    // 没有输出时也要限制计时样本的数量，始终保留最新一次提交。
    if (this.pending.size >= 32) this.pending.delete(this.pending.keys().next().value!);
    this.pending.set(timestamp, started);
    this.watchOutput();
    try {
      decoder.decode(new EncodedVideoChunk({ type: v.key ? "key" : "delta", timestamp, data }));
    } catch {
      if (this.riv) {
        this.unsupported(v.codec);
        return;
      }
      this.reset();
      this.options.requestKeyframe();
    }
  }

  private configure(kind: Codec, codec: string, width: number, height: number, key: string, description?: Uint8Array): boolean {
    this.closeDecoder();
    this.codec = kind;
    this.avc = description !== undefined;
    let decoder: VideoDecoder | null = null;
    let crop: OffscreenCanvasRenderingContext2D | null = null;
    try {
      decoder = new VideoDecoder({
        output: (frame) => {
          if (this.decoder !== decoder) { frame.close(); return; }
          // 某些实现能接收 High 码流，却只输出降采样后的画面。不要把它显示成真彩。
          if (kind === "av1High" && (frame.format === "NV12" || frame.format?.startsWith("I42"))) {
            frame.close();
            this.unsupported(kind);
            return;
          }
          const timestamp = frame.timestamp;
          let image: VideoImage = frame;
          if (this.riv && this.rivPending !== timestamp) { frame.close(); return; }
          if (kind === "av1" && hasExposedPadding(frame, width, height)) {
            // WebKit 画 VideoFrame 时可能忽略源矩形。按 1:1 画到包头大小的画布，靠画布边界
            // 裁掉右边和底部，重画、增强和 USB 输出都使用同一块有效画面，不读回像素。
            try {
              crop ??= new OffscreenCanvas(width, height).getContext("2d", { alpha: false });
              if (!crop) throw new Error("no 2D canvas");
              crop.drawImage(frame, 0, 0);
              image = crop.canvas;
            } catch (e) {
              console.warn("can't crop the decoded AV1 frame", e);
              this.unsupported(kind);
              return;
            } finally { frame.close(); }
          }
          if (this.riv) {
            clearTimeout(this.rivStartupTimer);
            this.rivStartupTimer = undefined;
            this.rivPending = null;
            try {
              image = this.riv.present(image);
            } catch (e) {
              console.warn("can't present RIV", e);
              this.unsupported(kind);
              return;
            }
            if (this.queue.length) queueMicrotask(this.pump);
          }
          if (this.decoded++ === 0) this.options.recovered();
          this.draw(image, timestamp);
        },
        error: (e) => {
          console.warn("video decoder error", e);
          if (this.decoder !== decoder) return;
          this.decoderFailed();
        },
      });
      this.decoder = decoder;
      decoder.configure({ codec, codedWidth: width, codedHeight: height, optimizeForLatency: true,
        hardwareAcceleration: kind === "av1High" || (this.riv && this.rivSoftware) ? "prefer-software"
          : this.riv && kind !== "h264" ? "prefer-hardware" : "no-preference",
        ...(description ? { description } : {}) });
      this.configKey = key;
      this.waitKey = false;
      return true;
    } catch (e) {
      console.warn("can't configure video decoder", e);
      this.unsupported(kind);
      return false;
    }
  }

  private draw(frame: VideoImage, timestamp: number) {
    const t0 = this.pending.get(timestamp);
    if (t0 !== undefined) {
      // 更早的输入即使被解码器跳过也不用再等，按提交顺序清理（序号会回绕）。
      for (const stamp of this.pending.keys()) {
        this.pending.delete(stamp);
        if (stamp === timestamp) break;
      }
      const ms = performance.now() - t0;
      this.decodeAvg = this.decodeAvg === 0 ? ms : this.decodeAvg * 0.9 + ms * 0.1;
    }
    const [w, h] = imageSize(frame);
    if (w !== this.frameW || h !== this.frameH) {
      this.frameW = w;
      this.frameH = h;
      this.options.resized(w, h);
    }
    this.releaseLast();
    this.last = frame;
    this.render(frame);
    this.presented = true;
    this.options.presented?.();
  }

  private render(frame: VideoImage) {
    const { canvas, ctx } = this.options;
    const fw = this.frameW;
    const fh = this.frameH;
    const plan = renderPlan(fw, fh, this.area, this.level);
    // 先增强（失败了 canvas 还没动过）；改 canvas 的大小会清空它，所以紧接着就画
    const enhanced = plan.enhance && !this.enhanceBroken
      ? (this.options.enhance ?? enhanceFrame)(frame, plan.w, plan.h, this.level)
      : null;
    if (canvas.width !== plan.w || canvas.height !== plan.h) {
      canvas.width = plan.w;
      canvas.height = plan.h;
    }
    if (enhanced && this.drawEnhanced(enhanced)) return;
    if (plan.w === fw && plan.h === fh) {
      ctx.drawImage(frame, 0, 0);
    } else {
      // 增强用不了：至少用浏览器的高质量缩放（不锐化）
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = "high";
      ctx.drawImage(frame, 0, 0, plan.w, plan.h);
    }
  }

  private drawEnhanced(enhanced: OffscreenCanvas): boolean {
    try {
      this.options.ctx.drawImage(enhanced, 0, 0);
      return true;
    } catch (e) {
      console.warn("can't draw the enhanced picture, using the browser's scaling", e);
      this.enhanceBroken = true;
      return false;
    }
  }
}
