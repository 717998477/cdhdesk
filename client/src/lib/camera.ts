// 只有用户已主动打开转发、对方又正在读摄像头，才打开本机摄像头。网页版由浏览器处理授权。
// 主线程只移交 VideoFrame；等到 Worker 处理完才取下一帧，既不排队也不读回像素。
export type CameraError = "unsupported" | "denied" | "noDevice" | "failed";

export class CameraCapture {
  private generation = 0;
  private release: (() => void) | null = null;
  private attach: (generation: number, port: MessagePort | null) => void;
  private failed: (error: CameraError) => void;

  constructor(attach: (generation: number, port: MessagePort | null) => void, failed: (error: CameraError) => void) {
    this.attach = attach;
    this.failed = failed;
  }

  stop() {
    ++this.generation;
    this.release?.();
    this.release = null;
  }

  async start(request: number) {
    this.stop();
    const gen = this.generation;
    const fail = (error: CameraError) => {
      if (gen !== this.generation) return;
      this.stop();
      this.failed(error);
    };
    if (!navigator.mediaDevices?.getUserMedia || typeof VideoFrame === "undefined"
      || typeof OffscreenCanvas === "undefined" || !OffscreenCanvas.prototype.convertToBlob) {
      fail("unsupported");
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: false,
        video: { width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 30, max: 30 } },
      });
      const tracks = stream.getTracks();
      if (gen !== this.generation) {
        for (const track of tracks) track.stop();
        return;
      }
      const track = stream.getVideoTracks()[0];
      if (!track || /^Airhand (Screen|Camera)$/i.test(track.label)) {
        for (const t of tracks) t.stop();
        fail("noDevice");
        return;
      }
      // Chromium 的轨道处理器不用在页面里播放视频，最小化时不依赖页面的绘制时钟。
      const Processor = (globalThis as typeof globalThis & {
        MediaStreamTrackProcessor?: new (init: { track: MediaStreamTrack; maxBufferSize: number }) => {
          readable: ReadableStream<VideoFrame>;
        };
      }).MediaStreamTrackProcessor;
      const video = document.createElement("video");
      const { port1, port2 } = new MessageChannel();
      let reader: ReadableStreamDefaultReader<VideoFrame> | undefined;
      let callback = 0;
      let timer: number | undefined;
      this.release = () => {
        if (callback) video.cancelVideoFrameCallback(callback);
        clearTimeout(timer);
        void reader?.cancel().catch(() => {});
        port1.close();
        for (const track of tracks) track.stop();
        video.srcObject = null;
        this.attach(request, null);
      };
      for (const track of tracks) track.onended = () => fail("noDevice");
      if (Processor) {
        reader = new Processor({ track, maxBufferSize: 1 }).readable.getReader();
        const read = async () => {
          if (gen !== this.generation) return;
          try {
            const result = await reader!.read();
            if (result.done) { fail("noDevice"); return; }
            const frame = result.value;
            if (gen !== this.generation) { frame.close(); return; }
            port1.postMessage(frame, [frame]);
          } catch { fail("failed"); }
        };
        this.attach(request, port2);
        port1.onmessage = (e) => e.data === "next" ? void read() : fail("failed");
        await read();
        return;
      }
      video.muted = video.playsInline = true;
      video.srcObject = stream;
      await video.play();
      if (gen !== this.generation) return;
      this.attach(request, port2);
      const submit = () => {
        if (gen !== this.generation) return;
        try {
          const frame = new VideoFrame(video);
          port1.postMessage(frame, [frame]);
        } catch { fail("failed"); }
      };
      const next = () => {
        if (gen !== this.generation) return;
        if (typeof video.requestVideoFrameCallback === "function") callback = video.requestVideoFrameCallback(submit);
        else timer = window.setTimeout(submit, 34);
      };
      port1.onmessage = (e) => e.data === "next" ? next() : fail("failed");
      next();
    } catch (e) {
      const name = e instanceof DOMException ? e.name : "";
      fail(name === "NotAllowedError" || name === "SecurityError" ? "denied"
        : name === "NotFoundError" || name === "OverconstrainedError" ? "noDevice" : "failed");
    }
  }
}
