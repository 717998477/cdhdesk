// 跨组件的操作：连接、我的设备、重新打开关闭的会话、关闭窗口（先确认）、对本机的操作、全屏。
import { api, toProblem, type HostAction, type QualitySettings, type SavedDevice } from "./api";
import * as devices from "./devices";
import { OS } from "./platform";
import { RemoteSession, type DesktopMode } from "./session";
import { emptyDraft, isDesktop, store, type Session } from "./store";
import type { TerminalSession } from "./terminal";

export { fmtCode } from "./devices";

/** 终端模块还在加载时也允许取消。每次尝试有独立标识，旧结果不能覆盖新草稿。 */
type Pending = { session?: Session };
let pending: Pending | null = null;

/**
 * 怎么连：配对码（对方要求配对时；对方的身份变了、用户确认是重装之后也是重新配对，
 * 配对码认的就是对方，记着的旧公钥不作数，见 airhand_proto::handshake 的"身份"）
 */
export interface OpenOptions {
  pairing?: string | null;
}

/**
 * 连接控制码为 `code` 的电脑，在主页上显示进度和错误，连上后打开一个会话标签。
 * 已经有这台电脑的标签：切过去（断开了就重新连接）。
 */
export async function openSession(code: string, settings: QualitySettings, opts: OpenOptions & { mode?: DesktopMode } = {}): Promise<void> {
  const st = store.get();
  const mode = opts.mode ?? "desktop";
  // 仅观看绝不能复用能操作的标签。同一台电脑的不同应用仍可同时打开。
  const dup = mode !== "application" && st.sessions.filter(isDesktop).find((s) => s.mode === mode && s.code === code);
  if (dup) {
    store.setView(dup.id);
    if (dup.state === "closed") {
      if (opts.pairing) dup.pairWith(opts.pairing);
      else dup.reconnect();
    }
    return;
  }
  if (st.draft.busy) return;
  if (st.view !== "home") store.setView("home");
  store.patchDraft({ code, pairing: opts.pairing ?? "", busy: true, error: null, mode });
  // 我的设备里有：带着上次的重连凭证连（对方不在线时等它上线，而不是报错），连上之前就显示它的名字；
  // 只认记着的对方公钥（带着配对码时认配对码，连上之后记下对方现在的公钥）
  const saved = st.devices.find((d) => d.code === code);
  const attempt: Pending = {};
  pending = attempt;
  let s: RemoteSession;
  try {
    s = new RemoteSession(code, settings, saved, opts.pairing, mode);
    attempt.session = s;
    await s.open();
  } catch (e) {
    if (pending === attempt) failConnect(e);
    return;
  }
  if (pending !== attempt) return;
  pending = null;
  store.add(s);
  // 等对方上线的会话在连上时再记。
  if (s.sid !== null) rememberSession(s);
  s.onConnected = rememberSession;
  s.onSettingsChange = rememberQuality;
  s.onInputSettingsChange = rememberInputSettings;
}

/**
 * 在控制码为 `code` 的电脑上开一个远程终端（不传画面，见 terminal.ts），在主页上显示进度和错误，连上后打开一个终端标签。
 * 同一台电脑可以开好几个终端（每个标签一个）
 */
export async function openTerminal(code: string, opts: OpenOptions = {}): Promise<void> {
  const st = store.get();
  if (st.draft.busy) return;
  if (st.view !== "home") store.setView("home");
  store.patchDraft({ code, pairing: opts.pairing ?? "", busy: true, error: null, mode: "terminal" });
  // 和桌面会话一样：我的设备里有的带着上次的重连凭证、只认记着的对方公钥
  const saved = st.devices.find((d) => d.code === code);
  // 终端（xterm.js）用到时才加载：不开终端的不用多下载它
  const attempt: Pending = {};
  pending = attempt;
  let s: TerminalSession;
  try {
    const { TerminalSession } = await import("./terminal");
    if (pending !== attempt) return;
    s = new TerminalSession(code, saved, opts.pairing);
    attempt.session = s;
    await s.open();
  } catch (e) {
    if (pending === attempt) failConnect(e);
    return;
  }
  if (pending !== attempt) return;
  pending = null;
  store.add(s);
  if (s.sid !== null) rememberTerminal(s);
  s.onConnected = rememberTerminal;
}

function failConnect(e: unknown) {
  const error = toProblem(e);
  pending?.session?.dispose();
  pending = null;
  store.patchDraft({ busy: false, error, pairing: "" });
}

