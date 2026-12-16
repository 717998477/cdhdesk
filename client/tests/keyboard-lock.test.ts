import assert from "node:assert/strict";
import { test } from "node:test";
import { RemoteInput } from "../src/lib/input.ts";
import { pageFullscreen, type ShortcutStatus } from "../src/lib/keyboard-lock.ts";

const settle = () => new Promise<void>((resolve) => setImmediate(resolve));

/** 一个窗口。网页全屏和键盘锁都可以延迟返回，模拟等待授权期间切换窗口或会话。 */
function fixture() {
  const calls: string[] = [];
  const status: ShortcutStatus[] = [];
  const keyboard = {
    lock: async () => { calls.push("lock"); },
    unlock: () => { calls.push("unlock"); },
  };
  const win = Object.assign(new EventTarget(), { navigator: { keyboard }, focused: true });
  const doc: any = Object.assign(new EventTarget(), {
    defaultView: win, hasFocus: () => win.focused, hidden: false,
    fullscreenElement: null, activeElement: null,
    documentElement: {
      requestFullscreen: async () => {
        calls.push("enter");
        doc.fullscreenElement = doc.documentElement;
        doc.dispatchEvent(new Event("fullscreenchange"));
      },
    },
    exitFullscreen: async () => {
      calls.push("exit");
      doc.fullscreenElement = null;
      doc.dispatchEvent(new Event("fullscreenchange"));
    },
  });
  const screen: any = Object.assign(new EventTarget(), {
    ownerDocument: doc,
    contains: (el: unknown) => el === screen,
    focus() {
      doc.activeElement = screen;
      screen.dispatchEvent(new Event("focusin"));
    },
    blur() {
      doc.activeElement = null;
      screen.dispatchEvent(new Event("blur"));
      screen.dispatchEvent(new Event("focusout"));
    },
    setPointerCapture() {},
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 100, height: 100 }),
  });
  const fire = (type: string, data: object) => screen.dispatchEvent(Object.assign(new Event(type), data));
  const click = () => {
    screen.focus();
    fire("pointerdown", { pointerType: "mouse", buttons: 1, clientX: 25, clientY: 10 });
    fire("pointerup", { pointerType: "mouse", buttons: 0, clientX: 25, clientY: 10 });
  };
  const page = pageFullscreen(doc);
  const bind = (mode: "focus" | "fullscreen" | "local") => page.bind(screen, mode, (s) => status.push(s));
  return { doc, win, screen, page, calls, status, keyboard, bind, click, fire };
}

test("默认只在全屏锁定；全屏切换到仅观看、未连接或不接管的会话时马上放开", async () => {
  const { page, screen, calls, bind, click } = fixture();
  const unbind = bind("fullscreen");
  click();
  assert.deepEqual(calls, []);
  await page.setImmersive(true);
  assert.deepEqual(calls, ["enter", "lock"]);
  unbind();
  click(); // 仅观看、等待连接的画面没有绑定
  const local = bind("local");
  click();
  local();
  assert.deepEqual(calls, ["enter", "lock", "unlock"]);
  const next = bind("fullscreen");
  screen.blur();
  screen.focus();
  await page.setImmersive(false);
  next();
  assert.deepEqual(calls.slice(3), ["lock", "unlock", "lock", "unlock", "exit"]);
});

test("窗口模式只有点击才进入网页全屏；焦点归菜单或其他窗口时解除，再聚焦不重复进入", async () => {
  const { page, doc, win, screen, calls, bind, click } = fixture();
  const off = bind("focus");
  screen.focus();
  assert.deepEqual(calls, []);
  click();
  click();
  await settle();
  assert.equal(page.windowedLocked, true);
  screen.blur();
  screen.focus();
  win.focused = false;
  win.dispatchEvent(new Event("blur"));
  click(); // 后台窗口不能抢键
  assert.equal(page.windowedLocked, false);
  win.focused = true;
  win.dispatchEvent(new Event("focus"));
  doc.hidden = true;
  doc.dispatchEvent(new Event("visibilitychange"));
  assert.deepEqual(calls, ["enter", "lock", "unlock", "lock", "unlock", "lock", "unlock"]);
  off();
  assert.equal(calls.at(-1), "exit");
});

test("独立窗口的锁互不干扰；从窗口进入真正全屏不重复请求，解绑不退出真正全屏", async () => {
  const a = fixture(), b = fixture();
  const stopA = a.bind("focus");
  a.click();
  await a.page.setImmersive(true);
  a.screen.blur();
  const stopB = b.bind("focus");
  b.click();
  await settle();
  stopA();
  assert.deepEqual(a.calls, ["enter", "lock", "unlock"]);
  assert.equal(b.page.windowedLocked, true);
  await a.page.setImmersive(false);
  assert.deepEqual(b.calls, ["enter", "lock"]);
  stopB();
  assert.deepEqual(b.calls, ["enter", "lock", "unlock", "exit"]);
});

