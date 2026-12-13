import assert from "node:assert/strict";
import { test } from "node:test";
import fs from "node:fs";
import vm from "node:vm";
import { stripTypeScriptTypes } from "node:module";
import { ConnectionAttempt } from "../src/lib/connection-attempt.ts";
import { renderPlan } from "../src/lib/enhance.ts";
import { fitSize, stricter, viewMaxShort } from "../src/lib/fit.ts";
import * as media from "../src/lib/media.ts";
import { hitTest, layoutTiles, placeDisplays } from "../src/lib/screens.ts";
import { RemoteInput } from "../src/lib/input.ts";

/** 沙箱里建的对象原型不同，按 JSON 比较 */
const plain = (v: unknown) => JSON.parse(JSON.stringify(v));

/** 假的 canvas：记下样式，位置从样式里读（设备像素比例是 1） */
function fakeCanvas() {
  const style: any = {};
  const px = (v: string | undefined) => parseFloat(v ?? "0") || 0;
  return {
    style,
    removed: false,
    remove() { this.removed = true; },
    getBoundingClientRect: () => ({ left: px(style.left), top: px(style.top), width: px(style.width), height: px(style.height) }),
  };
}

/** 假的弹出窗口（见 popout.ts）：显示区域固定，关掉时和真的一样调用 onClosed */
function fakePopout(w: number, h: number) {
  const p: any = {
    root: { classList: { add() {} } },
    screen: { style: {}, addEventListener() {}, focus() {}, getBoundingClientRect: () => ({ left: 0, top: 0 }) },
    viewport: { w, h }, dpr: 1, closed: false, onClosed: null, onResize: null, onChange: null,
    focus() {},
    close() {
      if (p.closed) return;
      p.closed = true;
      p.onClosed?.();
    },
  };
  return p;
}

// Load the actual session class with browser/backend dependencies replaced by
// small fakes. This tests delivery ordering without a WebView or network.
function sessionHarness(connect?: (code: string, resume: any, opts: any, clipboard: boolean) => Promise<any>) {
  const source = fs.readFileSync(new URL("../src/lib/session.ts", import.meta.url), "utf8")
    .replace(/^import[\s\S]*?from "[^"]+";\r?\n/gm, "");
  const js = stripTypeScriptTypes(source).replace(/\bexport\s+/g, "") + "\nglobalThis.RemoteSession = RemoteSession;";
  let sink: any;
  let resolve: (value: any) => void = () => {};
  const calls: any[] = [];
  const timers: (() => void)[] = [];
  const storeState: any = { enhance: "off", decoders: ["h264"] };
  const sandbox: any = { console, performance, clearTimeout, setTimeout, queueMicrotask, ConnectionAttempt,
    fitSize, stricter, viewMaxShort, renderPlan, media, hitTest, layoutTiles, placeDisplays, RemoteInput, devicePixelRatio: 1,
    codecUsable: () => true, bestCodec: () => "h264",
    store: { get: () => storeState },
    // 手柄：记下交给了哪个会话、震动、要重发
    MAX_PADS: 4,
    gamepads: {
      claim: () => calls.push(["claim"]),
      release: () => calls.push(["release"]),
      resync: () => calls.push(["resync"]),
      rumble: (_s: any, pad: number, large: number, small: number) => calls.push(["rumble", pad, large, small]),
    },
    toProblem: (e: any) => e,
    api: {
      connect: (c: any, o: any, _view: any, onEvent: any, clipboard: boolean) => {
        sink = onEvent;
        return connect ? connect(c, o.resume, o, clipboard) : new Promise(res => { resolve = res; });
      },
      command: async (c: any) => {
        calls.push(
          c.cmd === "settings" ? [c.cmd, c.sid, c.settings]
          : c.cmd === "mic" ? [c.cmd, c.sid, c.enabled]
          : c.cmd === "privacy" || c.cmd === "extend" ? [c.cmd, c.sid, c.on]
          : c.cmd === "view" ? [c.cmd, c.sid, plain(c.streams)]
          : c.cmd === "application" ? [c.cmd, c.sid, c.window]
          : [c.cmd, c.sid],
        );
      },
    },
    // 延时发送用的定时器：由测试手动触发
    window: { setTimeout: (fn: () => void) => { timers.push(fn); return timers.length; } },
  };
  vm.runInNewContext(js, sandbox);
  const session = Object.create(sandbox.RemoteSession.prototype);
  Object.assign(session, {
    attempt: new ConnectionAttempt(), disposed: false, sid: null, state: "connecting", mode: "desktop", settings: {}, visible: true,
    sentView: null, viewAt: -Infinity, viewport: null, displays: [], currentDisplay: 0,
    shown: [0], maxStreams: 1, allDisplays: false, wantName: null, sentLayouts: [],
    // 第 0 路的 canvas（构造函数里建的）；之后要的假的 canvas 由 newCanvas 建（记着它在哪个窗口里）
    canvases: [fakeCanvas()], canvasHome: [null], screen: { style: {}, getBoundingClientRect: () => ({ left: 0, top: 0 }) },
    newCanvas(home: any) { const c: any = fakeCanvas(); c.home = home; return c; },
    popouts: new Map(), opening: new Map(), cursorCss: new WeakMap(),
    view: { setSync() {}, setAudio() {}, setLayout() {}, dispose() {}, addCanvas() {} }, frames: [{ w: 16, h: 9 }],
    input: { reset() {} },
    cursorSlots: new Map(), resume: null, hostKey: null, safety: null, pairing: null,
    onlineAt: -1, attemptAt: 0, retries: 0, dismissedTips: new Set(),
    emit() {}, syncAudio() {}, syncMic() {}, applySyncState() {}, onConnected() { calls.push("connected"); },
  });
  // 也可以走真正的构造函数和输入队列。
  const create = (mode: string) => {
    sandbox.document = { createElement: () => Object.assign(new EventTarget(), fakeCanvas(), { appendChild() {}, focus() {} }) };
    sandbox.ViewScroll = class { detach() {} };
    sandbox.AudioOutput = class { enable() {} disable() {} };
    sandbox.MicCapture = class {};
    sandbox.api.view = () => session.view;
    return new sandbox.RemoteSession("123456", {}, { mouse: "game" }, null, mode);
  };
  return { session, create, calls, timers, store: storeState, event: (ev: any) => sink(ev), resolve: () => resolve({ sid: 7, resume: [], hostName: "host", hostOs: "Android" }) };
}

