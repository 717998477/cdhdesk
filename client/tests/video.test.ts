import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { VideoPlayer } from "../src/lib/video.ts";
import { installRiv } from "../src/lib/riv.ts";

function playback(t: TestContext, initiallySilent = false) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const previous = (globalThis as any).VideoDecoder;
  const chunks = (globalThis as any).EncodedVideoChunk;
  const decoders: any[] = [];
  (globalThis as any).VideoDecoder = class {
    state = "configured";
    decodeQueueSize = 0; // 已经接收输入，不代表解出了画面
    callbacks: any;
    submitted: number[] = [];
    silent = initiallySilent;
    constructor(callbacks: any) { this.callbacks = callbacks; decoders.push(this); }
    configure(config: VideoDecoderConfig) { this.config = config; }
    config?: VideoDecoderConfig;
    close() { this.state = "closed"; }
    decode({ timestamp }: EncodedVideoChunk) {
      this.submitted.push(timestamp);
      if (!this.silent) this.callbacks.output({ timestamp, displayWidth: 64, displayHeight: 64, close() {} });
    }
  };
  (globalThis as any).EncodedVideoChunk = class { constructor(init: any) { Object.assign(this, init); } };
  const keys: number[] = [];
  const unsupported: number[] = [];
  const failures: unknown[][] = [];
  const drawn = [0, 0];
  const sizes: number[][] = [], draws: any[][] = [], enhanced: any[][] = [];
  const players = [0, 1].map((i) => new VideoPlayer({
    canvas: { width: 64, height: 64 } as any,
    ctx: { drawImage(...args: any[]) { drawn[i]++; draws.push(args); } } as any,
    sync: { onVideo: (_h: number, now: number) => now } as any,
    requestKeyframe() { keys.push(i); }, unsupported(...args) { unsupported.push(i); failures.push(args); },
    recovered() {}, resized(w, h) { sizes.push([i, w, h]); },
    enhance(...args) { enhanced.push(args); return null; },
  }));
  const push = (stream: number, seq: number, key = false) => players[stream].push({
    stream, seq, key, codec: "av1", width: 64, height: 64, captureUs: 0,
  }, new Uint8Array(1));
  t.after(() => {
    for (const player of players) player.dispose();
    (globalThis as any).VideoDecoder = previous;
    (globalThis as any).EncodedVideoChunk = chunks;
  });
  return { players, push, decoders, keys, unsupported, failures, drawn, sizes, draws, enhanced };
}

// 原生 CanvasDecoder 的全屏 H.264 更新。这里模拟 WebCodecs 的输出时机，不解码 NAL。
function pushRiv(player: VideoPlayer, seq: number, key = false, codec = 4) {
  const data = new Uint8Array(25);
  const h = new DataView(data.buffer);
  h.setUint16(12, 64, true);
  h.setUint16(14, 64, true);
  h.setUint32(16, Number(key), true);
  data.set([0, 0, 0, 1, key ? 0x65 : 0x41], 20);
  const header = new Uint8Array(19);
  header[14] = codec;
  player.push({ stream: 0, seq, key, codec: "riv", width: 64, height: 64, captureUs: 0 },
    key ? new Uint8Array([...header, ...data]) : data);
}

test("RIV：AV1/HEVC 视频层使用对应硬解，出错只降级视频层，旧回调不再绘制", (t) => {
  installRiv("native");
  const { players: [player], decoders, failures, drawn } = playback(t, true);
  pushRiv(player, 1, true, 2);
  assert.match(decoders[0].config.codec, /^av01\./);
  assert.equal(decoders[0].config.hardwareAcceleration, "prefer-hardware");
  t.mock.timers.tick(260);
  assert.deepEqual(failures, [["riv", "av1"]]);
  pushRiv(player, 2, true, 3);
  assert.match(decoders[1].config.codec, /^hvc1\./);
  decoders[0].callbacks.output({ close() {} });
  decoders[1].callbacks.error(new Error("HEVC unavailable"));
  assert.deepEqual(failures[1], ["riv", "h265"]);
  pushRiv(player, 3, true);
  assert.match(decoders[2].config.codec, /^avc1\./);
  assert.equal(drawn[0], 0);
});

