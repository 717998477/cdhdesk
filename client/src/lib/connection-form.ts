import type { ExtensionPosition, ExtensionResolution, VirtualMonitor } from "./api";

// 主页上的设备编号、配对码都是 6 位码表字符（0-9 + A-Z，每个字符独立，见 lib/code.ts）。
import { codeChars } from "./code.ts";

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

export interface ResolutionDraft {
  local: boolean;
  position?: ExtensionPosition;
  /** 本机模式未指定方向时跟随屏幕；自定义默认按输入的宽高。 */
  landscape?: boolean;
  followCustom?: boolean;
  width: string;
  height: string;
}

export interface ExtensionChoice extends ExtensionResolution { follow?: boolean; position?: ExtensionPosition }
export const ORIENTATIONS = ["follow", "landscape", "portrait"] as const;
export type Orientation = typeof ORIENTATIONS[number];

export function oriented(size: ExtensionResolution, landscape: boolean): ExtensionResolution {
  const { width, height } = size;
  return (width > height) === landscape ? { width, height } : { width: height, height: width };
}

function validSize({ width, height }: ExtensionResolution) {
  return Number.isInteger(width) && Number.isInteger(height) && width >= 320 && width <= 8192
    && height >= 320 && height <= 8192 && width * height <= 8192 * 4320;
}

/** 与 airhand_proto::session::MAX_VIRTUAL_MONITORS 一致：25.7.23 驱动第 4 块会串屏/鼠标错位。 */
export const MAX_VIRTUAL_MONITORS = 3;

/** 与 airhand_proto::session::valid_virtual_layout 一致。整组共享一块 8K 的像素预算。 */
export function validVirtualLayout(monitors: VirtualMonitor[]) {
  return Array.isArray(monitors) && monitors.length <= MAX_VIRTUAL_MONITORS
    && monitors.every(m => m?.settings && validSize(m.settings) && m.settings.follow === false
      && [0, 1, 100, 125, 150, 175, 200].includes(m.settings.scale)
      && ["left", "right", "above", "below"].includes(m.position))
    && monitors.reduce((sum, m) => sum + m.settings.width * m.settings.height, 0) <= 8192 * 4320;
}

/** 按实际像素等比缩放，先列本机的两个方向；正方形不重复。 */
export function resolutionPresets(screen: ExtensionResolution) {
  const sizes: ExtensionResolution[] = [];
  for (const scale of [1, 3 / 4, 2 / 3, 1 / 2]) {
    const size = { width: Math.round(screen.width * scale), height: Math.round(screen.height * scale) };
    if (!validSize(size)) continue;
    sizes.push(oriented(size, true));
    if (size.width !== size.height) sizes.push(oriented(size, false));
  }
  return sizes;
}

export function followsScreen(draft: ResolutionDraft) {
  return draft.local ? draft.landscape === undefined : !!draft.followCustom;
}

/** 浏览器报告的是屏幕而非窗口的 CSS 像素，换算为设备像素。 */
export function screenResolution() {
  const scale = globalThis.devicePixelRatio || 1;
  const size = {
    width: Math.round((globalThis.screen?.width ?? 0) * scale),
    height: Math.round((globalThis.screen?.height ?? 0) * scale),
  };
  // 部分手机浏览器旋转后仍按设备的自然方向报告 screen.width/height。
  const type = globalThis.screen?.orientation?.type;
  return type ? oriented(size, type.startsWith("landscape")) : size;
}

export function extensionResolution(draft: ResolutionDraft, screen = screenResolution()) {
  if (!draft.local && (!/^\d+$/.test(draft.width) || !/^\d+$/.test(draft.height))) return null;
  const size = draft.local ? screen : { width: Number(draft.width), height: Number(draft.height) };
  if (!validSize(size)) return null;
  if (followsScreen(draft)) return oriented(size, screen.width > screen.height);
  return draft.local ? oriented(size, !!draft.landscape) : size;
}