test("文字分块保留 emoji 的代理对，每块都能独立编码成 UTF-8", () => {
  const { session } = sessionHarness();
  const pieces: string[] = [];
  session.input = { enqueue(events: any[]) { pieces.push(...events.map(e => e.text)); } };
  const text = "x".repeat(511) + "😀" + "𠮷".repeat(600) + "\r\n末尾";
  session.sendText(text);
  assert.equal(pieces.join(""), text.replace(/\r\n/g, "\r"));
  for (const piece of pieces) {
    assert.ok(Array.from(piece).length <= 512);
    assert.equal(Buffer.from(piece, "utf8").toString("utf8"), piece);
  }
});

test("Closed before connect reply cannot resurrect SID, erase reason or remember a device", async () => {
  const h = sessionHarness();
  const connecting = h.session.start();
  h.event({ type: "closed", reason: { kind: "codeChanged" }, retry: false });
  h.resolve();
  await connecting;
  assert.equal(h.session.state, "closed");
  assert.equal(h.session.sid, null);
  assert.equal(h.session.closedReason.kind, "codeChanged");
  assert.deepEqual(h.calls, [["disconnect", 7]]);
});

test("按显示区域请求分辨率：空闲时马上发，连续变化时停下来再发，原始大小时不限", () => {
  const h = sessionHarness();
  const s = h.session;
  Object.assign(s, {
    sid: 7, scaleMode: "fit", interactive: true,
    settings: { fps: 30, bitrateKbps: 4000, maxShort: 1080, adaptive: true, codec: "h264" },
    displays: [{ index: 0, name: "A", width: 2880, height: 1800 }], viewport: { w: 1600, h: 1000 },
  });
  const views = () => h.calls.filter((c) => c[0] === "view").map((c) => c[2]);

  s.updateView();
  assert.deepEqual(views(), [[{ display: 0, maxShort: 1000 }]], "空闲时马上发");
  s.updateView();
  assert.equal(views().length, 1, "没变不重发");

  // 拖动窗口：连续变化只在停下来之后发最后一次
  s.viewport = { w: 1500, h: 900 };
  s.updateView();
  s.viewport = { w: 1400, h: 850 };
  s.updateView();
  assert.equal(views().length, 1);
  h.timers.at(-1)!();
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 850 }]);

  // 用户选的上限不和它混在一起：画质设置照原样发，被控端取较严的
  s.settings = { ...s.settings, maxShort: 720 };
  s.pushSettings();
  assert.equal(h.calls.filter((c) => c[0] === "settings").at(-1)[2].maxShort, 720);

  // 原始大小：不按窗口限制
  s.scaleMode = "native";
  s.viewAt = -Infinity;
  s.updateView();
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 0 }]);
});

test("多屏：同时看所有显示器时每一路按它在拼好的画面里的大小要分辨率，选了的那个在第 0 路；切换马上发", () => {
  const h = sessionHarness();
  const s = h.session;
  // 左边 4K、右边 1080p，底边对齐；窗口 2880×1080
  const displays = [
    { index: 0, name: "A", x: 0, y: 0, width: 3840, height: 2160, primary: true },
    { index: 1, name: "B", x: 3840, y: 1080, width: 1920, height: 1080, primary: false },
  ];
  Object.assign(s, { sid: 7, scaleMode: "fit", interactive: true, viewport: { w: 2880, h: 1080 }, emit() {}, releaseAll() {} });
  s.onEvent({ type: "hello", hostname: "pc", os: "Windows", version: "1", displays, current: 1, shown: [1], maxStreams: 4,
    codecs: ["h264"], platform: "windows", touch: false, actions: [] });
  const views = () => h.calls.filter((c) => c[0] === "view").map((c) => c[2]);
  assert.equal(s.canShowAll, true);
  // 只看一个：对方开始时给的那个
  assert.deepEqual(views(), [[{ display: 1, maxShort: 0 }]]);
  s.setAllDisplays(true);
  // 拼起来 5760×2160，缩到 2880×1080（一半）：选了的 B 在第 0 路，短边各自减半（不低于 360）
  assert.deepEqual(views().at(-1), [{ display: 1, maxShort: 540 }, { display: 0, maxShort: 1080 }]);
  // 对方按这个开始发两路：画面按位置摆好，鼠标在哪一块上就是哪一路
  s.onEvent({ type: "displays", displays, current: 1, shown: [1, 0] });
  assert.equal(s.canvases.length, 2);
  s.hostEl = { getBoundingClientRect: () => ({ width: 2880, height: 1080 }) };
  s.frames = [{ w: 960, h: 540 }, { w: 1920, h: 1080 }];
  s.applyCursor = () => {};
  s.layout();
  assert.equal(s.screen.style.width, "2880px");
  const [b, a] = s.canvases.map((c: any) => c.getBoundingClientRect());
  assert.deepEqual(plain(a), { left: 0, top: 0, width: 1920, height: 1080 });
  assert.deepEqual(plain(b), { left: 1920, top: 540, width: 960, height: 540 });
  assert.deepEqual(plain(s.locate(2000, 600)), { x: 80 / 960, y: 60 / 540, stream: 0 });
  assert.deepEqual(plain(s.locate(100, 100)), { x: 100 / 1920, y: 100 / 1080, stream: 1 });
  // 落在 B 上面的空白里：最近的是 B 的上边
  assert.deepEqual(plain(s.locate(2400, 100)), { x: 0.5, y: 0, stream: 0 });
  // 只看 A：马上发，一路
  s.selectDisplay(0);
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 1080 }]);
  assert.equal(s.allDisplays, false);
  // 对方换了显示器的顺序（插拔）：按名字还是看 A（它现在是第 1 个）
  s.onEvent({ type: "displays", displays: [displays[1], displays[0]], current: 1, shown: [1] });
  assert.deepEqual(views().at(-1), [{ display: 1, maxShort: 1080 }]);
  const sent = views().length;
  s.onEvent({ type: "displays", displays: [displays[1], displays[0]], current: 1, shown: [1] });
  assert.equal(views().length, sent, "没变不重发");
});