test("RIV：AV1 暴露的填充行在合成前裁掉", (t) => {
  installRiv("native");
  const { players: [player], decoders, failures, sizes } = playback(t, true);
  const previous = globalThis.OffscreenCanvas;
  Object.assign(globalThis, { OffscreenCanvas: class {
    width = 64;
    height = 64;
    getContext() { return { canvas: this, drawImage() {} }; }
  } });
  t.after(() => { globalThis.OffscreenCanvas = previous; });
  let closed = 0;
  pushRiv(player, 1, true, 2);
  decoders[0].callbacks.output({
    timestamp: 1000, displayWidth: 64, displayHeight: 72, codedWidth: 64, codedHeight: 72,
    visibleRect: { x: 0, y: 0, width: 64, height: 72 }, close() { closed++; },
  });
  t.mock.timers.tick(300);
  assert.deepEqual(sizes, [[0, 64, 64]]);
  assert.equal(closed, 1);
  assert.deepEqual(failures, []);
});

test("RIV：硬解等下一帧时用原来的 IDR 重试软件解码，保留后续增量和静止首帧", async (t) => {
  installRiv("native");
  const { players: [player], decoders, keys, unsupported, drawn, push } = playback(t, true);
  pushRiv(player, 1, true);
  pushRiv(player, 2);
  assert.equal(decoders[0].config.hardwareAcceleration, "no-preference");
  t.mock.timers.tick(260);
  assert.equal(decoders[0].state, "closed");
  assert.equal(decoders[1].config.hardwareAcceleration, "prefer-software");
  let closed = 0;
  const first = () => ({ displayWidth: 64, displayHeight: 64, timestamp: 1000, close() { closed++; } });
  decoders[0].callbacks.output(first());
  assert.deepEqual([drawn[0], closed], [0, 1]);
  decoders[1].silent = false;
  decoders[1].callbacks.output(first());
  await Promise.resolve();
  assert.deepEqual([drawn[0], player.latest?.timestamp], [2, 2000]);
  assert.deepEqual([keys, unsupported], [[], []]);
  push(0, 3, true);
  assert.equal(decoders[2].config.hardwareAcceleration, "no-preference");
  pushRiv(player, 4, true);
  t.mock.timers.tick(260);
  assert.equal(decoders[4].config.hardwareAcceleration, "prefer-software");
  assert.deepEqual(decoders[4].submitted, [4000], "没有下一帧也会重新提交首帧");
});

test("RIV：正常出图或重置会取消重试，首帧连续排满时不无限请求刷新", (t) => {
  installRiv("native");
  const { players: [player], decoders, keys, unsupported, failures, drawn } = playback(t, true);
  pushRiv(player, 1, true);
  decoders[0].callbacks.output({ displayWidth: 64, displayHeight: 64, timestamp: 1000, close() {} });
  t.mock.timers.tick(500);
  assert.deepEqual([drawn[0], decoders.length], [1, 1]);
  pushRiv(player, 2, true);
  player.reset();
  t.mock.timers.tick(500);
  assert.equal(decoders.length, 2);
  for (const seq of [10, 20]) {
    pushRiv(player, seq, true);
    for (let i = 1; i <= 9; i++) pushRiv(player, seq + i);
  }
  assert.equal(decoders.at(-1).config.hardwareAcceleration, "prefer-software");
  assert.deepEqual([keys, unsupported], [[0, 0], [0]]);
  assert.deepEqual(failures, [["riv", "h264"]]);
});

test("AV1：按包头裁掉硬解暴露的右侧和底部填充，重画、增强和 USB 都取有效画面（#198）", (t) => {
  const { players: [player], decoders, sizes, draws, enhanced, keys } = playback(t, true);
  const previous = globalThis.OffscreenCanvas;
  const crops: any[][] = [];
  Object.assign(globalThis, { OffscreenCanvas: class {
    width: number;
    height: number;
    constructor(w: number, h: number) { this.width = w; this.height = h; }
    getContext() { return { canvas: this, drawImage: (...args: any[]) => crops.push(args) }; }
  } });
  t.after(() => { globalThis.OffscreenCanvas = previous; });
  const push = (seq: number, width: number, height: number) => player.push({
    seq, stream: 0, key: true, codec: "av1", width, height, captureUs: 0,
  }, new Uint8Array(1));
  let closed = 0;
  const padded = (seq: number) => ({
    timestamp: seq * 1000, codedWidth: 1920, codedHeight: 1088, displayWidth: 1920, displayHeight: 1088,
    visibleRect: { x: 0, y: 0, width: 1920, height: 1088 }, close() { closed++; },
  });
  push(1, 1238, 696);
  const first = padded(1);
  decoders[0].callbacks.output(first);
  const image = player.latest as OffscreenCanvas;
  assert.deepEqual([image.width, image.height], [1238, 696]);
  assert.deepEqual(crops, [[first, 0, 0]], "原尺寸贴到左上角，不把整张缓冲区缩进画布");
  assert.deepEqual(draws[0], [image, 0, 0]);
  assert.equal(closed, 1);
  player.setLayout({ w: 619, h: 348 }, "medium");
  assert.deepEqual(enhanced[0], [image, 619, 348, "medium"]);
  assert.deepEqual(draws[1], [image, 0, 0, 619, 348]);
  push(2, 1238, 696);
  decoders[0].callbacks.output(padded(2));
  assert.equal(player.latest, image, "同一解码器复用裁剪画布");
  assert.equal(crops.length, 2);

  push(3, 1920, 1080);
  decoders[0].callbacks.output(padded(2)); // 旧解码器迟到的帧
  decoders[1].callbacks.output(padded(3));
  assert.equal(closed, 4);
  assert.equal(crops.length, 3);
  assert.deepEqual(sizes, [[0, 1238, 696], [0, 1920, 1080]]);
  t.mock.timers.tick(3_000);
  assert.deepEqual(keys, []);
});

