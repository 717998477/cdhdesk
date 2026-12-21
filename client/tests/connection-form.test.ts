import assert from "node:assert/strict";
import test from "node:test";
import { codeDigits, extensionResolution, pasteCodes, requestsPairing, resolutionPresets, validControlCode, validPairing } from "../src/lib/connection-form.ts";

test("扩展屏预设按本机长短边生成、成对排列，过滤无效尺寸及正方形重复项", () => {
  const portrait = { width: 1080, height: 2400 };
  const wide = { width: 2400, height: 1080 };
  const presets = resolutionPresets(portrait);
  assert.deepEqual(presets, resolutionPresets(wide));
  assert.deepEqual(presets.slice(0, 2), [wide, portrait]);
  assert.equal(presets.length, 8);
  for (const { width, height } of presets) {
    assert.equal(Math.max(width, height) * 9, Math.min(width, height) * 20);
  }
  assert.deepEqual(resolutionPresets({ width: 400, height: 400 }), [{ width: 400, height: 400 }]);
  assert.deepEqual(resolutionPresets({ width: 0, height: 0 }), []);
  assert.deepEqual(resolutionPresets({ width: 1179, height: 2556 })[1], { width: 1179, height: 2556 });
  const local = { local: true, width: "720", height: "1600" };
  assert.deepEqual(extensionResolution({ ...local, landscape: true }, portrait), wide);
  assert.deepEqual(extensionResolution({ ...local, landscape: false }, wide), portrait);
  const custom = { ...local, local: false };
  assert.deepEqual(extensionResolution(custom, wide), { width: 720, height: 1600 });
  assert.deepEqual(extensionResolution({ ...custom, followCustom: true }, wide), { width: 1600, height: 720 });
});

test("扩展屏使用本机实际像素或自定义尺寸，支持竖屏，拒绝无效和超大尺寸", () => {
  const custom = (width: string, height: string) => extensionResolution({ local: false, width, height });
  assert.deepEqual(custom("1080", "1920"), { width: 1080, height: 1920 });
  for (const width of ["", "0", "319", "8193", "1e3", "1234.5", "-900"]) {
    assert.equal(custom(width, "1080"), null);
  }
  assert.equal(custom("8192", "4321"), null);
  assert.equal(custom("1920", "0"), null);
  const screen = { width: 1440, height: 900 };
  Object.assign(globalThis, { screen, devicePixelRatio: 2 });
  try {
    assert.deepEqual(extensionResolution({ local: true, width: "", height: "" }), { width: 2880, height: 1800 });
    Object.assign(screen, { orientation: { type: "portrait-primary" } });
    assert.deepEqual(extensionResolution({ local: true, width: "", height: "" }), { width: 1800, height: 2880 });
  } finally {
    Reflect.deleteProperty(globalThis, "screen");
    Reflect.deleteProperty(globalThis, "devicePixelRatio");
  }
});

test("控制码和配对码都是 6 位 0-9/A-Z，允许首位为 0", () => {
  assert.equal(codeDigits("１２３ ４５６"), "123456");
  assert.equal(codeDigits("abc-def"), "ABCDEF");
  assert.equal(validControlCode("123456"), true);
  assert.equal(validControlCode("001234"), true);
  assert.equal(validControlCode("ABCDEF"), true);
  assert.equal(validPairing("001234"), true);
  assert.equal(validPairing("ABCDEF"), true);
  for (const code of ["", "12345", "1234567", "abcdef", "ABC_EF"]) {
    assert.equal(validControlCode(code), false);
    assert.equal(validPairing(code), false);
  }
});

test("粘贴控制码和配对码；换目标时不沿用旧配对码", () => {
  assert.deepEqual(pasteCodes("123 456\n001 234", "789123", 2, 4), { code: "123456", pairing: "001234" });
  assert.deepEqual(pasteCodes("４５６ ７８９", "123456", 4, 4), { code: "456789", pairing: "" });
  assert.deepEqual(pasteCodes("89", "123456", 1, 3), { code: "189456", pairing: "" });
  assert.deepEqual(pasteCodes("34", "12", 2, 2), { code: "1234", pairing: "" });
  for (const text of ["", "***", "1234567", "1234567890123"]) {
    assert.equal(pasteCodes(text, "123456", 0, 6), null);
  }
});

test("仅配对相关的提示显示配对码输入框", () => {
  for (const kind of ["pairingRequired", "pairingFailed", "pairingUnavailable", "hostKeyChanged"]) {
    assert.equal(requestsPairing(kind), true);
  }
  assert.equal(requestsPairing("hostOffline"), false);
  assert.equal(requestsPairing(), false);
});