test("弹出窗口：一个显示器放到单独的窗口里，主窗口拼剩下的；每一路按各自的窗口要分辨率；关掉窗口就放回来", () => {
  const h = sessionHarness();
  const s = h.session;
  const displays = [
    { index: 0, name: "A", x: 0, y: 0, width: 3840, height: 2160, primary: true },
    { index: 1, name: "B", x: 3840, y: 1080, width: 1920, height: 1080, primary: false },
  ];
  const added: any[] = [];
  Object.assign(s, {
    sid: 7, scaleMode: "fit", interactive: true, viewport: { w: 2880, h: 1080 }, emit() {},
    hostEl: { getBoundingClientRect: () => ({ width: 2880, height: 1080 }) },
    input: { mode: "auto", releaseAll() {}, reset() {}, setRemoteCursorHidden() {} },
    applyCursor() {}, cursorVisible: true,
  });
  s.view = { ...s.view, addCanvas: (i: number, c: any) => added.push([i, c.home ?? null]) };
  s.onEvent({ type: "hello", hostname: "pc", os: "Windows", version: "1", displays, current: 0, shown: [0], maxStreams: 4,
    codecs: ["h264"], platform: "windows", touch: false, actions: [] });
  s.state = "live";
  const views = () => h.calls.filter((c) => c[0] === "view").map((c) => c[2]);

  // 只看 A 的时候：A 是主窗口里仅有的一个，不能弹出去；B 可以（多要一路）
  assert.equal(s.canPopOut(0), false);
  assert.equal(s.canPopOut(1), true);
  // 同时看两个：哪个都能弹出去，但主窗口里要留一个
  s.setAllDisplays(true);
  s.onEvent({ type: "displays", displays, current: 0, shown: [0, 1] });
  s.frames = [{ w: 1920, h: 1080 }, { w: 960, h: 540 }];
  assert.equal(s.canPopOut(0), true);
  assert.equal(s.canPopOut(1), true);

  const p = fakePopout(1920, 1080);
  s.attachPopout("B", p);
  assert.equal(s.isPopped(1), true);
  assert.equal(s.canPopOut(0), false, "主窗口里只剩 A 了");
  // B 的那一路换了一个在弹出窗口里的 canvas 交给 Worker
  assert.deepEqual(added.at(-1), [1, p]);
  assert.equal(s.canvases[1].home, p);
  // A 在主窗口里独占整个显示区域，B 按弹出窗口的大小（1:1，不限）
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 1080 }, { display: 1, maxShort: 0 }]);
  assert.equal(s.screen.style.width, "1920px");
  assert.equal(p.screen.style.width, "1920px", "画面还是旧的大小：小于窗口，等比放大到放得下");
  // 主窗口里的鼠标只会落在 A 上；弹出窗口里的是 B 那一路
  assert.deepEqual(plain(s.locate(1900, 1000)), { x: 1900 / 1920, y: 1000 / 1080, stream: 0 });
  assert.equal(s.locatePopout(p, 10, 10).stream, 1);

  // 用户关掉了弹出窗口：B 放回主窗口（又换一个 canvas），和之前一样拼在一起
  p.close();
  assert.equal(s.isPopped(1), false);
  assert.deepEqual(added.at(-1), [1, null]);
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 1080 }, { display: 1, maxShort: 540 }]);
  assert.equal(s.screen.style.width, "2880px");

  // 只看 A 的时候弹出 B：多要一路给它，弹出窗口里的 canvas 在对方发之前就建好
  s.setAllDisplays(false);
  s.onEvent({ type: "displays", displays, current: 0, shown: [0] });
  const q = fakePopout(1280, 720);
  s.attachPopout("B", q);
  assert.deepEqual(views().at(-1), [{ display: 0, maxShort: 1080 }, { display: 1, maxShort: 720 }]);
  assert.equal(s.canvases[1].home, q);
  // 对方把 B 拔掉了：关掉它的窗口
  s.onEvent({ type: "displays", displays: [displays[0]], current: 0, shown: [0] });
  assert.equal(q.closed, true);
  assert.equal(s.popoutWindows.length, 0);
});

test("应用会话：不选屏，弹窗被拦截时在标签内接收，关闭目标和重连不会恢复旧窗口", async () => {
  const attempts: any[] = [];
  const h = sessionHarness(async (_code, _resume, opts) => {
    attempts.push(opts);
    return { sid: 7, resume: [], hostName: "PC", hostOs: "Windows" };
  });
  const s = h.session;
  const canvases: any[] = [];
  Object.assign(s, {
    mode: "application", audioEnabled: false, clipboardSync: false, foreground: true,
    scaleMode: "fit", input: { mode: "desktop", reset() {}, releaseAll() {} },
    applyCursor() {}, popOut: () => false, viewport: { w: 800, h: 600 },
    hostEl: { getBoundingClientRect: () => ({ width: 800, height: 600 }) },
  });
  s.view.addCanvas = (_i: number, c: any, seq: number) => canvases.push([c.home, seq]);
  await s.start();
  s.state = "live";
  const w = { id: 12, title: "Editor", width: 1600, height: 1200 };
  const report = (state: string, windows = [w], firstSeq = 4) =>
    h.event({ type: "applications", windows, firstSeq, state });
  report("choose");
  s.selectApplication(99, true);
  assert.equal(s.appWindow, null);
  assert.equal(h.calls.some((c) => c[0] === "view" || c[0] === "application"), false);
  s.selectApplication(12, true);
  assert.equal(s.appPopupBlocked, true);
  assert.deepEqual(h.calls.at(-1), ["application", 7, 12]);
  assert.equal(s.appInteractive, false);
  report("active");
  assert.deepEqual(canvases, [[null, 4]]);
  assert.deepEqual(h.calls.at(-1), ["view", 7, [{ display: 0, maxShort: 600 }]]);
  s.appReady = true;
  assert.equal(s.appInteractive, true);
  report("minimized");
  assert.equal(s.appInteractive, false);
  report("active", [{ ...w, title: "Saved" }]);
  assert.equal(s.appWindow.title, "Saved");
  assert.equal(canvases.length, 1, "更改标题不重建解码器");
  const p = fakePopout(1600, 1200);
  s.attachPopout(s.displays[0].name, p);
  assert.deepEqual(canvases.at(-1), [p, 4], "唯一的一路可以放在独立窗口");
  p.close();
  assert.deepEqual(canvases.at(-1), [null, 4]);
  report("closed", [], 0);
  assert.equal(s.appWindow, null);
  assert.equal(s.appInteractive, false);
  report("active");
  assert.equal(s.appWindow, null, "过期状态不能恢复已经关闭的窗口");
  report("choose");
  s.selectApplication(12, false);
  report("active", [w], 30);
  s.listApplications();
  assert.deepEqual(h.calls.at(-1), ["application", 7, null]);
  assert.equal(s.appInteractive, false);
  await s.start();
  assert.equal(attempts.length, 2);
  for (const opts of attempts) {
    assert.equal(opts.application, true);
    assert.equal(opts.audio, false);
    assert.deepEqual(plain(opts.view), []);
  }
  assert.equal(s.appWindow, null);
});