test("解码器已裁剪、按比例显示、画面小于包头或不是普通 AV1 时保留原帧", (t) => {
  const { players: [player], decoders } = playback(t, true);
  const configure = (codec: "av1" | "h265") => player.push({
    seq: 1, stream: 0, key: true, codec, width: 1238, height: 696, captureUs: 0,
  }, new Uint8Array(1));
  const original = (overrides = {}) => {
    const frame = {
      timestamp: 1000, codedWidth: 1920, codedHeight: 1088, displayWidth: 1920, displayHeight: 1088,
      visibleRect: { x: 0, y: 0, width: 1920, height: 1088 }, close() {}, ...overrides,
    };
    decoders.at(-1).callbacks.output(frame);
    assert.equal(player.latest, frame);
  };
  configure("av1");
  original({ displayWidth: 1238, displayHeight: 696, visibleRect: { x: 0, y: 0, width: 1238, height: 696 } });
  original({ visibleRect: { x: 8, y: 0, width: 1904, height: 1088 } });
  original({ displayWidth: 1700 });
  original({ codedHeight: 680, displayHeight: 680, visibleRect: { x: 0, y: 0, width: 1920, height: 680 } });
  configure("h265");
  original();
});

test("切换真彩重建解码器，拒绝降采样输出并能切回普通 AV1", (t) => {
  const { players, push, decoders, keys, unsupported, drawn } = playback(t, true);
  push(0, 1, true);
  const high = (seq: number) => players[0].push({
    stream: 0, seq, key: true, codec: "av1High", width: 64, height: 64, captureUs: 0,
  }, new Uint8Array(1));
  high(2);
  assert.equal(decoders[0].state, "closed");
  assert.equal(decoders[1].config.codec, "av01.1.13M.08.0.000.01.01.01.0");
  assert.equal(decoders[1].config.hardwareAcceleration, "prefer-software");
  let closed = 0;
  const output = (format: string) => decoders[1].callbacks.output({
    timestamp: 2000, displayWidth: 64, displayHeight: 64, format, close() { closed++; },
  });
  output("I444");
  assert.equal(drawn[0], 1);
  output("NV12");
  assert.equal(closed, 1);
  assert.equal(drawn[0], 1);
  assert.deepEqual(unsupported, [0]);
  assert.deepEqual(keys, [0]);
  push(0, 3, true);
  assert.equal(decoders[2].config.codec, "av01.0.13M.08");
});

test("多屏：静止不催帧；恢复送帧后解码器没有输出，只重置卡住的那一路", (t) => {
  const { players, push, decoders, keys, unsupported, drawn } = playback(t);
  push(0, 1, true);
  push(1, 1, true);
  t.mock.timers.tick(10_000);
  assert.deepEqual(keys, []);
  decoders[1].silent = true;
  for (let seq = 2; seq <= 61; seq++) {
    push(0, seq);
    push(1, seq);
    t.mock.timers.tick(20);
  }
  assert.deepEqual(keys, []);
  // 副屏重新静止，不能靠再来一帧才发现之前的帧没画出来。
  t.mock.timers.tick(5_000);
  assert.deepEqual(keys, [1]);
  assert.deepEqual(unsupported, [], "已经成功解过帧，不切换整个会话的编码");
  assert.equal(decoders[0].state, "configured");
  assert.equal(decoders[1].state, "closed");
  push(1, 62, true);
  assert.deepEqual(drawn, [61, 2]);
  decoders[2].silent = true;
  push(1, 63);
  players[1].dispose();
  t.mock.timers.tick(10_000);
  assert.deepEqual(keys, [1], "销毁画面后不再要关键帧");
});

