// 主页上的设备编号、配对码都是 6 位码表字符（0-9 + A-Z，每个字符独立，见 lib/code.ts）。
import { codeChars } from "./code";

/** 输入框里只留码表字符（数字、字母一样用，大小写不敏感） */
export const codeDigits = (text: string) => codeChars(text.normalize("NFKC"));
export const validControlCode = (code: string) => /^[0-9A-Z]{6}$/.test(code);
export const validPairing = (pairing: string) => /^[0-9A-Z]{6}$/.test(pairing);

/** 粘贴整个编号时替换旧值；短片段沿用普通输入框的选区语义。不把多余字符截成另一台设备的编号。 */
export function pasteCodes(text: string, code: string, start: number, end: number) {
  const digits = codeDigits(text);
  if (digits.length === 12) return { code: digits.slice(0, 6), pairing: digits.slice(6) };
  if (digits.length === 6) return { code: digits, pairing: "" };
  const next = code.slice(0, start) + digits + code.slice(end);
  if (!digits || next.length > 6) return null;
  return { code: next, pairing: "" };
}

export function requestsPairing(kind?: string) {
  return kind === "pairingRequired" || kind === "pairingFailed" || kind === "pairingUnavailable" || kind === "hostKeyChanged";
}