test("画面增强：只给正在操作的会话，关着时不发显示区域；增强时和 1:1 一样对齐到设备像素", () => {
  const h = sessionHarness();
  const s = h.session;
  const layouts: any[] = [];
  const style: any = {};
  const area = (width: number, height: number) => ({ getBoundingClientRect: () => ({ width, height }) });
  Object.assign(s, {
    view: { setLayout: (_stream: number, a: any, l: string) => layouts.push([a, l]) },
    hostEl: area(1920, 1080),
    screen: { style, getBoundingClientRect: () => ({ left: 10.3, top: 5.6 }) },
    frames: [{ w: 1280, h: 720 }], scaleMode: "fit", interactive: true,
    applyCursor() {}, updateView() {},
  });
  s.layout();
  assert.deepEqual(plain(layouts), [[null, "off"]]);
  assert.equal(style.width, "1920px");
  assert.equal(s.canvases[0].style.width, "1920px");
  assert.equal(style.left, "", "浏览器要放大，对齐也没用");
  // 关着时窗口变了不用告诉 Worker
  s.hostEl = area(1600, 900);
  s.layout();
  assert.equal(layouts.length, 1);

  h.store.enhance = "medium";
  s.refreshLayout();
  assert.deepEqual(plain(layouts.at(-1)), [{ w: 1600, h: 900 }, "medium"]);
  assert.equal(style.width, "1600px");
  assert.notEqual(style.left, "", "canvas 就是显示的大小：对齐到设备像素");
  s.layout();
  assert.equal(layouts.length, 2, "没变不重发");

  // 多屏总览的缩略图：不增强
  s.interactive = false;
  s.layout();
  assert.deepEqual(plain(layouts.at(-1)), [null, "off"]);
  // 原始大小（1:1）显示：没有显示区域
  Object.assign(s, { interactive: true, scaleMode: "native" });
  s.layout();
  assert.deepEqual(plain(layouts.at(-1)), [null, "medium"]);
});

test("720p 本地放大保留可见区域中心，不要求被控端改传 4K", () => {
  const h = sessionHarness();
  const s = h.session;
  const style: any = {};
  const host: any = {
    scrollLeft: 0, scrollTop: 0, classList: { toggle() {} },
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 1200, height: 800 }),
  };
  const size = (v: string | undefined) => parseFloat(v ?? "0") || 0;
  const screen: any = {
    style,
    getBoundingClientRect: () => {
      const width = size(style.width), height = size(style.height);
      return {
        left: width > 1200 ? -host.scrollLeft : (1200 - width) / 2,
        top: height > 800 ? -host.scrollTop : (800 - height) / 2,
        width, height,
      };
    },
  };
  Object.assign(s, {
    sid: 7, scaleMode: "native", zoom: 1, interactive: true, hostEl: host, screen,
    frames: [{ w: 1152, h: 720 }],
    displays: [{ index: 0, name: "A", width: 3456, height: 2160 }],
    settings: { fps: 30, bitrateKbps: 1200, maxShort: 720, adaptive: true, codec: "h264" },
    applyCursor() {},
  });
  s.layout();
  assert.equal(style.width, "1152px");
  s.setScaleMode("native", 3);
  assert.equal(style.width, "3456px");
  assert.equal(style.height, "2160px");
  assert.equal(host.scrollLeft, 1128);
  assert.equal(host.scrollTop, 680);
  assert.deepEqual(plain(s.wantedView()), [{ display: 0, maxShort: 0 }]);
  assert.equal(s.settings.maxShort, 720);
  assert.equal(h.calls.some((c) => c[0] === "settings"), false);
  s.setScaleMode("fit");
  assert.equal(host.scrollLeft, 0);
  assert.equal(host.scrollTop, 0);
});

test("多屏本地放大：每一路按放大后的位置摆、相邻的正好接上；放大时不按窗口限制每一路的分辨率", () => {
  const h = sessionHarness();
  const s = h.session;
  // 左边 1080p、右边 1280×1024，底边对齐
  const displays = [
    { index: 0, name: "A", x: 0, y: 0, width: 1920, height: 1080, primary: true },
    { index: 1, name: "B", x: 1920, y: 56, width: 1280, height: 1024, primary: false },
  ];
  Object.assign(s, { sid: 7, scaleMode: "fit", zoom: 1, interactive: true, viewport: { w: 2880, h: 1080 }, emit() {}, releaseAll() {} });
  s.onEvent({ type: "hello", hostname: "pc", os: "Windows", version: "1", displays, current: 0, shown: [0], maxStreams: 4,
    codecs: ["h264"], platform: "windows", touch: false, actions: [] });
  s.setAllDisplays(true);
  s.onEvent({ type: "displays", displays, current: 0, shown: [0, 1] });
  s.hostEl = { getBoundingClientRect: () => ({ width: 2880, height: 1080 }), classList: { toggle() {} } };
  s.frames = [{ w: 1920, h: 1080 }, { w: 1280, h: 1024 }];
  s.applyCursor = () => {};

  s.setScaleMode("native", 1.5);
  assert.equal(s.screen.style.width, "4800px");
  assert.equal(s.screen.style.height, "1620px");
  const [a, b] = s.canvases.map((c: any) => plain(c.getBoundingClientRect()));
  assert.deepEqual(a, { left: 0, top: 0, width: 2880, height: 1620 });
  assert.deepEqual(b, { left: 2880, top: 84, width: 1920, height: 1536 });
  assert.deepEqual(plain(s.wantedView()), [{ display: 0, maxShort: 0 }, { display: 1, maxShort: 0 }]);

  // 回到适应窗口：缩进窗口里，又按显示区域限制分辨率
  s.setScaleMode("fit");
  assert.equal(s.screen.style.width, "2880px");
  assert.ok(s.wantedView().every((v: any) => v.maxShort > 0));
});

test("本地放大的倍率夹在 1 和最大一档之间，不是数的当 1，适应窗口时不放大", () => {
  const s = sessionHarness().session;
  Object.assign(s, { scaleMode: "fit", zoom: 1, interactive: true, hostEl: null });
  const state = () => [s.scaleMode, s.zoom];
  s.setScaleMode("native", 99);
  assert.deepEqual(state(), ["native", 4]);
  s.setScaleMode("native", NaN);
  assert.deepEqual(state(), ["native", 1]);
  s.setScaleMode("native", 2);
  s.setScaleMode("native", 0.2);
  assert.deepEqual(state(), ["native", 1]);
  s.setScaleMode("native", 3);
  s.setScaleMode("fit", 3);
  assert.deepEqual(state(), ["fit", 1]);
});