test("静止桌面的首帧和补帧都没有输出，先补关键帧，仍无输出才回退编码格式", (t) => {
  const { push, keys, unsupported } = playback(t, true);
  for (let seq = 1; seq <= 9; seq++) push(0, seq, seq === 1);
  t.mock.timers.tick(2_000);
  assert.deepEqual(keys, [0]);
  assert.deepEqual(unsupported, []);
  push(0, 10, true);
  t.mock.timers.tick(2_000);
  assert.deepEqual(unsupported, [0]);
});

test("解码器跳过一帧后已画出更新的画面，静止期间不用再等旧帧", (t) => {
  const { push, decoders, keys, drawn } = playback(t);
  push(0, 0xffff_fffe, true);
  decoders[0].silent = true;
  push(0, 0xffff_ffff);
  t.mock.timers.tick(2_000);
  decoders[0].silent = false;
  push(0, 0);
  t.mock.timers.tick(2_000);
  t.mock.timers.tick(2_000);
  assert.deepEqual(drawn, [2, 0]);
  assert.deepEqual(keys, []);
});

test("decoder configure errors recover; late output is closed without drawing", () => {
  const previous = (globalThis as any).VideoDecoder;
  const chunks = (globalThis as any).EncodedVideoChunk;
  const decoders: any[] = [];
  let fail = true;
  let drawn = 0, closed = 0, unsupported = 0, keys = 0;
  (globalThis as any).VideoDecoder = class {
    state = "unconfigured";
    decodeQueueSize = 0;
    callbacks: any;
    constructor(callbacks: any) { this.callbacks = callbacks; decoders.push(this); }
    configure() { if (fail) throw new Error("unsupported config"); this.state = "configured"; }
    close() { this.state = "closed"; }
    decode() {}
  };
  (globalThis as any).EncodedVideoChunk = class { constructor(_: any) {} };
  const player = new VideoPlayer({
    canvas: { width: 16, height: 16 } as any,
    ctx: { drawImage() { drawn++; } } as any,
    sync: { onVideo: (_h: number, now: number) => now } as any,
    requestKeyframe() { keys++; }, unsupported() { unsupported++; }, recovered() {}, resized() {},
  });
  const key = { seq: 1, key: true, codec: "av1" as const, width: 16, height: 16, captureUs: 0 };
  const data = new Uint8Array(1);
  try {
    assert.doesNotThrow(() => player.push(key, data));
    assert.equal(unsupported, 1);
    assert.equal(keys, 1);
    assert.equal(decoders[0].state, "closed");
    fail = false;
    player.push(key, data);
    player.reset();
    decoders[1].callbacks.output({ close() { closed++; } });
    assert.equal(closed, 1);
    assert.equal(drawn, 0);
  } finally {
    player.reset();
    (globalThis as any).VideoDecoder = previous;
    (globalThis as any).EncodedVideoChunk = chunks;
  }
});

