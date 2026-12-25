// "我的设备"的列表操作
import assert from "node:assert/strict";
import { test } from "node:test";
import type { SavedDevice } from "../src/lib/api.ts";
import {
  MAX_DEVICES,
  devicePlatform,
  deviceTitle,
  forgetDevice,
  matchDevice,
  patchDevice,
  relativeTime,
  remember,
  renameDevice,
  restoreDevice,
} from "../src/lib/devices.ts";

const q = { fps: 30, bitrateKbps: 4000, maxShort: 1080, adaptive: true, codec: "h264" as const };
const seen = (code: string, name = `PC-${code}`) => ({ server: "a:4433", code, name, os: "Windows 11", resume: [1, 2, 3], quality: q });

test("按设备上报的系统名称识别平台，兼容版本号、发行版名和空记录", () => {
  assert.equal(devicePlatform("macOS 15.3.1"), "mac");
  assert.equal(devicePlatform("Darwin 24.3"), "mac");
  assert.equal(devicePlatform("iOS 18"), "ios");
  assert.equal(devicePlatform("iPadOS 18.1"), "ios");
  assert.equal(devicePlatform("Microsoft Windows 11 Pro 24H2"), "windows");
  assert.equal(devicePlatform("Win32"), "windows");
  assert.equal(devicePlatform("Linux; Android 15"), "android");
  for (const os of ["linux", "Ubuntu 24.04.1 LTS", "Debian GNU/Linux 12", "Fedora 42", "统信 UOS"]) {
    assert.equal(devicePlatform(os), "linux");
  }
  assert.equal(devicePlatform(""), "unknown");
  assert.equal(devicePlatform("FreeBSD"), "unknown");
});

test("连上就记下，最近的在前面，再连一次只是更新", () => {
  let list: SavedDevice[] = [];
  list = remember(list, seen("482913"), 1000);
  list = remember(list, seen("731205"), 2000);
  assert.deepEqual(
    list.map((d) => d.code),
    ["731205", "482913"],
  );
  list = remember(list, { ...seen("482913", "DESIGN-WS"), resume: null, quality: null }, 3000);
  assert.equal(list.length, 2);
  assert.equal(list[0].code, "482913");
  assert.equal(list[0].name, "DESIGN-WS");
  assert.equal(list[0].lastUsed, 3000);
  // 这次没有的（凭证、画质）沿用上次的
  assert.deepEqual(list[0].resume, [1, 2, 3]);
  assert.deepEqual(list[0].quality, q);
});

test("鼠标模式按设备记住：连上时记下、换了就更新，这次没说就沿用上次的", () => {
  let list: SavedDevice[] = remember([], seen("482913"), 1);
  assert.equal(list[0].mouse, null, "auto by default");
  list = remember(list, { ...seen("482913"), mouse: "game" }, 2);
  assert.equal(list[0].mouse, "game");
  list = remember(list, seen("482913"), 3);
  assert.equal(list[0].mouse, "game");
  list = patchDevice(list, seen("482913"), { mouse: "desktop" });
  assert.equal(list[0].mouse, "desktop");
  // 没记下的设备不变
  assert.equal(patchDevice(list, seen("111111"), { mouse: "game" }), list);
});

test("Ctrl / Command 互换只记在选中的设备，重连保留，也能关掉", () => {
  let list = remember([], seen("482913"), 1);
  list = remember(list, seen("731205"), 2);
  list = patchDevice(list, seen("482913"), { swapCtrlCommand: true });
  list = remember(list, seen("482913"), 3);
  assert.deepEqual(list.map(d => [d.code, d.swapCtrlCommand]), [["482913", true], ["731205", false]]);
  assert.equal(remember(list, { ...seen("482913"), swapCtrlCommand: false }, 4)[0].swapCtrlCommand, false);
});

test("自动防窥按中转和设备保存，桌面和终端连接不覆盖，移除设备后清除", () => {
  const a = seen("482913");
  const b = { ...a, server: "b:4433" };
  const c = seen("731205");
  let list = remember(remember(remember([], a, 1), b, 2), c, 3);
  assert.ok(list.every((d) => !d.autoPrivacy));
  list = patchDevice(list, a, { autoPrivacy: true });
  list = remember(list, a, 4);
  list = remember(list, { ...a, quality: null }, 5);
  assert.deepEqual(list.map((d) => d.autoPrivacy), [true, false, false]);
  const removed = list[0];
  list = forgetDevice(list, a);
  assert.equal(remember(list, a, 6)[0].autoPrivacy, false);
  list = restoreDevice(list, removed);
  assert.equal(list[0].autoPrivacy, true);
  assert.equal(remember(patchDevice(list, a, { autoPrivacy: false }), a, 7)[0].autoPrivacy, false);
});

test("自动静音被控端按中转和设备保存，独立于防窥，重新连接不覆盖", () => {
  const a = seen("482913");
  const b = { ...a, server: "b:4433" };
  const c = seen("731205");
  let list = remember(remember(remember([], a, 1), b, 2), c, 3);
  assert.ok(list.every((d) => !d.autoHostMute));
  list = patchDevice(list, a, { autoHostMute: true });
  list = patchDevice(list, b, { autoPrivacy: true });
  list = remember(remember(list, a, 4), { ...a, quality: null }, 5);
  assert.deepEqual(list.map((d) => [d.autoHostMute, d.autoPrivacy]), [
    [true, false], [false, false], [false, true],
  ]);
  assert.equal(remember(forgetDevice(list, a), a, 6)[0].autoHostMute, false);
  assert.equal(remember(patchDevice(list, a, { autoHostMute: false }), a, 7)[0].autoHostMute, false);
});

