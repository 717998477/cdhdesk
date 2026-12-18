import assert from "node:assert/strict";
import { test } from "node:test";
import { CameraCapture } from "../src/lib/camera.ts";
import { screenSize, ScreenOutput, WebcamEncoder } from "../src/lib/usb-video.ts";

test("关闭期间才得到摄像头权限：立即释放轨道，不把端口接到新会话", async () => {
  const media = Object.getOwnPropertyDescriptor(navigator, "mediaDevices");
  const old = { canvas: globalThis.OffscreenCanvas, frame: globalThis.VideoFrame };
  let resolve!: (stream: unknown) => void;
  Object.defineProperty(navigator, "mediaDevices", { configurable: true, value: {
    getUserMedia: () => new Promise(r => { resolve = r; }),
  } });
  Object.assign(globalThis, { OffscreenCanvas: class { convertToBlob() {} }, VideoFrame: class {} });
  try {
    const capture = new CameraCapture(() => assert.fail("stale camera"), () => assert.fail("stale error"));
    let stopped = 0;
    const opening = capture.start(1);
    capture.stop();
    resolve({ getTracks: () => [{ stop: () => stopped++ }] });
    await opening;
    assert.equal(stopped, 1);
  } finally {
    if (media) Object.defineProperty(navigator, "mediaDevices", media);
    else Reflect.deleteProperty(navigator, "mediaDevices");
    Object.assign(globalThis, { OffscreenCanvas: old.canvas, VideoFrame: old.frame });
  }
});

test("摄像头帧带会话和代号；拥塞时不编码，关闭后不再发晚到的 JPEG", async () => {
  const old = globalThis.OffscreenCanvas;
  let resolve!: (value: Blob) => void;
  let encodes = 0;
  Object.assign(globalThis, { OffscreenCanvas: class {
    width = 1280;
    height = 720;
    getContext() { return { canvas: this, drawImage() {} }; }
    convertToBlob() { encodes++; return new Promise<Blob>(r => { resolve = r; }); }
  } });
  try {
    const sent: Blob[] = [];
    const ws: any = { readyState: 1, bufferedAmount: 0, send: (b: Blob) => sent.push(b) };
    const port: any = { postMessage() {}, close() {} };
    let closed = 0;
    const push = () => port.onmessage({ data: { displayWidth: 1280, displayHeight: 720, close() { closed++; } } });
    const encoder = new WebcamEncoder(port, 0x102, 7, ws);
    const jpeg = new Blob([new Uint8Array([255, 216, 255, 217])], { type: "image/jpeg" });
    const first = push();
    resolve(jpeg);
    await first;
    assert.deepEqual([...new Uint8Array(await sent[0].arrayBuffer())], [4, 2, 1, 0, 0, 7, 0, 0, 0, 255, 216, 255, 217]);
    ws.bufferedAmount = 1024 * 1024;
    await push();
    assert.equal(encodes, 1);
    ws.bufferedAmount = 0;
    const late = push();
    encoder.close();
    resolve(jpeg);
    await late;
    assert.equal(sent.length, 1);
    assert.equal(closed, 3);
  } finally { globalThis.OffscreenCanvas = old; }
});

test("屏幕输出只允许本地端点，保留原始尺寸；读者打开时才取像素，关掉后不能重开", async () => {
  assert.deepEqual(screenSize(3840, 2160), [1920, 1080]);
  assert.deepEqual(screenSize(2160, 3840), [1080, 1920]);
  assert.deepEqual(screenSize(1280, 800), [1280, 800]);
  const old = globalThis.WebSocket;
  const sockets: any[] = [];
  const sent: Uint8Array[] = [];
  Object.assign(globalThis, { WebSocket: class {
    url: string;
    bufferedAmount = 0;
    closed = false;
    constructor(url: URL) { this.url = url.href; sockets.push(this); }
    send(data: Uint8Array) { sent.push(data.slice()); }
    close() { this.closed = true; }
  } });
  try {
    let copies = 0;
    const frame: any = {
      displayWidth: 640, displayHeight: 480, visibleRect: { width: 640, height: 480 }, format: "NV12",
      clone() { return { copyTo(target: Uint8Array) { copies++; target.fill(123); }, close() {} }; },
    };
    const states: string[] = [];
    const make = (url: string) => new ScreenOutput(url, () => frame, state => states.push(state));
    make("wss://example.org/console");
    assert.deepEqual(states, ["failed"]);
    assert.equal(sockets.length, 0);
    const output = make("ws://127.0.0.1:32123/token?relay=server");
    const ws = sockets[0];
    assert.equal(ws.url, "ws://127.0.0.1:32123/token?screen=640x480");
    ws.onmessage({ data: '"ready"' });
    output.update();
    assert.equal(copies, 0);
    ws.onmessage({ data: '"streaming"' });
    await new Promise(r => setImmediate(r));
    assert.equal(sent.length, 1);
    assert.equal(sent[0].byteLength, 1 + 640 * 480 * 3 / 2);
    assert.deepEqual([...sent[0].slice(0, 2)], [0, 123]);
    output.close();
    output.update();
    assert.equal(ws.closed, true);
    assert.equal(sockets.length, 1);
    assert.equal(copies, 1);
  } finally { globalThis.WebSocket = old; }
});
