// 手机远程终端的按键换成的字节（mobile-terminal/keys.js，Android 和 iOS 的终端页面共用）：和 xterm.js 自己处理键盘时发的一样
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

type Mods = { ctrl?: boolean; alt?: boolean; shift?: boolean };
type Keys = {
  key(name: string, mods?: Mods, appCursor?: boolean): string | null;
  text(s: string, mods?: Mods): string;
};

// 页面里的普通脚本（不是模块）：照页面那样运行，从全局拿
function load(): Keys {
  const ctx: { globalThis?: unknown; AirhandKeys?: Keys } = {};
  ctx.globalThis = ctx;
  runInNewContext(readFileSync(new URL("../mobile-terminal/keys.js", import.meta.url), "utf8"), ctx);
  return ctx.AirhandKeys!;
}

const keys = load();

function loadTerminal(android = true) {
  const active = { type: "normal", baseY: 4, viewportY: 4 };
  const messages: unknown[] = [];
  const scroll: Array<() => void> = [];
  const events: string[] = [];
  const writes: string[] = [];
  let cursorBlink = false;
  const noop = () => {};
  class Terminal {
    constructor(options: { cursorBlink: boolean }) { cursorBlink = options.cursorBlink; }
    textarea = { setAttribute: noop, dispatchEvent: (e: Event) => events.push(e.type) };
    unicode = {};
    element = { querySelector: noop };
    buffer = { active, onBufferChange: noop };
    loadAddon = noop;
    open = noop;
    reset = noop;
    write = (s: string) => writes.push(s);
    onBell = noop;
    onCursorMove = noop;
    onResize = noop;
    onScroll = (fn: () => void) => scroll.push(fn);
    input: (s: string) => void = noop;
    onData = (fn: (s: string) => void) => { this.input = fn; };
    paste = (s: string) => this.input(`paste:${s}`);
  }
  type Bridge = { begin(id: number, offset: number): void; reset(): void; paste(s: string, enter?: boolean, id?: number): void };
  const window = {
    addEventListener: noop,
    AirhandAndroid: android ? { post: (s: string) => messages.push(JSON.parse(s)) } : undefined,
    airhand: undefined as Bridge | undefined,
  };
  runInNewContext(readFileSync(new URL("../mobile-terminal/terminal.js", import.meta.url), "utf8"), {
    Terminal, Unicode11Addon: { Unicode11Addon: class {} }, window, URLSearchParams, FocusEvent: Event,
    location: { search: "" }, document: { getElementById: () => ({ addEventListener: noop }) },
    setTimeout: noop, clearTimeout: noop,
  });
  return { active, messages, scroll, bridge: window.airhand!, cursorBlink, events, writes };
}

test("Android：不抢键盘焦点也启动闪烁光标，接回会话时保留远端的光标模式", () => {
  const { bridge, cursorBlink, events, writes } = loadTerminal();
  assert.equal(cursorBlink, true);
  assert.deepEqual(events, ["focus"]);
  bridge.begin(1, 0);
  bridge.begin(2, 42);
  assert.deepEqual(writes, []);
  bridge.reset();
  assert.deepEqual(writes, ["\x1b[?12;25h"]);

  const ios = loadTerminal(false);
  ios.bridge.reset();
  assert.equal(ios.cursorBlink, false);
  assert.deepEqual(ios.events, []);
  assert.deepEqual(ios.writes, []);
});

test("终端桥：滚动只报告边界；粘贴和执行区分，重连后丢弃过期输入", () => {
  const { active, scroll, messages, bridge } = loadTerminal();
  active.viewportY = 3;
  scroll.forEach((fn) => fn());
  active.viewportY = 2;
  scroll.forEach((fn) => fn());
  active.viewportY = 4;
  scroll.forEach((fn) => fn());
  bridge.begin(2, 0);
  bridge.paste("old", true, 1);
  bridge.paste("draft", false, 2);
  bridge.paste("run", true, 2);
  bridge.paste("legacy");
  assert.deepEqual(messages, [
    { t: "scroll", scrolled: true }, { t: "scroll", scrolled: false },
    { t: "data", d: "paste:draft", term: 2 },
    { t: "data", d: "paste:run", term: 2 }, { t: "data", d: "\r", term: 2 },
    { t: "data", d: "paste:legacy", term: 2 },
  ]);
});

test("方向键跟着应用光标键模式，带修饰键时是 CSI 1;m", () => {
  assert.equal(keys.key("ArrowUp"), "\x1b[A");
  assert.equal(keys.key("ArrowUp", {}, true), "\x1bOA");
  assert.equal(keys.key("ArrowLeft", { ctrl: true }), "\x1b[1;5D");
  assert.equal(keys.key("ArrowRight", { shift: true, alt: true }, true), "\x1b[1;4C");
  assert.equal(keys.key("Home"), "\x1b[H");
  assert.equal(keys.key("End", {}, true), "\x1bOF");
});

test("编辑键、翻页键、功能键", () => {
  assert.equal(keys.key("Delete"), "\x1b[3~");
  assert.equal(keys.key("PageUp", { ctrl: true }), "\x1b[5;5~");
  assert.equal(keys.key("F1"), "\x1bOP");
  assert.equal(keys.key("F4", { shift: true }), "\x1b[1;2S");
  assert.equal(keys.key("F5"), "\x1b[15~");
  assert.equal(keys.key("F12"), "\x1b[24~");
  assert.equal(keys.key("Nope"), null);
});

test("Esc、Tab、回车、退格", () => {
  assert.equal(keys.key("Escape"), "\x1b");
  assert.equal(keys.key("Tab"), "\t");
  // Shift + Tab：反向（claude code 用它切换模式）
  assert.equal(keys.key("Tab", { shift: true }), "\x1b[Z");
  assert.equal(keys.key("Enter"), "\r");
  assert.equal(keys.key("Enter", { alt: true }), "\x1b\r");
  assert.equal(keys.key("Backspace"), "\x7f");
  assert.equal(keys.key("Backspace", { ctrl: true }), "\b");
  assert.equal(keys.key("Backspace", { alt: true }), "\x1b\x7f");
});

test("打的字：换行变成回车，Ctrl 换成控制字符，Alt 前面加 ESC", () => {
  assert.equal(keys.text("ls -la\n"), "ls -la\r");
  assert.equal(keys.text("你好🙂"), "你好🙂");
  assert.equal(keys.text("c", { ctrl: true }), "\x03");
  assert.equal(keys.text("C", { ctrl: true }), "\x03");
  assert.equal(keys.text("[", { ctrl: true }), "\x1b");
  assert.equal(keys.text(" ", { ctrl: true }), "\x00");
  assert.equal(keys.text("?", { ctrl: true }), "\x7f");
  assert.equal(keys.text("b", { alt: true }), "\x1bb");
  assert.equal(keys.text("x", { ctrl: true, alt: true }), "\x1b\x18");
  // 没有控制字符的照原样
  assert.equal(keys.text("好", { ctrl: true }), "好");
  assert.equal(keys.text("A", { shift: true }), "A");
});