const granted = { sid: 7, resume: [9], hostName: "host", hostOs: "Windows", hostKey: "ab".repeat(32), safety: "123-456" };

test("仅观看：主画面、弹出窗口、快捷键、手柄、剪贴板都不能操作，重连仍只接收画面和声音", async () => {
  const attempts: any[] = [];
  const h = sessionHarness(async (_code, _resume, opts, clipboard) => {
    attempts.push({ opts, clipboard });
    return granted;
  });
  const s = h.create("viewOnly");
  s.setForeground(true);
  await s.start();
  const displays = ["A", "B"].map((name, index) => ({ name, index, width: 1280, height: 720 }));
  h.event({ type: "hello", hostname: "PC", os: "Windows", platform: "windows", displays, current: 0,
    shown: [0], maxStreams: 2, actions: ["home"], codecs: ["h264"] });
  s.setInteractive(true);
  assert.equal(s.input.interactive, false);
  assert.equal(s.gamePaused, false);
  s.setScaleMode("native", 2);
  assert.equal(s.nativeScale, true);
  s.selectDisplay(1);
  const p = fakePopout(640, 360);
  p.screen.appendChild = () => {};
  s.attachPopout("A", p);
  const other = s.popouts.get("A").input;
  assert.equal(other.interactive, false);
  other.enqueue([{ type: "mouseMove", x: 0.5, y: 0.5 }], true);
  s.screen.dispatchEvent(new Event("blur"));
  s.screen.dispatchEvent(new Event("pointerdown"));
  s.sendCombo(["MetaLeft"]);
  s.sendSystem("home");
  s.sendText("test");
  h.event({ type: "gamepad", state: "ready" });
  s.setGamepadEnabled(true);
  s.gamepadInput([{ type: "gamepad", pad: 0, buttons: 1 }], true);
  h.event({ type: "privacy", state: "on" });
  h.event({ type: "extension", state: "off" });
  h.event({ type: "mic", state: "ready" });
  h.event({ type: "clipboardFiles", clip: 1, items: [] });
  s.setMicEnabled(true);
  s.setPrivacy(true);
  s.setExtension(true);
  s.setClipboardSync(true);
  assert.equal(s.offerFiles({}), false);
  assert.equal(s.remoteFiles, null);
  assert.equal(s.clipboardSync, false);
  s.setAudioEnabled(false);
  s.setAudioEnabled(true);
  s.updateSettings({ fps: 30 });
  await new Promise((r) => setTimeout(r, 15));
  h.event({ type: "closed", reason: { kind: "serverLost" }, retry: true });
  await s.start();
  assert.equal(attempts.length, 2);
  for (const { opts, clipboard } of attempts) {
    assert.equal(opts.viewOnly, true);
    assert.equal(opts.settings.drawCursor, true);
    assert.equal(opts.privacy, false);
    assert.equal(opts.audio, true);
    assert.equal(clipboard, false);
  }
  s.dispose();
  assert.deepEqual(new Set(h.calls.map(([cmd]) => cmd)), new Set(["view", "audio", "settings", "disconnect"]));
});

test("开始时的画质和要不要声音在连接选项里（对方在握手里就知道），连上之后不再另外发", async () => {
  let opts: any;
  const h = sessionHarness(async (_code, _resume, o) => {
    opts = o;
    return granted;
  });
  const s = h.session;
  let enabled = 0;
  const settings = { fps: 60, bitrateKbps: 8000, maxShort: 1080, adaptive: true, codec: "h265" };
  Object.assign(s, {
    settings, audioEnabled: true, foreground: true, audioOn: false,
    audio: { enable() { enabled++; }, disable() {} },
  });
  // 用真正的 syncAudio：连上之后声音已经开着，不用再发 audio 命令
  delete s.syncAudio;
  await s.start();
  // 沙箱里建的对象原型不同，按 JSON 比较
  assert.deepEqual(JSON.parse(JSON.stringify(opts.settings)), settings);
  assert.equal(opts.audio, true);
  assert.equal(s.audioOn, true);
  assert.equal(enabled, 1);
  assert.deepEqual(h.calls.filter((c) => Array.isArray(c) && (c[0] === "audio" || c[0] === "settings")), []);

  // 不在前台（例如切到了别的标签）：开始时不要声音
  let opts2: any;
  const h2 = sessionHarness(async (_code, _resume, o) => {
    opts2 = o;
    return granted;
  });
  Object.assign(h2.session, { settings, audioEnabled: true, foreground: false });
  await h2.session.start();
  assert.equal(opts2.audio, false);
});

test("游戏模式：连接选项里就让对方把光标画进画面；换了模式马上发新的画质；保存的画质里不带它", async () => {
  let opts: any;
  const h = sessionHarness(async (_code, _resume, o) => {
    opts = o;
    return granted;
  });
  const s = h.session;
  // 保存的画质里就算带着（之前存的、Rust 那边读回来的）也不算数：只看鼠标模式
  const settings = { fps: 60, bitrateKbps: 8000, maxShort: 1080, adaptive: true, codec: "h265", drawCursor: false };
  const input: any = { mode: "game", relative: true, reset() {} };
  Object.assign(s, { settings, input });
  await s.start();
  assert.equal(opts.settings.drawCursor, true);
  assert.equal(s.settings.drawCursor, false, "the saved quality isn't touched");
  assert.deepEqual(h.calls.filter((c) => Array.isArray(c) && c[0] === "settings"), []);

  // 换成自动模式：发不带 drawCursor 的画质
  input.mode = "auto";
  s.pushSettings();
  const sent = h.calls.filter((c) => Array.isArray(c) && c[0] === "settings");
  assert.equal(sent.length, 1);
  assert.equal("drawCursor" in sent[0][2], false);

  // 本机指针：游戏模式锁定着不显示，放开了（没锁定）显示普通的指针，好去点画面
  const style: any = {};
  Object.assign(s, { screen: { style } });
  input.mode = "game";
  s.refreshCursor();
  assert.equal(style.cursor, "none");
  input.relative = false;
  s.refreshCursor();
  assert.equal(style.cursor, "default");
});

test("对方是手机：没有鼠标模式，记着的游戏模式也改回自动（不让对方画光标）", () => {
  const h = sessionHarness();
  const s = h.session;
  const modes: any[] = [];
  const input: any = { mode: "game", reset() {}, setMode(m: string, notify: boolean) { modes.push([m, notify]); this.mode = m; } };
  Object.assign(s, { sid: 7, settings: { fps: 30, bitrateKbps: 4000, maxShort: 1080, adaptive: true, codec: "h264" }, input });
  h.session.onEvent({
    type: "hello", hostname: "phone", os: "Android 15", platform: "android", actions: [], version: "0.3.0",
    displays: [], current: 0, shown: [], codecs: ["h264"],
  });
  assert.deepEqual(modes, [["auto", false]]);
  const sent = h.calls.filter((c) => Array.isArray(c) && c[0] === "settings");
  assert.equal(sent.length, 1);
  assert.equal("drawCursor" in sent[0][2], false);
});

