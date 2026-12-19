import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { VideoPlayer } from "../src/lib/video.ts";

function playback(t: TestContext, initiallySilent = false) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const previous = (globalThis as any).VideoDecoder;
  const chunks = (globalThis as any).EncodedVideoChunk;
  const decoders: any[] = [];
  (globalThis as any).VideoDecoder = class {
    state = "configured";
    decodeQueueSize = 0; // 已经接收输入，不代表解出了画面
    callbacks: any;
    silent = initiallySilent;
    constructor(callbacks: any) { this.callbacks = callbacks; decoders.push(this); }
    configure(config: VideoDecoderConfig) { this.config = config; }
    config?: VideoDecoderConfig;
    close() { this.state = "closed"; }
    decode({ timestamp }: EncodedVideoChunk) {
      if (!this.silent) this.callbacks.output({ timestamp, displayWidth: 64, displayHeight: 64, close() {} });
    }
  };
  (globalThis as any).EncodedVideoChunk = class { constructor(init: any) { Object.assign(this, init); } };
  const keys: number[] = [];
  const unsupported: number[] = [];
  const drawn = [0, 0];
  const players = [0, 1].map((i) => new VideoPlayer({
    canvas: { width: 64, height: 64 } as any,
    ctx: { drawImage() { drawn[i]++; } } as any,
    sync: { onVideo: (_h: number, now: number) => now } as any,
    requestKeyframe() { keys.push(i); }, unsupported() { unsupported.push(i); },
    recovered() {}, resized() {},
  }));
  const push = (stream: number, seq: number, key = false) => players[stream].push({
    stream, seq, key, codec: "av1", width: 64, height: 64, captureUs: 0,
  }, new Uint8Array(1));
  t.after(() => {
    for (const player of players) player.dispose();
    (globalThis as any).VideoDecoder = previous;
    (globalThis as any).EncodedVideoChunk = chunks;
  });
  return { players, push, decoders, keys, unsupported, drawn };
}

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
