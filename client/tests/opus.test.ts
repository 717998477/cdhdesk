import assert from "node:assert/strict";
import { test, type TestContext } from "node:test";
import { createDecoder, createEncoder, getPacketInfo } from "libopus-wasm";
import { AudioStream } from "../src/lib/audio-decoder.ts";
import { MicEncoder } from "../src/lib/mic-encoder.ts";
import { AUDIO, AUDIO_FRAME, audioHeader, kind, payload } from "../src/lib/media.ts";
import { OpusStream, type OpusBackend } from "../src/lib/opus.ts";

function codecs(t: TestContext, replacements: Record<string, unknown>) {
  for (const [key, value] of Object.entries(replacements)) {
    const prev = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { value, configurable: true });
    t.after(() => {
      if (prev) Object.defineProperty(globalThis, key, prev);
      else Reflect.deleteProperty(globalThis, key);
    });
  }
}

function playback(t: TestContext) {
  const audio = new AudioStream();
  const messages: any[] = [];
  const pipe = new MessageChannel();
  pipe.port1.onmessage = (e) => messages.push(e.data);
  audio.setPort(pipe.port2);
  t.after(() => {
    audio.setPort(null);
    pipe.port1.close();
  });
  return { audio, messages };
}

const tone = Float32Array.from({ length: AUDIO_FRAME }, (_, i) => 0.6 * Math.sin(i * 0.1));

async function stereoPacket() {
  const encoder = await createEncoder({ channels: 2, bitrate: 96_000 });
  try {
    // 只有左声道有声音，可以检查交错 PCM → 分声道的转换。
    return encoder.encodeFloat(Float32Array.from({ length: 2 * tone.length }, (_, i) => i % 2 ? 0 : tone[i / 2]));
  } finally {
    encoder.free();
  }
}

test("没有 AudioDecoder：libopus 播放立体声；重连不串包，坏包不影响下一包，静音后沿用采集时间", async (t) => {
  codecs(t, { AudioDecoder: undefined, EncodedAudioChunk: undefined });
  const packet = await stereoPacket();
  const { audio, messages } = playback(t);
  audio.setExtraDelay(30);
  audio.push(true, 1, packet);
  audio.reset();
  audio.push(true, 100_000, packet);
  audio.push(false, 120_000, Uint8Array.of(255));
  audio.push(true, 900_000, packet);
  await t.waitFor(() => assert.equal(messages.length, 4));
  assert.deepEqual(messages.map((m) => m.type), ["extra", "reset", "pcm", "pcm"]);
  assert.equal(messages[0].ms, 30);
  assert.deepEqual(messages.slice(2).map((m) => [m.start, m.hostUs]), [[true, 100_000], [true, 900_000]]);
  const [left, right] = messages[2].planes;
  assert.equal(left.length, 960);
  assert.equal(right.length, 960);
  assert.ok(Math.max(...left) > 0.4);
  assert.ok(Math.max(...right.map(Math.abs)) < 0.01);
});

test("不支持 Opus 编码：麦克风发出真实的 48 kHz 单声道 20 ms 包，重新打开只重置 start", async (t) => {
  codecs(t, {
    AudioEncoder: { isConfigSupported: async () => ({ supported: false }) },
    AudioData: class {},
  });
  const packets: Uint8Array[] = [];
  const mic = new MicEncoder((pkt) => packets.push(pkt));
  const first = new MessageChannel(), second = new MessageChannel();
  const decoder = await createDecoder({ channels: 1 });
  t.after(() => {
    mic.setPort(null);
    first.port1.close();
    second.port1.close();
    decoder.free();
  });
  mic.setPort(first.port2);
  first.port1.postMessage(tone);
  first.port1.postMessage(tone);
  await t.waitFor(() => assert.equal(packets.length, 2));
  mic.setPort(second.port2);
  first.port1.postMessage(tone);
  second.port1.postMessage(tone);
  await t.waitFor(() => assert.equal(packets.length, 3));
  const headers = packets.map((p) => audioHeader(new DataView(p.buffer)));
  assert.deepEqual(headers.map((h) => [h.seq, h.start]), [[1, true], [2, false], [3, true]]);
  assert.equal(headers[1].captureUs - headers[0].captureUs, 20_000);
  assert.ok(headers[2].captureUs > headers[1].captureUs);
  for (const packet of packets) {
    const dv = new DataView(packet.buffer);
    assert.equal(kind(dv), AUDIO);
    const opus = payload(packet, dv);
    assert.ok(opus.length > 0 && opus.length <= 900);
    const info = await getPacketInfo(opus);
    assert.deepEqual([info.channels, info.samples, info.durationMs], [1, 960, 20]);
    assert.ok(Math.max(...decoder.decodeFloat(opus)) > 0.1);
  }
});

