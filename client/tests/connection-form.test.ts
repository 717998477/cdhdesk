import assert from "node:assert/strict";
import test from "node:test";
import { codeDigits, pasteCodes, requestsPairing, validControlCode, validPairing } from "../src/lib/connection-form.ts";

test("控制码首位不能为 0，配对码保留前导零", () => {
  assert.equal(codeDigits("１２３ ４５６"), "123456");
  assert.equal(validControlCode("123456"), true);
  assert.equal(validControlCode("001234"), false);
  assert.equal(validPairing("001234"), true);
  for (const code of ["", "12345", "1234567", "abcdef"]) {
    assert.equal(validControlCode(code), false);
    assert.equal(validPairing(code), false);
  }
});

test("粘贴控制码和配对码；换目标时不沿用旧配对码", () => {
  assert.deepEqual(pasteCodes("123 456\n001 234", "789123", 2, 4), { code: "123456", pairing: "001234" });
  assert.deepEqual(pasteCodes("４５６ ７８９", "123456", 4, 4), { code: "456789", pairing: "" });
  assert.deepEqual(pasteCodes("89", "123456", 1, 3), { code: "189456", pairing: "" });
  assert.deepEqual(pasteCodes("34", "12", 2, 2), { code: "1234", pairing: "" });
  for (const text of ["", "abc", "1234567", "1234567890123"]) {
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
