import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { reportFirstPaint, watchVisibility, type VisibilityWindow } from "../src/lib/visibility.ts";

test("隐藏建窗等到有内容的首帧才显示，查询期间已经绘制的帧也要接收", async () => {
  const original = globalThis.PerformanceObserver;
  const events: string[] = [];
  const win = {
    async isVisible() { return false; },
    async emit(name: string) { events.push(name); },
  };
  let paint!: (name: string) => void;
  let disconnected = false;
  Object.assign(globalThis, { PerformanceObserver: class {
    static supportedEntryTypes = ["paint"];
    constructor(cb: (list: PerformanceObserverEntryList) => void) {
      paint = (name) => cb({ getEntriesByName: (key: string) => key === name ? [{}] : [] } as PerformanceObserverEntryList);
    }
    observe(options: PerformanceObserverInit) { assert.deepEqual(options, { type: "paint", buffered: true }); }
    disconnect() { disconnected = true; }
  } });
  try {
    const ready = reportFirstPaint(win);
    await setImmediate();
    paint("first-paint");
    await setImmediate();
    assert.deepEqual(events, []);
    paint("first-contentful-paint");
    await ready;
    assert.ok(disconnected);
    assert.deepEqual(events, ["console-painted"]);
  } finally {
    globalThis.PerformanceObserver = original;
  }
});

test("已显示的窗口不重复通知，缺少绘制计时时隐藏窗口也能打开", async () => {
  const events: string[] = [];
  const emit = async (name: string) => { events.push(name); };
  await reportFirstPaint({ isVisible: async () => true, emit });
  assert.deepEqual(events, []);
  await reportFirstPaint({ isVisible: async () => false, emit });
  assert.deepEqual(events, ["console-painted"]);
});

function page(hidden = false) {
  const doc = Object.assign(new EventTarget(), { hidden }) as Document & { hidden: boolean };
  return { doc, hide(value: boolean) {
    doc.hidden = value;
    doc.dispatchEvent(new Event("visibilitychange"));
  } };
}

test("网页和弹窗独立读取初值、隐藏和恢复，移除监听后不再通知", () => {
  const main = page(true);
  const popout = page();
  const values: boolean[] = [];
  const off = watchVisibility(main.doc, (v) => values.push(v));
  popout.hide(true);
  main.hide(true);
  main.hide(false);
  main.hide(true);
  off();
  main.hide(false);
  assert.deepEqual(values, [true, false, true]);
});

test("WebView 未发 visibilitychange 时仍能识别最小化；失焦和过期的查询不能暂停视频", async () => {
  const { doc, hide } = page();
  const values: boolean[] = [];
  const checks: ((value: boolean) => void)[] = [];
  let resize!: () => void, focus!: () => void;
  let removed = 0;
  const native: VisibilityWindow = {
    isMinimized: () => new Promise((resolve) => checks.push(resolve)),
    async onResized(cb) { resize = cb; return () => { removed++; }; },
    async onFocusChanged(cb) { focus = cb; return () => { removed++; }; },
  };
  const off = watchVisibility(doc, (v) => values.push(v), Promise.resolve(native));
  await setImmediate();
  checks.shift()!(false);
  focus();
  checks.shift()!(false);
  await setImmediate();
  assert.deepEqual(values, [false]);

  resize();
  checks.shift()!(true);
  await setImmediate();
  assert.deepEqual(values, [false, true]);
  hide(true);
  resize();
  checks.pop()!(false);
  checks.pop()!(true); // 还原之前发出的查询最后返回
  await setImmediate();
  assert.deepEqual(values, [false, true], "网页也恢复后才算可见");
  hide(false);
  assert.deepEqual(values, [false, true, false]);
  off();
  checks.shift()!(true);
  await setImmediate();
  assert.equal(removed, 2);
  assert.deepEqual(values, [false, true, false]);
});