/** 放弃主页上正在进行的连接 */
export function cancelConnect() {
  if (!pending) return;
  const { session } = pending;
  pending = null;
  session?.dispose();
  store.patchDraft({ busy: false, error: null, pairing: "" });
}

/** 关闭标签：会话标签 = 断开连接（主页、多屏总览不能关） */
export function closeTab(view: string) {
  if (view === "settings") store.closeSettings();
  else if (view !== "home" && view !== "grid") store.remove(view);
}

/** 重新打开最近关闭的会话（Ctrl+Shift+T） */
export function reopenLast() {
  const r = store.get().recent[0];
  if (!r) return;
  if (r.settings && r.mode !== "terminal") void openSession(r.code, r.settings, { mode: r.mode });
  else void openTerminal(r.code);
}

// ── 本机 ──

/** 对本机（被控端）和 Airhand 本身的操作（桌面版） */
export function hostAction(action: HostAction) {
  void api.host?.run(action).catch((e) => console.warn("the action failed", action, e));
}

// ── 我的设备 ──

/** 读出保存的设备（打开控制台时） */
export async function loadDevices() {
  const list = await api.loadDevices().catch((e) => {
    console.warn("can't load the saved devices", e);
    return null;
  });
  // 读的时候控制台里可能已经记下了新连上的（很少见）：合在一起
  const now = store.get().devices;
  const merged = list ? devices.sortDevices([...now, ...list.filter((d) => !now.some((x) => x.code === d.code))]) : now;
  store.setDevices(merged.slice(0, devices.MAX_DEVICES), list !== null);
  if (list && now.length > 0) saveDevices();
}

/** 保存：一次只存一份，存的时候取最新的列表（连续几次变化只存最后一次，也不会旧的盖掉新的） */
let saving: Promise<void> = Promise.resolve();
let dirty = false;
/** 还没存完的次数 */
let unsaved = 0;

function saveDevices() {
  if (!store.get().devicesSaved) return;
  dirty = true;
  unsaved++;
  saving = saving.then(async () => {
    try {
      if (!dirty) return;
      dirty = false;
      await api.saveDevices(store.get().devices).catch((e) => console.warn("can't save the devices", e));
    } finally {
      unsaved--;
    }
  });
}

function setDevices(list: SavedDevice[]) {
  if (list === store.get().devices) return;
  store.setDevices(list);
  saveDevices();
}

/** 连上了：记下这台电脑（名字、系统、重连凭证、画质、鼠标模式、时间） */
export function rememberSession(s: RemoteSession) {
  const seen = {
    code: s.code,
    name: s.hostName,
    os: s.hostOs,
    resume: s.resumeToken,
    quality: s.settings,
    hostKey: s.hostKey,
    mouse: s.mode === "desktop" ? s.mouseMode : undefined,
    swapCtrlCommand: s.swapCtrlCommand,
  };
  setDevices(devices.remember(store.get().devices, seen, Date.now()));
}

/** 终端连上了：同样记下这台电脑（画质、鼠标模式这些桌面的偏好不动） */
function rememberTerminal(s: TerminalSession) {
  const seen = {
    code: s.code,
    name: s.hostName,
    os: s.hostOs,
    resume: s.resumeToken,
    quality: null,
    hostKey: s.hostKey,
  };
  setDevices(devices.remember(store.get().devices, seen, Date.now()));
}

/** 画质改了：下次用同样的画质连（只更新已经记下的） */
function rememberQuality(s: RemoteSession) {
  setDevices(devices.patchDevice(store.get().devices, s.code, { quality: s.settings }));
}

/** 输入偏好按设备记住（只更新已经记下的） */
function rememberInputSettings(s: RemoteSession) {
  setDevices(devices.patchDevice(store.get().devices, s.code, { mouse: s.mouseMode, swapCtrlCommand: s.swapCtrlCommand }));
}

export const renameDevice = (code: string, name: string) =>
  setDevices(devices.renameDevice(store.get().devices, code, name));
export const forgetDevice = (code: string) => setDevices(devices.forgetDevice(store.get().devices, code));
export const restoreDevice = (d: SavedDevice) => setDevices(devices.restoreDevice(store.get().devices, d));

/** 等正在保存的存完（关闭窗口之前） */
const devicesSaved = () => Promise.race([saving, new Promise((r) => setTimeout(r, 1500))]);

/** 键盘回到当前会话的远程画面（关掉主菜单之后等） */
export function focusActive() {
  const st = store.get();
  st.sessions.find((s) => s.id === st.view)?.focus();
}