test("端到端：记下对方的公钥、之后只认它；要配对码时不自动重连，输入之后带着它连一次", async () => {
  const tried: any[] = [];
  let answer: () => Promise<any> = async () => { throw { kind: "pairingRequired" }; };
  const h = sessionHarness(async (_code, _resume, opts) => {
    tried.push({ hostKey: opts.hostKey, pairing: opts.pairing });
    return answer();
  });
  await h.session.connect().catch((e: any) => h.session.scheduleRetry(e));
  assert.equal(h.session.state, "closed", "要用户输入配对码，不自动重连");
  assert.equal(h.timers.length, 0);

  answer = async () => granted;
  h.session.pairWith("482 913");
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(tried.at(-1), { hostKey: null, pairing: "482913" });
  assert.equal(h.session.hostKey, granted.hostKey);
  assert.equal(h.session.safety, "123-456");

  // 之后重连：带着记下的公钥，不再带配对码
  h.session.sid = null;
  await h.session.connect();
  assert.deepEqual(tried.at(-1), { hostKey: granted.hostKey, pairing: null });

  // 对方的身份变了：不自动重连，也不能不验证就换成新的；用户输入配对码重新配对，配对码认的是对方，记下新的
  answer = async () => { throw { kind: "hostKeyChanged" }; };
  h.session.sid = null;
  await h.session.connect().catch((e: any) => h.session.scheduleRetry(e));
  assert.equal(h.session.state, "closed");
  assert.equal("trustNewIdentity" in h.session, false);
  const changed = { ...granted, hostKey: "cd".repeat(32) };
  answer = async () => changed;
  h.session.pairWith("135 790");
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(tried.at(-1), { hostKey: granted.hostKey, pairing: "135790" });
  assert.equal(h.session.hostKey, changed.hostKey);
});

test("从我的设备打开不在线的设备：带着凭证等它上线，不再拿控制码试一次（那样会算一次猜错）", async () => {
  const tried: any[] = [];
  const h = sessionHarness(async (_code, resume) => {
    tried.push(resume);
    throw { kind: "hostOffline" };
  });
  h.session.resume = [1, 2, 3];
  await h.session.open();
  assert.deepEqual(tried, [[1, 2, 3]]);
  assert.equal(h.session.state, "waiting");
});

test("凭证作废了（kicked）：还没连上过就用控制码直接连，连上过就不再自动重连", async () => {
  const tried: any[] = [];
  const h = sessionHarness(async (_code, resume) => {
    tried.push(resume);
    if (resume !== null) throw { kind: "kicked" };
    return granted;
  });
  h.session.resume = [1];
  await h.session.open();
  assert.deepEqual(tried, [[1], null]);
  assert.equal(h.session.sid, 7);
  assert.deepEqual(h.session.resume, [9]);

  // 连上过之后断了，重连时凭证已经作废（断线期间对方断开了所有控制端）：不自动用控制码连回去
  tried.length = 0;
  h.session.sid = null;
  await h.session.connect().catch((e: any) => h.session.scheduleRetry(e));
  assert.deepEqual(tried, [[9]]);
  assert.equal(h.session.state, "closed");
  assert.equal(h.session.closedReason.kind, "kicked");
  assert.equal(h.session.resume, null, "之后手动重连是普通的连接请求");
});

test("光标形状按槽位缓存：只带槽位的包换成缓存里的形状，新的会话清空", () => {
  const h = sessionHarness();
  const s = h.session;
  Object.assign(s, { input: { reset() {}, setRemoteCursorHidden() {} }, applyCursor() {} });
  const header = (flags: number, slot: number, w = 0) => {
    const b = new Uint8Array(media.HEADER_LEN + w * w * 4);
    b[0] = media.CURSOR;
    b[1] = flags;
    b[2] = slot;
    b[3] = media.HEADER_LEN;
    const dv = new DataView(b.buffer);
    dv.setUint16(8, w, true);
    dv.setUint16(10, w, true);
    b.fill(slot, media.HEADER_LEN);
    return b;
  };
  const push = (b: Uint8Array) => s.onCursor(b);
  push(header(1 | 2, 3, 2));
  const three = s.cursorRaw;
  assert.equal(three.w, 2);
  push(header(1 | 2, 5, 1));
  assert.equal(s.cursorRaw.w, 1);
  push(header(1 | 4, 3));
  assert.equal(s.cursorRaw, three, "槽位 3 里的形状");
  assert.equal(three.rgba[0], 3);
  // 缓存里没有的槽位（不应该发生）：保持原样
  push(header(1 | 4, 9));
  assert.equal(s.cursorRaw, three);
  // 只改可见性
  push(header(0, 0));
  assert.equal(s.cursorRaw, three);
  assert.equal(s.cursorVisible, false);
  // 新的会话：槽位从头开始
  void s.start();
  assert.equal(s.cursorSlots.size, 0);
});

test("光标画在画面里（对方拖动、缩放窗口）：默认照样显示本地光标，设置里关了就不显示；鼠标照常用绝对坐标", () => {
  const h = sessionHarness();
  const s = h.session;
  h.store.localCursor = true;
  const style: any = {};
  const hidden: boolean[] = [];
  Object.assign(s, { screen: { style }, input: { relative: false, setRemoteCursorHidden(h: boolean) { hidden.push(h); } } });
  const push = (flags: number) => {
    const b = new Uint8Array(media.HEADER_LEN);
    b[0] = media.CURSOR;
    b[1] = flags;
    b[3] = media.HEADER_LEN;
    s.onCursor(b);
  };
  push(1);
  assert.equal(style.cursor, "default", "还没有形状：普通的指针");
  push(1 | 8);
  assert.equal(style.cursor, "default", "默认照样显示本机的光标");
  h.store.localCursor = false;
  s.refreshCursor();
  assert.equal(style.cursor, "none", "关掉之后马上不显示");
  push(1);
  assert.equal(style.cursor, "default", "画面里没有光标了：照常显示");
  push(1 | 8);
  assert.equal(style.cursor, "none");
  assert.deepEqual(hidden, [false, false, false, false], "一直没有改发相对移动");
});

