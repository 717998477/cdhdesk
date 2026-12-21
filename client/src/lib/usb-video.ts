// 控制台 Worker 的两个方向。摄像头每帧独立压缩后上行；屏幕只写有令牌保护的本机 socket。
import type { CameraState } from "./api";
import { imageSize, type VideoImage } from "./fit.ts";

/** 等比缩放，不裁剪。 */
function fit(ctx: OffscreenCanvasRenderingContext2D, frame: VideoImage) {
  const { width, height } = ctx.canvas;
  const [fw, fh] = imageSize(frame);
  const k = Math.min(width / fw, height / fh);
  const w = Math.round(fw * k), h = Math.round(fh * k);
  if (w !== width || h !== height) {
    ctx.fillStyle = "black";
    ctx.fillRect(0, 0, width, height);
  }
  ctx.drawImage(frame, (width - w) >> 1, (height - h) >> 1, w, h);
}

/** 摄像头有单独的端口。关掉/换会话之后，异步编码才完成的帧也不能发出去。 */
export class WebcamEncoder {
  private port: MessagePort;
  private closed = false;
  private ctx: OffscreenCanvasRenderingContext2D | null = null;
  private nextAt = 0;

  constructor(port: MessagePort, sid: number, generation: number, socket: WebSocket) {
    this.port = port;
    port.onmessage = async (e: MessageEvent<VideoFrame>) => {
      const frame = e.data;
      let result = "next";
      try {
        const now = performance.now();
        // 优先留给按键和画面确认。不要因为共享摄像头触发控制台的发送队列溢出。
        if (this.closed || socket.readyState !== WebSocket.OPEN || socket.bufferedAmount > 128 * 1024 || now < this.nextAt) return;
        this.ctx ??= new OffscreenCanvas(1280, 720).getContext("2d", { alpha: false })!;
        fit(this.ctx, frame);
        const jpeg = await this.ctx.canvas.convertToBlob({ type: "image/jpeg", quality: 0.73 });
        if (jpeg.type !== "image/jpeg" || jpeg.size > 512 * 1024) throw new Error("bad webcam frame");
        if (this.closed || socket.readyState !== WebSocket.OPEN || socket.bufferedAmount > 128 * 1024) return;
        // 避免转成 base64/JSON，Blob 的两个部分作为一条二进制消息发送。
        const head = new DataView(new ArrayBuffer(9));
        head.setUint8(0, 4);
        head.setUint32(1, sid, true);
        head.setUint32(5, generation, true);
        socket.send(new Blob([head, jpeg]));
        // 高噪声或复杂画面优先降帧，平均上行限制在约 10 Mbit/s。
        this.nextAt = Math.max(now - 33, this.nextAt) + jpeg.size / 1250;
      } catch {
        result = "failed";
      } finally {
        frame.close();
        if (!this.closed) port.postMessage(result);
      }
    };
  }

  close() {
    this.closed = true;
    this.port.close();
    this.ctx = null;
  }
}

/** 设备在一次插入期间尺寸固定。优先用解码器的原始尺寸，最大 1080p，也支持竖屏。 */
export function screenSize(width: number, height: number): [number, number] {
  const k = Math.min(1, 1920 / Math.max(width, height), 1080 / Math.min(width, height));
  return [Math.max(16, Math.floor(width * k / 2) * 2), Math.max(16, Math.floor(height * k / 2) * 2)];
}

export class ScreenOutput {
  private socket: WebSocket | null = null;
  private closed = false;
  private width = 0;
  private height = 0;
  private streaming = false;
  private busy = false;
  private dirty = false;
  private nextAt = 0;
  private ctx: OffscreenCanvasRenderingContext2D | null = null;
  private pixels = new Uint8Array();
  private latest: () => VideoImage | null;
  private status: (s: CameraState) => void;
  private url: string;

  constructor(url: string, latest: () => VideoImage | null, status: (s: CameraState) => void) {
    this.url = url;
    this.latest = latest;
    this.status = status;
    this.update();
  }

  private open(frame: VideoImage) {
    const url = new URL(this.url);
    // 绝不能把本机输出发到网页控制台或中转地址。
    if (url.protocol !== "ws:" || url.hostname !== "127.0.0.1") throw new Error("not a local console");
    [this.width, this.height] = screenSize(...imageSize(frame));
    url.search = `?screen=${this.width}x${this.height}`;
    const socket = this.socket = new WebSocket(url);
    socket.onmessage = (e) => {
      if (this.socket !== socket) return;
      const state: CameraState = JSON.parse(e.data);
      this.streaming = state === "streaming";
      this.status(state);
      if (this.streaming) this.update(); // 静止的桌面也要送第一帧
      else if (state !== "ready") this.close();
    };
    socket.onclose = () => {
      if (this.socket === socket) this.fail();
    };
  }

  update() {
    if (this.closed) return;
    const frame = this.latest();
    if (!frame) return;
    if (!this.socket) {
      try { this.open(frame); } catch { this.fail(); }
      return;
    }
    if (!this.streaming) return;
    if (this.busy) { this.dirty = true; return; }
    // 不把待发送的整帧堆在 WebSocket 或 JS 事件队列里。
    this.busy = true;
    const socket = this.socket;
    void this.send(frame, socket).catch(() => {
      if (this.socket === socket) this.fail();
    }).finally(() => {
      this.busy = false;
      if (this.socket === socket && this.dirty) {
        this.dirty = false;
        this.update();
      }
    });
  }

  private async send(frame: VideoImage, socket: WebSocket) {
    const wait = this.nextAt - performance.now();
    if (wait > 1 || socket.bufferedAmount) {
      this.dirty = true;
      await new Promise((resolve) => setTimeout(resolve, Math.max(4, wait)));
      return;
    }
    this.nextAt = performance.now() + 1000 / 60;
    const { width: w, height: h } = this;
    // 硬解 NV12 和软解 I420 只读回一次，不经过 RGB 或 JPEG。copyTo 的源跨 await 要单独持有。
    if ("format" in frame && (frame.format === "NV12" || frame.format === "I420") &&
      frame.visibleRect?.width === w && frame.visibleRect.height === h && frame.displayWidth === w && frame.displayHeight === h) {
      const clone = frame.clone();
      try {
        const len = 1 + w * h * 3 / 2;
        if (this.pixels.byteLength !== len) this.pixels = new Uint8Array(len);
        this.pixels[0] = frame.format === "NV12" ? 0 : 1;
        await clone.copyTo(this.pixels.subarray(1));
        if (this.socket === socket && this.streaming) socket.send(this.pixels);
        return;
      } finally { clone.close(); }
    }
    // 设备插上后切屏、分辨率变化或浏览器不公开像素格式。
    this.ctx ??= new OffscreenCanvas(w, h).getContext("2d", { alpha: false, willReadFrequently: true })!;
    fit(this.ctx, frame);
    const pixels = this.ctx.getImageData(0, 0, w, h).data;
    socket.send(new Blob([new Uint8Array([2]), pixels]));
  }

  private fail() {
    this.close();
    this.status("failed");
  }

  close() {
    this.closed = true;
    this.streaming = false;
    this.socket?.close();
    this.socket = null;
    this.ctx = null;
    this.pixels = new Uint8Array();
  }
}