/** 清空输入，保留连接方式和画质。 */
export function resetDraft() {
  const { preset, mode } = store.get().draft;
  store.patchDraft({ ...emptyDraft(), preset, mode });
}

// ── 关闭窗口 ──

/** 还连着（或者在等、在重连）的会话数：为 0 时关闭窗口不会丢掉什么，不用问 */
const activeSessions = () => store.get().sessions.filter((s) => s.state !== "closed").length;

/**
 * 窗口要关闭了（标题栏的关闭按钮、任务栏、Alt+F4、macOS 的红灯，见 App 里的 onCloseRequested）：
 * 关闭窗口 = 断开所有会话（本机的被控端不受影响，一直在托盘里运行），有会话时先问一下。返回 true 表示直接关
 */
export function allowClose(): boolean {
  const n = activeSessions();
  if (n > 0) {
    store.setConfirm({ kind: "close", sessions: n });
    return false;
  }
  // 有托盘：把窗口藏起来，从托盘再打开是"显示"而不是重建 WebView（重建要重新加载界面，白屏几秒）。
  // 没有托盘（某些 Linux 桌面）就只能真的关，不然没地方再打开它
  if (tray) {
    // 我的设备还没存完：存完再藏
    if (unsaved > 0) void devicesSaved().then(hideWindow);
    else hideWindow();
    return false;
  }
  // 我的设备还没存完：存完再关
  if (unsaved > 0) {
    void devicesSaved().then(() => api.frame?.destroy());
    return false;
  }
  return true;
}

/** 这台电脑上有没有托盘图标：有的话关窗口只是藏起来（App 启动时问一次） */
let tray = false;

export function setTrayAvailable(available: boolean) {
  tray = available;
}

/** 把窗口藏起来（有托盘时才算数，见 [`hide_console`]） */
function hideWindow() {
  void api.frame?.hide();
}

/** 用户确认之后关闭窗口（有会话时问过之后的这条） */
export async function closeWindow() {
  store.setConfirm(null);
  await devicesSaved();
  if (tray) {
    // 有托盘：先断开所有会话，再把窗口藏起来。窗口不销毁，下次从托盘打开就不用重建 WebView
    // （之前这里是 destroy，所以在断开远程桌面再打开时会白屏几秒）
    for (const s of store.get().sessions) store.remove(s.id);
    hideWindow();
    return;
  }
  await api.frame?.destroy();
}

/** 用户确认之后退出 Airhand（被控端也停下） */
export async function quitApp() {
  store.setConfirm(null);
  await devicesSaved();
  hostAction({ cmd: "quit" });
}

// ── 全屏 ──

// Keyboard Lock API：全屏时捕获 Win、Alt+Tab 等系统快捷键并发送给远端
type KeyboardLock = { lock?: (codes?: string[]) => Promise<void>; unlock?: () => void };
const keyboardApi = () => (navigator as Navigator & { keyboard?: KeyboardLock }).keyboard;

// macOS 桌面版只用窗口全屏：WKWebView 不支持键盘锁定，网页全屏没有用处，
// 而且 WebKit 会把网页挪进它自己的全屏窗口，再加上窗口全屏就成了两个全屏空间
const WEB_FULLSCREEN = !(api.frame && OS === "mac");

/** 仅观看不占用系统快捷键；保持全屏切换会话时也要重新判断。 */
export function syncKeyboardLock() {
  if (!WEB_FULLSCREEN || !document.fullscreenElement) return;
  const { sessions, view } = store.get();
  const active = sessions.find((s) => s.id === view);
  if (active?.kind === "desktop" && active.viewOnly) keyboardApi()?.unlock?.();
  else void keyboardApi()?.lock?.().catch(() => {});
}

/** 进入 / 退出全屏（网页全屏 + 键盘锁定 + 窗口全屏）。可以重复调用 */
export async function applyFullscreen(on: boolean) {
  if (WEB_FULLSCREEN && on) {
    // 先进入网页全屏（Keyboard Lock 的前提），再让窗口全屏
    if (!document.fullscreenElement) await document.documentElement.requestFullscreen?.().catch(() => {});
    syncKeyboardLock();
  } else if (WEB_FULLSCREEN) {
    keyboardApi()?.unlock?.();
    if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
  }
  await api.setWindowFullscreen(on).catch(() => {});
}

export async function toggleFullscreen() {
  const next = !store.get().immersive;
  store.setImmersive(next);
  await applyFullscreen(next);
}