test("画面增强：canvas 变成显示的大小、用最后一帧马上重画；增强不了时用浏览器缩放；报的是画面的大小", () => {
  const previous = (globalThis as any).VideoDecoder;
  const chunks = (globalThis as any).EncodedVideoChunk;
  const decoders: any[] = [];
  (globalThis as any).VideoDecoder = class {
    state = "unconfigured";
    decodeQueueSize = 0;
    callbacks: any;
    constructor(callbacks: any) { this.callbacks = callbacks; decoders.push(this); }
    configure() { this.state = "configured"; }
    close() { this.state = "closed"; }
    decode() {}
  };
  (globalThis as any).EncodedVideoChunk = class { constructor(_: any) {} };
  const canvas = { width: 16, height: 16 };
  const draws: any[][] = [];
  const ctx: any = { drawImage: (...args: any[]) => draws.push([...args, ctx.imageSmoothingQuality]) };
  const sizes: number[][] = [];
  const enhanced: any[][] = [];
  let enhanceWorks = true;
  const enhancedCanvas = { width: 0, height: 0 };
  const player = new VideoPlayer({
    canvas: canvas as any, ctx,
    sync: { onVideo: (_h: number, now: number) => now } as any,
    requestKeyframe() {}, unsupported() {}, recovered() {},
    resized: (w, h) => sizes.push([w, h]),
    enhance: (frame, w, h, level) => {
      enhanced.push([frame.timestamp, w, h, level]);
      return enhanceWorks ? enhancedCanvas as any : null;
    },
  });
  const frame = (timestamp: number, w = 1280, h = 720) => ({
    timestamp, displayWidth: w, displayHeight: h, closed: false, close() { this.closed = true; },
  });
  try {
    player.push({ seq: 1, key: true, codec: "av1", width: 1280, height: 720, captureUs: 0 }, new Uint8Array(1));
    const output = (f: any) => decoders[0].callbacks.output(f);

    // 不增强：和以前一样按画面的大小画
    const a = frame(1);
    output(a);
    assert.deepEqual(sizes, [[1280, 720]]);
    assert.deepEqual([canvas.width, canvas.height], [1280, 720]);
    assert.deepEqual(draws.at(-1)!.slice(0, 3), [a, 0, 0]);
    assert.equal(a.closed, false, "最后一帧留着重画用");
    const b = frame(2);
    output(b);
    assert.equal(a.closed, true);
    assert.deepEqual(sizes, [[1280, 720]], "大小没变不再报");

    // 打开增强：没有新的帧也马上按显示的大小重画
    player.setLayout({ w: 1920, h: 1080 }, "medium");
    assert.deepEqual(enhanced, [[2, 1920, 1080, "medium"]]);
    assert.deepEqual([canvas.width, canvas.height], [1920, 1080]);
    assert.deepEqual(draws.at(-1)!.slice(0, 3), [enhancedCanvas, 0, 0]);
    assert.deepEqual(sizes, [[1280, 720]], "报的还是画面的大小，不是 canvas 的");
    const n = draws.length;
    player.setLayout({ w: 1920, h: 1080 }, "medium");
    assert.equal(draws.length, n, "没变不重画");

    // 新的帧也增强
    output(frame(3));
    assert.deepEqual(enhanced.at(-1), [3, 1920, 1080, "medium"]);

    // 增强不了（没有 WebGL2、出错）：用浏览器的高质量缩放画到显示的大小
    enhanceWorks = false;
    player.setLayout({ w: 2560, h: 1440 }, "high");
    assert.deepEqual([canvas.width, canvas.height], [2560, 1440]);
    assert.deepEqual(draws.at(-1)!.slice(1), [0, 0, 2560, 1440, "high"]);

    // 缩小也在显卡上完成，开关锐化时直接重画同一帧。
    enhanceWorks = true;
    player.setLayout({ w: 1000, h: 600 }, "high");
    assert.deepEqual(enhanced.at(-1), [3, 1000, 562, "high"]);
    assert.deepEqual([canvas.width, canvas.height], [1000, 562]);
    assert.deepEqual(draws.at(-1)!.slice(0, 3), [enhancedCanvas, 0, 0]);
    player.setLayout({ w: 1000, h: 600 }, "off");
    assert.deepEqual(enhanced.at(-1), [3, 1000, 562, "off"]);
    player.setLayout({ w: 1000, h: 600, fixed: true }, "off");
    assert.deepEqual(enhanced.at(-1), [3, 1000, 600, "off"]);
    assert.deepEqual(sizes, [[1280, 720]], "重采样不改变解码尺寸");

    // 缺少 WebGL2 时仍要画到目标大小，不能再用 CSS 缩小。
    enhanceWorks = false;
    player.setLayout({ w: 640, h: 360 }, "low");
    assert.deepEqual(draws.at(-1)!.slice(1), [0, 0, 640, 360, "high"]);
    assert.equal(ctx.imageSmoothingEnabled, true);
    enhanceWorks = true;

    // 回到原尺寸
    player.setLayout(null, "off");
    assert.deepEqual([canvas.width, canvas.height], [1280, 720]);
    assert.deepEqual(draws.at(-1)!.length, 4);

    // 增强的结果画不上去（浏览器不支持）：这次和以后都用浏览器缩放，不再增强
    const drawImage = ctx.drawImage;
    ctx.drawImage = (...args: any[]) => {
      if (args[0] === enhancedCanvas) throw new Error("unsupported");
      return drawImage(...args);
    };
    player.setLayout({ w: 1920, h: 1080 }, "low");
    assert.deepEqual(draws.at(-1)!.slice(1, 5), [0, 0, 1920, 1080]);
    const tried = enhanced.length;
    player.setLayout({ w: 2560, h: 1440 }, "low");
    assert.equal(enhanced.length, tried);
    assert.deepEqual(draws.at(-1)!.slice(1, 5), [0, 0, 2560, 1440]);

    const last = frame(4);
    output(last);
    player.dispose();
    assert.equal(last.closed, true, "不要这个画面了：最后一帧也放掉");
  } finally {
    player.dispose();
    (globalThis as any).VideoDecoder = previous;
    (globalThis as any).EncodedVideoChunk = chunks;
  }
});