test("优先用 WebCodecs，异步出错时只把还没输出的包交给 libopus，旧回调无效", async (t) => {
  const packet = await stereoPacket();
  let callbacks: AudioDecoderInit;
  let closed = 0, submitted = 0, released = 0;
  codecs(t, {
    EncodedAudioChunk: class {},
    AudioDecoder: class {
      static async isConfigSupported() { return { supported: true }; }
      constructor(init: AudioDecoderInit) { callbacks = init; }
      configure() {}
      decode() { submitted++; }
      close() { closed++; }
    },
  });
  t.mock.method(console, "warn", () => {});
  const { audio, messages } = playback(t);
  audio.push(true, 100_000, packet);
  audio.push(false, 120_000, packet);
  await t.waitFor(() => assert.equal(submitted, 2));
  const short = { numberOfFrames: 648, numberOfChannels: 2, copyTo() {}, close() { released++; } } as AudioData;
  callbacks!.output(short);
  callbacks!.error(new DOMException("codec failed"));
  callbacks!.output(short);
  await t.waitFor(() => assert.equal(messages.length, 2));
  assert.equal(closed, 1);
  assert.equal(released, 2);
  assert.deepEqual(messages.map((m) => [m.hostUs, m.start, m.planes[0].length]), [
    [106_500, true, 648], [120_000, false, 960],
  ]);
});

test("麦克风原生编码中途失败：同一帧交给 libopus，序号和采集时间连续，新编码器标记 start", async (t) => {
  let encoded = 0, closed = 0, released = 0;
  codecs(t, {
    AudioData: class { close() { released++; } },
    AudioEncoder: class {
      static async isConfigSupported() { return { supported: true }; }
      callbacks: AudioEncoderInit;
      constructor(init: AudioEncoderInit) { this.callbacks = init; }
      configure() {}
      encode() {
        if (encoded++) throw new Error("encoder failed");
        this.callbacks.output({ byteLength: 1, copyTo: (out: Uint8Array) => out.set([42]) } as EncodedAudioChunk);
      }
      close() { closed++; }
    },
  });
  t.mock.method(console, "warn", () => {});
  const packets: Uint8Array[] = [];
  const mic = new MicEncoder((pkt) => packets.push(pkt));
  const { port1, port2 } = new MessageChannel();
  t.after(() => {
    mic.setPort(null);
    port1.close();
  });
  mic.setPort(port2);
  for (let i = 0; i < 3; i++) port1.postMessage(tone);
  await t.waitFor(() => assert.equal(packets.length, 3));
  assert.equal(closed, 1);
  assert.equal(released, 2);
  const headers = packets.map((p) => audioHeader(new DataView(p.buffer)));
  assert.deepEqual(headers.map((h) => [h.seq, h.start, h.captureUs - headers[0].captureUs]), [
    [1, true, 0], [2, true, 20_000], [3, false, 40_000],
  ]);
  assert.deepEqual(payload(packets[0], new DataView(packets[0].buffer)), Uint8Array.of(42));
  const info = await getPacketInfo(payload(packets[1], new DataView(packets[1].buffer)));
  assert.equal(info.samples, 960);
});

test("等待 WASM 时只留最近 100 ms；关闭后迟到的实例会释放，失败只通知当前流一次", async (t) => {
  const pending = Promise.withResolvers<OpusBackend<number>>();
  let opened = 0, closed = 0, failed = 0;
  const frames: number[] = [];
  const backend = { push: (v: number) => frames.push(v), close: () => { closed++; } };
  t.mock.method(console, "warn", () => {});
  const stream = new OpusStream<number>({
    native: async () => null,
    wasm: async () => {
      opened++;
      if (opened === 1) return pending.promise;
      if (opened === 2) return backend;
      throw new Error("WASM disabled");
    },
    unsupported: () => { failed++; },
    maxQueue: 10,
  });
  stream.start();
  stream.push(-1);
  await t.waitFor(() => assert.equal(opened, 1));
  stream.start();
  pending.resolve(backend);
  for (let i = 0; i < 10; i++) stream.push(i);
  await t.waitFor(() => assert.ok(closed === 1 && frames.length > 0));
  assert.deepEqual(frames, [5, 6, 7, 8, 9]);
  stream.start();
  await t.waitFor(() => assert.equal(failed, 1));
  stream.push(10);
  stream.stop();
  assert.equal(closed, 2);
  assert.equal(opened, 3);
  assert.equal(failed, 1);
});