test("本地显示方式和虚拟屏分别按服务器与控制码保存，终端连接不覆盖，恢复默认或移除后清空", () => {
  const a = seen("482913");
  const b = { ...a, server: "b:4433" };
  const c = seen("731205");
  let list = remember(remember(remember([], a, 1), b, 2), c, 3);
  const virtualDisplay = { width: 2560, height: 1440, scale: 150, follow: false };
  const virtualLayout = [{ settings: virtualDisplay, position: "above" as const }];
  list = patchDevice(list, a, { virtualDisplay, virtualLayout });
  list = patchDevice(list, a, { viewStyle: { mode: "native", percent: 75 } });
  list = patchDevice(list, b, { virtualDisplay: { ...virtualDisplay, scale: 125 } });
  list = remember(list, { ...a, quality: null }, 4);
  assert.deepEqual(list.map(d => [d.virtualDisplay?.scale, d.viewStyle]), [
    [150, { mode: "native", percent: 75 }], [undefined, null], [125, null],
  ]);
  list = remember(patchDevice(list, a, { virtualDisplay: null }), a, 5);
  assert.equal(list[0].virtualDisplay, null);
  assert.deepEqual(list[0].virtualLayout, virtualLayout);
  assert.equal(list[2].virtualLayout, undefined);
  assert.equal(list[0].viewStyle?.mode, "native");
  list = remember(forgetDevice(list, a), a, 6);
  assert.equal(list[0].viewStyle, null);
  assert.equal(list[2].virtualDisplay?.scale, 125);
});

test("自己起的名字：重连后保留；改回对方的名字或清空就是不另起名字", () => {
  let list = remember([], seen("482913"), 1);
  list = renameDevice(list, list[0], "  书房  ");
  assert.equal(list[0].alias, "书房");
  assert.equal(deviceTitle(list[0]), "书房");
  list = remember(list, seen("482913", "NEW-NAME"), 2);
  assert.equal(list[0].alias, "书房");
  assert.equal(list[0].name, "NEW-NAME");
  assert.equal(renameDevice(list, list[0], "NEW-NAME")[0].alias, null);
  assert.equal(renameDevice(list, list[0], " ")[0].alias, null);
  // 没有名字时显示控制码
  assert.equal(deviceTitle({ ...list[0], alias: null, name: "" }), "482 913");
});

test("移除后撤销：回到原来的位置", () => {
  let list: SavedDevice[] = [];
  for (const [i, c] of ["111111", "222222", "333333"].entries()) list = remember(list, seen(c), i);
  const removed = list[1];
  list = forgetDevice(list, removed);
  assert.deepEqual(
    list.map((d) => d.code),
    ["333333", "111111"],
  );
  list = restoreDevice(list, removed);
  assert.deepEqual(
    list.map((d) => d.code),
    ["333333", "222222", "111111"],
  );
});

test(`最多 ${MAX_DEVICES} 台，最久没用的先去掉`, () => {
  let list: SavedDevice[] = [];
  for (let i = 0; i < MAX_DEVICES + 5; i++) list = remember(list, seen(String(100000 + i)), i);
  assert.equal(list.length, MAX_DEVICES);
  assert.equal(list[0].code, String(100000 + MAX_DEVICES + 4));
  assert.ok(!list.some((d) => d.code === "100000"));
});

test("搜索名字或控制码", () => {
  const d = renameDevice(remember([], seen("482913", "DESIGN-WS"), 1), seen("482913"), "书房")[0];
  assert.ok(matchDevice(d, "书"));
  assert.ok(matchDevice(d, "design"));
  assert.ok(matchDevice(d, "482 9"));
  assert.ok(matchDevice(d, "  "));
  assert.ok(!matchDevice(d, "999"));
  assert.ok(!matchDevice(d, "mac"));
});

test("不同中转服务器上的相同控制码不共享凭证、别名、画质或删除操作", () => {
  const a = { ...seen("482913"), hostKey: "aa".repeat(32) };
  const b = { ...seen("482913"), server: "b:4433", resume: null, quality: null };
  let list = renameDevice(remember([], a, 1), a, "A");
  list = remember(list, b, 2);
  assert.equal(list.length, 2);
  assert.deepEqual([list[0].alias, list[0].hostKey, list[0].resume, list[0].quality], [null, null, null, null]);
  list = patchDevice(renameDevice(list, b, "B"), b, { mouse: "game" });
  assert.equal(list[1].mouse, null);
  const remaining = forgetDevice(list, b);
  assert.equal(remaining[0].alias, "A");
  assert.equal(remaining[0].hostKey, a.hostKey);
  assert.deepEqual(restoreDevice(remaining, list[0]), list);
});

test("多久以前", () => {
  const now = Date.UTC(2026, 10, 8, 12);
  assert.equal(relativeTime(now - 5_000, now, "en"), "now");
  assert.equal(relativeTime(now - 5 * 60_000, now, "en"), "5 minutes ago");
  assert.equal(relativeTime(now - 26 * 3600_000, now, "en"), "yesterday");
  assert.equal(relativeTime(now - 3 * 86400_000, now, "zh-CN"), "3天前");
  assert.equal(relativeTime(0, now, "en"), "");
});