test("手柄：对方说了能不能接、正在查看并可以操作时才交给这个会话；能接时发，接不了时按下按钮说一声为什么；震动交给手柄", () => {
  const h = sessionHarness();
  const s = h.session;
  const sent: any[] = [];
  Object.assign(s, {
    sid: 7, foreground: false, interactive: false, gamepadState: null, gamepadDetail: null, gamepadEnabled: true,
    gamepadClaimed: false, gamepadTold: false, notice: null, hostPlatform: "windows",
    input: { enqueue: (events: any[], urgent: boolean) => sent.push([plain(events), urgent]), releaseAll() {}, interactive: false },
    layout() {},
  });
  const hub = () => h.calls.filter((c) => Array.isArray(c) && ["claim", "release", "resync"].includes(c[0])).map((c) => c[0]);
  const press = [{ type: "gamepad", pad: 0, buttons: 0x1000 }];

  // 对方还没说（手机、版本旧的不会说）：就算在前台也不要手柄
  s.setForeground(true);
  s.setInteractive(true);
  assert.deepEqual(hub(), []);
  // 对方缺驱动：交给这个会话（按下按钮时要说一声），但不发
  s.onEvent({ type: "gamepad", state: "noDriver", detail: null });
  assert.deepEqual(hub(), ["claim"]);
  s.gamepadInput([{ type: "gamepad", pad: 0, leftX: 900 }], false);
  assert.equal(s.notice, null, "只动了摇杆：不说");
  s.gamepadInput(press, true);
  assert.deepEqual(plain(s.notice), { kind: "gamepadUnavailable", state: "noDriver", platform: "windows", detail: null });
  s.notice = null;
  s.gamepadInput(press, true);
  assert.equal(s.notice, null, "一次连接只说一次");
  assert.deepEqual(sent, []);
  // 对方装好了驱动：重发手柄现在的样子，之后照常发（按钮马上发）
  s.onEvent({ type: "gamepad", state: "ready", detail: null });
  assert.deepEqual(hub(), ["claim", "resync"]);
  s.gamepadInput(press, true);
  assert.deepEqual(sent, [[press, true]]);
  // 插不上：照样发（对方在用到时重试）
  s.onEvent({ type: "gamepad", state: "failed", detail: "timeout" });
  s.gamepadInput(press, true);
  assert.equal(sent.length, 2);
  // 震动交给手柄
  s.onEvent({ type: "rumble", pad: 1, large: 200, small: 10 });
  assert.deepEqual(h.calls.at(-1), ["rumble", 1, 200, 10]);
  // 关掉开关：对方拔掉所有手柄，之后不发；打开时重发现在的样子
  s.setGamepadEnabled(false);
  assert.deepEqual(sent.at(-1), [[0, 1, 2, 3].map((pad) => ({ type: "gamepadRemoved", pad })), true]);
  s.gamepadInput(press, true);
  assert.equal(sent.length, 3);
  s.setGamepadEnabled(true);
  assert.deepEqual(hub(), ["claim", "resync", "resync"]);
  // 切走、断开：不再交给它
  s.setInteractive(false);
  assert.deepEqual(hub(), ["claim", "resync", "resync", "release"]);
  s.setInteractive(true);
  s.sid = null;
  s.syncGamepads();
  assert.deepEqual(hub(), ["claim", "resync", "resync", "release", "claim", "release"]);
});

test("麦克风：对方说了能接、开关打开、正在查看时才告诉对方打开；对方 ready 才采集；切走、断开、本机不允许时关掉", async () => {
  const h = sessionHarness();
  const s = h.session;
  const capture: string[] = [];
  let refuse: string | null = null;
  Object.assign(s, {
    sid: 7, foreground: true, micEnabled: false, micState: null, micDetail: null, micError: null,
    micOn: false, micCapturing: false,
    mic: {
      start: async () => {
        capture.push("start");
        if (refuse) throw refuse;
      },
      stop: () => capture.push("stop"),
    },
  });
  delete s.syncMic;
  const mics = () => h.calls.filter((c) => Array.isArray(c) && c[0] === "mic").map((c) => c[2]);
  const settle = () => new Promise((r) => setTimeout(r, 0));

  // 对方还没说（版本旧的对方不会说）：开关打开也不发
  s.setMicEnabled(true);
  assert.deepEqual(mics(), []);
  // 对方最初没有驱动，后来装上了：准备设备期间不采集，也不重复发送打开请求
  s.onEvent({ type: "mic", state: "noDriver", detail: "usbip-win2 is not installed" });
  assert.equal(s.micDetail, "usbip-win2 is not installed");
  s.onEvent({ type: "mic", state: "preparing", detail: null });
  // 旧版本的 Windows 被控端（Steam Streaming Microphone）也一样
  s.onEvent({ type: "mic", state: "steamMissing", detail: null });
  s.onEvent({ type: "mic", state: "noDevice", detail: null });
  s.onEvent({ type: "mic", state: "setupFailed", detail: "restart required" });
  assert.equal(s.micDetail, "restart required");
  assert.deepEqual(mics(), [true]);
  assert.deepEqual(capture, []);
  // 设备有了：开始采集，不用再告诉对方
  s.onEvent({ type: "mic", state: "ready", detail: null });
  assert.deepEqual(capture, ["start"]);
  assert.equal(s.micLive, true);
  assert.deepEqual(mics(), [true]);
  // 对方打不开了：停止采集，对方还开着（它在重试）
  s.onEvent({ type: "mic", state: "failed", detail: "0x8889000A" });
  assert.deepEqual(capture, ["start", "stop"]);
  assert.equal(s.micDetail, "0x8889000A");
  s.onEvent({ type: "mic", state: "ready", detail: null });
  // 切到别的标签：对方放开设备，切回来再打开
  s.setForeground(false);
  assert.deepEqual(mics(), [true, false]);
  assert.deepEqual(capture, ["start", "stop", "start", "stop"]);
  s.setForeground(true);
  assert.deepEqual(mics(), [true, false, true]);
  // 本机不允许用麦克风：开关关掉、告诉对方，原因留着；再打开时清掉
  s.setMicEnabled(false);
  refuse = "denied";
  s.setMicEnabled(true);
  await settle();
  assert.equal(s.micError, "denied");
  assert.equal(s.micEnabled, false);
  assert.equal(s.micLive, false);
  assert.deepEqual(mics(), [true, false, true, false, true, false]);
  refuse = null;
  s.setMicEnabled(true);
  assert.equal(s.micError, null);
  assert.equal(s.micLive, true);
  // 会话断了：停止采集，不用告诉（对方已经不在了）；对方不支持时什么也不发
  const sent = mics().length;
  s.sid = null;
  s.syncMic();
  assert.equal(capture.at(-1), "stop");
  assert.equal(mics().length, sent);
  s.sid = 8;
  s.micState = "unsupported";
  s.syncMic();
  assert.equal(mics().length, sent);
});