test("请求网页全屏时会话关闭，晚到的全屏不能锁住新标签", async () => {
  const { bind, doc, click, calls } = fixture();
  const entered = Promise.withResolvers<void>();
  const enter = doc.documentElement.requestFullscreen;
  doc.documentElement.requestFullscreen = () => entered.promise.then(enter);
  const off = bind("focus");
  click();
  off();
  bind("fullscreen");
  click();
  entered.resolve();
  await settle();
  assert.deepEqual(calls, ["enter", "exit"]);
});

test("全屏切换标签时，旧画面晚到的清理不能释放当前画面的锁", async () => {
  const { screen, page, calls, bind } = fixture();
  screen.focus();
  const old = bind("fullscreen");
  await page.setImmersive(true);
  const current = bind("fullscreen");
  old();
  assert.deepEqual(calls, ["enter", "lock", "unlock", "lock"]);
  current();
  assert.equal(calls.at(-1), "unlock");
});

test("系统退出网页全屏后不自行重锁，下一次触摸抬起才重新申请", async () => {
  const { page, calls, doc, screen, bind, click, fire } = fixture();
  bind("focus");
  click();
  await settle();
  await doc.exitFullscreen();
  screen.focus();
  fire("pointerdown", { pointerType: "touch" });
  assert.deepEqual(calls, ["enter", "lock", "exit", "unlock"]);
  fire("pointerup", { pointerType: "touch" });
  await settle();
  assert.equal(page.windowedLocked, true);
});

test("锁定尚未完成时失焦，旧结果不能覆盖重新聚焦后的锁", async () => {
  const { bind, click, keyboard, screen, page, status, calls } = fixture();
  const pending = Promise.withResolvers<void>();
  const lock = keyboard.lock;
  keyboard.lock = () => { calls.push("pending"); return pending.promise; };
  bind("focus");
  click();
  await settle();
  screen.blur();
  keyboard.lock = lock;
  screen.focus();
  pending.reject(new Error("cancelled"));
  await settle();
  assert.deepEqual(calls, ["enter", "pending", "unlock", "lock"]);
  assert.equal(page.windowedLocked, true);
  assert.equal(status.at(-1), "locked");
});

test("不支持或拒绝授权不占用键盘，失败后可以重试", async () => {
  const { bind, click, keyboard, doc, calls, page, status } = fixture();
  bind("focus");
  const enter = doc.documentElement.requestFullscreen;
  doc.documentElement.requestFullscreen = undefined;
  click();
  assert.equal(status.at(-1), "failed");
  doc.documentElement.requestFullscreen = async () => { throw new Error("denied"); };
  click();
  await settle();
  assert.deepEqual(calls, []);
  assert.equal(status.at(-1), "failed");
  doc.documentElement.requestFullscreen = enter;
  const lock = keyboard.lock;
  keyboard.lock = async () => { throw new Error("denied"); };
  click();
  await settle();
  assert.equal(status.at(-1), "failed");
  assert.equal(doc.fullscreenElement, null);
  keyboard.lock = lock;
  click();
  await settle();
  assert.equal(page.windowedLocked, true);
});

test("窗口模式沿用 RemoteInput：组合键按顺序发送，窗口失焦释放，长按 Esc 退锁，点击恢复", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { bind, click, page, screen, win, fire } = fixture();
  const sent: string[] = [];
  const input = new RemoteInput(screen, () => true, (events) => {
    for (const e of events) {
      if (e.type === "key") sent.push(e.code + (e.down ? "+" : "-"));
      if (e.type === "releaseAll") sent.push("release");
    }
  });
  input.interactive = true;
  bind("focus");
  click();
  await settle();
  for (const [type, code] of [["keydown", "MetaLeft"], ["keydown", "KeyR"], ["keyup", "KeyR"], ["keyup", "MetaLeft"],
    ["keydown", "AltLeft"], ["keydown", "Tab"], ["keyup", "Tab"]]) fire(type, { code });
  win.dispatchEvent(new Event("blur"));
  await settle();
  assert.deepEqual(sent.splice(0), ["MetaLeft+", "KeyR+", "KeyR-", "MetaLeft-", "AltLeft+", "Tab+", "Tab-", "release"]);
  win.dispatchEvent(new Event("focus"));
  await settle();
  fire("keydown", { code: "Escape" });
  fire("keyup", { code: "Escape" });
  t.mock.timers.tick(1100);
  assert.equal(page.windowedLocked, true);
  fire("keydown", { code: "Escape" });
  t.mock.timers.tick(1000);
  await settle();
  assert.equal(page.windowedLocked, false);
  assert.deepEqual(sent, ["Escape+", "Escape-", "Escape+", "release"]);
  screen.focus();
  await settle();
  assert.equal(page.windowedLocked, false);
  click();
  await settle();
  assert.equal(page.windowedLocked, true);
  input.dispose();
});