test("无线扩展屏：不能覆盖防窥或把对方自动切换的画面又切回主屏；重连等对方说能用再申请", async () => {
  const h = sessionHarness();
  const s = h.session;
  Object.assign(s, { releaseAll() {} });
  const sent = () => h.calls.filter((c) => c[0] === "extend");
  const first = s.start();
  h.resolve();
  await first;
  s.setExtension(true);
  h.event({ type: "extension", state: "privacy" });
  s.setExtension(true);
  assert.deepEqual(sent(), []);
  h.event({ type: "extension", state: "off" });
  s.setExtension(true);
  assert.deepEqual(sent(), [["extend", 7, true]]);
  assert.equal(s.extensionState, "starting");
  const displays = [
    { index: 0, name: "Main", width: 1920, height: 1080, primary: true },
    { index: 1, name: "Virtual", width: 1920, height: 1080, primary: false },
  ];
  s.wantName = "Main";
  h.event({ type: "displays", displays, current: 1, shown: [1] });
  h.event({ type: "extension", state: "on" });
  s.updateView(true);
  assert.equal(s.currentDisplay, 1);
  assert.equal(s.cursorFor(s.input), "none");
  assert.equal(h.calls.some((c) => c[0] === "view"), false);
  s.sid = null;
  const reconnect = s.start();
  h.event({ type: "extension", state: "off" });
  assert.equal(sent().length, 1);
  h.resolve();
  await reconnect;
  assert.equal(sent().length, 2);
  h.event({ type: "extension", state: "on" });
  s.setExtension(false);
  assert.deepEqual(sent().at(-1), ["extend", 7, false]);
  h.event({ type: "extension", state: "off" });
  assert.equal(s.extensionActive, false);
  assert.deepEqual(h.calls.filter((c) => c[0] === "view").at(-1)[2], [{ display: 0, maxShort: 0 }]);
});

test("防窥模式：对方说了状态才能开；打开时先显示正在打开；开着时重连在连接选项里带上；对方说没能打开就关掉", async () => {
  let opts: any;
  const h = sessionHarness(async (_code, _resume, o) => {
    opts = o;
    return granted;
  });
  const s = h.session;
  Object.assign(s, { privacyWanted: false, privacyState: null, privacyDetail: null });
  await s.start();
  assert.equal(opts.privacy, false);
  const sent = () => h.calls.filter((c) => Array.isArray(c) && c[0] === "privacy");

  // 对方还没说（不是 Windows、版本旧）：不发
  s.setPrivacy(true);
  assert.deepEqual(sent(), []);
  h.event({ type: "privacy", state: "off", detail: null });
  assert.equal(s.privacyWanted, false);

  s.setPrivacy(true);
  assert.deepEqual(sent(), [["privacy", 7, true]]);
  assert.equal(s.privacyState, "starting");
  h.event({ type: "privacy", state: "on", detail: null });
  assert.equal(s.privacyWanted, true);

  // 断线重连：在握手里就告诉对方接着开着，状态等对方重新说
  await s.start();
  assert.equal(opts.privacy, true);
  assert.equal(s.privacyState, null);
  assert.equal(sent().length, 1, "重连不另外发命令");

  // 对方没能打开（已经恢复原样）：关掉，下次重连不再要
  h.event({ type: "privacy", state: "failed", detail: "the virtual display didn't show up" });
  assert.equal(s.privacyWanted, false);
  assert.equal(s.privacyDetail, "the virtual display didn't show up");
  await s.start();
  assert.equal(opts.privacy, false);
});

test("stale completion cannot finish a newer attempt", () => {
  const attempt = new ConnectionAttempt();
  const old = attempt.begin();
  attempt.invalidate();
  const current = attempt.begin();
  attempt.finish(old);
  assert.equal(attempt.accepts(old), false);
  assert.equal(attempt.accepts(current), true);
  assert.equal(attempt.attempting, true);
  attempt.finish(current);
  assert.equal(attempt.attempting, false);
});

test("对方 Mac 走 Wi-Fi 的提示：不盖住别的提示，撤下时只撤自己，关掉过就不再提示", () => {
  const h = sessionHarness();
  const s = h.session;
  const awdl = (active: boolean) => s.onEvent({ type: "notice", notice: { kind: "awdl", active } });
  s.notice = null;
  awdl(true);
  assert.equal(s.notice?.kind, "awdl");
  // 对方插上了网线 / 暂停了 AWDL
  awdl(false);
  assert.equal(s.notice, null);
  // 正显示着别的提示：不盖住它，撤下时也不动它
  s.onEvent({ type: "notice", notice: { kind: "missingPermissions", screen: false, input: true } });
  awdl(true);
  assert.equal(s.notice?.kind, "missingPermissions");
  awdl(false);
  assert.equal(s.notice?.kind, "missingPermissions");
  s.dismissNotice();
  // 关掉了它：这个标签页里不再提示（重连之后对方会再说一遍）
  awdl(true);
  assert.equal(s.notice?.kind, "awdl");
  s.dismissNotice();
  awdl(false);
  awdl(true);
  assert.equal(s.notice, null);
  // 别的提示照常显示
  s.onEvent({ type: "notice", notice: { kind: "noDisplays" } });
  assert.equal(s.notice?.kind, "noDisplays");
});

test("对方电脑被标记成 Windows To Go 的提示：不盖住别的提示，关掉过就不再提示，和 Wi-Fi 的提示各管各的", () => {
  const h = sessionHarness();
  const s = h.session;
  const wtg = () => s.onEvent({ type: "notice", notice: { kind: "windowsToGo" } });
  s.notice = null;
  wtg();
  assert.equal(s.notice?.kind, "windowsToGo");
  s.dismissNotice();
  // 关掉了：重连时对方再说一遍也不再提示
  wtg();
  assert.equal(s.notice, null);
  // 关掉它不影响 Wi-Fi 的提示
  s.onEvent({ type: "notice", notice: { kind: "awdl", active: true } });
  assert.equal(s.notice?.kind, "awdl");
  // 正显示着别的提示：不盖住它
  const other = sessionHarness().session;
  other.onEvent({ type: "notice", notice: { kind: "noDisplays" } });
  other.onEvent({ type: "notice", notice: { kind: "windowsToGo" } });
  assert.equal(other.notice?.kind, "noDisplays");
});
