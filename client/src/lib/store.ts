// 全局状态：标签（主页 / 多屏总览 / 会话）、设置页、我的设备、本机（被控端）、服务器状态等。
// 桌面版的"我的设备"、软件光标和播放声音偏好保存在 config.toml 里，悬浮条偏好按登录用户保存；画面增强、本地光标、滚屏方式
// 和对方无关，存在 WebView / 浏览器的 localStorage 里；其余只在控制台打开期间有效。
import { useCallback, useSyncExternalStore } from "react";
import { api } from "./api";
import { decoderSupport } from "./codec";
import type {
  AccountDevice,
  AccountView,
  AppInfo,
  ClientLockView,
  Codec,
  HostState,
  Problem,
  QualitySettings,
  Relay,
  RoutePolicy,
  SavedDevice,
  ServerConfig,
  ServerState,
  SessionLink,
  UpdateStatus,
} from "./api";
import type { ExtensionChoice, ResolutionDraft } from "./connection-form";
import { fmtCode, sameDevice } from "./devices";
import { ENHANCE_LEVELS, type EnhanceLevel } from "./enhance";
import { OS } from "./platform";
import { SCROLL_STYLES, type ScrollStyle } from "./scroll-style";
import { DEFAULT_PRESET, type PresetId } from "./presets";
import type { DesktopMode, RemoteSession } from "./session";
import type { TerminalSession } from "./terminal";
import { TOOLBAR_EDGES, type ToolbarPreferences } from "./toolbar";

/** 一个标签里的连接：桌面（画面）或者终端（见 terminal.ts） */
export type Session = RemoteSession | TerminalSession;

/** 桌面会话（多屏总览、弹出窗口、画面的设置只管它们） */
export const isDesktop = (s: Session): s is RemoteSession => s.kind === "desktop";

/** "home" = 主页（本机 + 连接 + 我的设备），"grid" = 多屏总览，"settings" = 设置，其余为会话 id */
export type View = "home" | "grid" | "settings" | string;

/** 设置页的各部分 */
export type SettingsSection = "general" | "host" | "server" | "admin" | "updates" | "about";

/** 主页上"连接"里正在输入的内容（切到别的标签再回来时还在） */
export interface Draft {
  code: string;
  preset: PresetId;
  /** 只与当前控制码关联，不写入设备记录。 */
  pairing: string;
  /** 当前选择的连接方式。 */
  mode: DesktopMode | "terminal";
  resolution: ResolutionDraft;
  resolutionError: boolean;
  busy: boolean;
  /** 保存类型而不是文字：切换语言后错误提示也跟着变 */
  error: Problem | null;
}

/** 本次关闭的会话（Ctrl+Shift+T 重新打开最近关闭的一个）。终端没有画质（settings 为 null） */
export interface Recent {
  server: string;
  code: string;
  name: string;
  settings: QualitySettings | null;
  mode: Draft["mode"];
  extension?: ExtensionChoice;
}

const sessionMode = (s: Session): Draft["mode"] =>
  s.kind === "terminal" ? "terminal" : s.mode;

/**
 * 等用户确认的操作：关闭窗口会断开所有会话；更换控制码、忘掉配对过的设备、退出 Airhand 都收不回来
 */
export type Confirm =
  | null
  | { kind: "close"; sessions: number }
  | { kind: "newCode" }
  | { kind: "forgetPaired"; n: number }
  | { kind: "endTerminal"; n: number; session?: TerminalSession }
  | { kind: "quit" };

export interface RelayState extends Relay {
  link: SessionLink | null;
  status: ServerState;
  /** 在自动重试的 connecting 阶段仍保留上一次错误。 */
  problem: Problem | null;
  dispose?: () => void;
}

function idleRelay(r: Relay): RelayState {
  return { ...r, link: null, status: { state: "connecting" }, problem: null };
}

interface State {
  /** 顺序就是标签的顺序（桌面和终端都在里面） */
  sessions: Session[];
  view: View;
  /** 控制台最小化或网页隐藏，只影响视频，不改变选中的标签。 */
  consoleHidden: boolean;
  /** 从哪里打开的设置（关掉设置时回去） */
  settingsFrom: View;
  settingsSection: SettingsSection;
  /** 主页上的连接 */
  draft: Draft;
  /** 每次要求把键盘放到主页的控制码输入框时加一（Ctrl+T、点 +） */
  homeFocus: number;
  recent: Recent[];
  /** 我的设备：连接过的电脑，最近连过的在前面 */
  devices: SavedDevice[];
  /** 我的设备能不能保存（桌面版：config.toml）；网页版只在本页面的内存里 */
  devicesSaved: boolean;
  devicesSaveFailed: boolean;
  confirm: Confirm;
  /** 第一项是主服务器。选择只影响主页，不改变任何已打开的会话。 */
  servers: RelayState[];
  selectedServer: string;
  savingServers: boolean;
  app: AppInfo | null;
  /** 本机的被控端（桌面版）；网页版、还没读到时为 null */
  host: HostState | null;
  /** 自动更新（桌面版）；网页版、还没读到时为 null */
  update: UpdateStatus | null;
  decoders: Codec[];
  webDecoders: Codec[];
  nativeDecoders: Codec[];
  immersive: boolean;
  toolbar: ToolbarPreferences;
  toolbarSaveFailed: boolean;
  /** 发起会话和重连时读取；修改设置不会打断当前连接。 */
  route: RoutePolicy;
  /** 只在新建会话时读取，断线重连沿用会话内的选择。 */
  playRemoteSound: boolean;
  soundSaveFailed: boolean;
  /** 画面增强（所有会话通用，见 enhance.ts） */
  enhance: EnhanceLevel;
  /**
   * 对方把光标画进了画面里时（拖动、缩放窗口等）也显示本机的光标：跟手，只是和画面里的那个一起有两个。
   * 关掉时只看画面里的。所有会话通用，默认打开（见 session.ts 的 applyCursor）
   */
  localCursor: boolean;
  /** Windows 桌面版默认只在窗口全屏时绘制；旧配置中的显式选择优先。 */
  softwareCursor: boolean | "fullscreen";
  /** 原始大小显示、画面比窗口大时画面怎么跟着指针移动（所有会话通用，见 scroll-style.ts） */
  scrollStyle: ScrollStyle;
  /** 客户端锁定的设置（桌面版；见 src-tauri/src/clientlock.rs） */
  lock: ClientLockView | null;
  /** 现在锁着（界面盖住，要密码） */
  locked: boolean;
  /** 账号（桌面版）：地址、登录状态；见 src-tauri/src/account.rs */
  account: AccountView | null;
  /** 同账号的设备 */
  accountDevices: AccountDevice[];
  /** 账号列表正在刷新 */
  accountBusy: boolean;
  /** 账号上一次的错误（登录错、服务器连不上） */
  accountProblem: string | null;
  /** 点了哪一台、正在等它把共享打开（id） */
  wakingDevice: string | null;
}

const MAX_RECENT = 8;
const ENHANCE_KEY = "airhand.enhance";
const LOCAL_CURSOR_KEY = "airhand.localCursor";
const SOFTWARE_CURSOR_KEY = "airhand.softwareCursor";
const PLAY_REMOTE_SOUND_KEY = "airhand.playRemoteSound";
const SCROLL_STYLE_KEY = "airhand.scrollStyle";
const TOOLBAR_EDGE_KEY = "airhand.toolbarEdge";
const TOOLBAR_PINNED_KEY = "airhand.toolbarPinned";
const ROUTE_KEY = "airhand.route";

function loadRoute(): RoutePolicy {
  try {
    const v = globalThis.localStorage?.getItem(ROUTE_KEY);
    return v === "preferDirect" || v === "relayOnly" ? v : "auto";
  } catch {
    return "auto";
  }
}

/** 上次选的画面增强（读不到就是关） */
export function loadEnhance(): EnhanceLevel {
  try {
    const v = globalThis.localStorage?.getItem(ENHANCE_KEY);
    return ENHANCE_LEVELS.find((l) => l === v) ?? "off";
  } catch {
    return "off";
  }
}

/** 本地光标的设置（读不到就是打开） */
export function loadLocalCursor(): boolean {
  try {
    return globalThis.localStorage?.getItem(LOCAL_CURSOR_KEY) !== "0";
  } catch {
    return true;
  }
}

/** 桌面版的 WebView 是临时的，和外观一样从配置文件注入；网页版才读浏览器存储。 */
const injected = globalThis as {
  __AIRHAND_SOFTWARE_CURSOR__?: boolean | null;
  __AIRHAND_PLAY_REMOTE_SOUND__?: boolean;
  __AIRHAND_TOOLBAR__?: ToolbarPreferences;
  __AIRHAND_METAL_CODECS__?: unknown;
};
function loadToggle(key: string, saved: boolean | undefined, fallback: boolean): boolean {
  if (typeof saved === "boolean") return saved;
  try {
    const value = globalThis.localStorage?.getItem(key);
    return value === "1" ? true : value === "0" ? false : fallback;
  } catch {
    return fallback;
  }
}

function loadToolbar(): ToolbarPreferences {
  const saved = api.kind === "desktop" ? injected.__AIRHAND_TOOLBAR__ : undefined;
  let edge: string | null | undefined = saved?.edge;
  try {
    edge ??= globalThis.localStorage?.getItem(TOOLBAR_EDGE_KEY);
  } catch {
    // 浏览器禁用了本地存储。
  }
  return {
    edge: TOOLBAR_EDGES.find((e) => e === edge) ?? "top",
    pinned: loadToggle(TOOLBAR_PINNED_KEY, saved?.pinned, false),
  };
}

/** 滚屏方式的设置（读不到就是自动滚动） */
export function loadScrollStyle(): ScrollStyle {
  try {
    const v = globalThis.localStorage?.getItem(SCROLL_STYLE_KEY);
    return SCROLL_STYLES.find((m) => m === v) ?? "auto";
  } catch {
    return "auto";
  }
}

/** 记下这台电脑的偏好 */
function saveLocal(key: string, value: string) {
  try {
    globalThis.localStorage.setItem(key, value);
    return true;
  } catch {
    // 存不了（例如浏览器禁用了存储）：只在这次有效
    return false;
  }
}

export const emptyDraft = (): Draft => ({
  code: "",
  preset: DEFAULT_PRESET,
  pairing: "",
  mode: "desktop",
  resolution: { local: true, width: "", height: "" },
  resolutionError: false,
  busy: false,
  error: null,
});

let state: State = {
  sessions: [],
  view: "home",
  consoleHidden: false,
  settingsFrom: "home",
  settingsSection: "general",
  draft: emptyDraft(),
  homeFocus: 0,
  recent: [],
  devices: [],
  devicesSaved: false,
  devicesSaveFailed: false,
  confirm: null,
  servers: [{ ...idleRelay({ server: "", name: "", fingerprint: "", token: "" }), link: api }],
  selectedServer: "",
  savingServers: false,
  app: null,
  host: null,
  update: null,
  ...decoderSupport([], api.kind === "desktop" ? injected.__AIRHAND_METAL_CODECS__ : undefined),
  immersive: false,
  toolbar: loadToolbar(),
  toolbarSaveFailed: false,
  route: loadRoute(),
  playRemoteSound: loadToggle(PLAY_REMOTE_SOUND_KEY, injected.__AIRHAND_PLAY_REMOTE_SOUND__, true),
  soundSaveFailed: false,
  enhance: loadEnhance(),
  localCursor: loadLocalCursor(),
  softwareCursor: api.kind === "desktop"
    ? injected.__AIRHAND_SOFTWARE_CURSOR__ ?? (OS === "win" ? "fullscreen" : false)
    : loadToggle(SOFTWARE_CURSOR_KEY, undefined, false),
  scrollStyle: loadScrollStyle(),
  lock: null,
  locked: false,
  account: null,
  accountDevices: [],
  accountBusy: false,
  accountProblem: null,
  wakingDevice: null,
};

const listeners = new Set<() => void>();

function set(patch: Partial<State>) {
  state = { ...state, ...patch };
  syncVisibility();
  for (const l of listeners) l();
}

/** 视频还要看窗口是否隐藏；声音、麦克风和手柄归属只跟随标签。 */
function syncVisibility() {
  for (const s of state.sessions) {
    if (isDesktop(s)) s.setVisible(state.view === "grid" || state.view === s.id, state.consoleHidden);
    s.setForeground(state.view === s.id);
  }
}

/** 多屏总览标签：两台以上（桌面会话，终端不在总览里）才有意义；正在看的时候不消失 */
export const showGrid = (st: State) => {
  const n = st.sessions.filter(isDesktop).length;
  return n >= 2 || (st.view === "grid" && n > 0);
};

/**
 * 给用户看的服务器状态：连不上之后在重试的，连上之前都算离线（不在「离线」和「连接中」之间来回跳）；
 * 只有第一次连接（还没出过问题）时是连接中
 */
export type ServerStatus = "connected" | "connecting" | "offline";
export const serverStatus = (r: RelayState): ServerStatus =>
  r.status.state === "connected" ? "connected" : r.problem ? "offline" : "connecting";

export const selectedRelay = (st: State) => st.servers.find((r) => r.server === st.selectedServer)!;

/** 标签栏显示当前会话的服务器；主页显示下一次连接选择的服务器。 */
export function visibleRelay(st: State) {
  const server = st.sessions.find((s) => s.id === st.view)?.server;
  return st.servers.find((r) => r.server === server) ?? selectedRelay(st);
}

/** 每条连接独立订阅，不能让另一台服务器的同码上线通知触发重试。 */
export function observeServer(link: SessionLink) {
  const update = (status: ServerState) => {
    const old = state.servers.find((r) => r.link === link);
    if (!old) return;
    const problem = status.state === "disconnected" ? status.reason : status.state === "connected" ? null : old.problem;
    set({ servers: state.servers.map((r) => r === old ? { ...r, status, problem } : r) });
    if (status.state === "connected" && old.status.state !== "connected") {
      for (const s of state.sessions) if (s.server === old.server) s.serverConnected();
    }
  };
  let initial = true;
  void link.serverStatus().then((s) => { if (initial) update(s); });
  const unStatus = link.onServerStatus((s) => { initial = false; update(s); });
  const unOnline = link.onHostOnline((code) => {
    const server = state.servers.find((r) => r.link === link)?.server;
    for (const s of state.sessions) if (s.server === server) s.hostOnline(code);
  });
  return () => { initial = false; unStatus(); unOnline(); };
}

/** 只为主页选中的服务器和还有标签的服务器保留连接。主连接还负责 appInfo，始终保留。 */
function activeLinks(servers: RelayState[], selected: string, sessions: Session[]) {
  return servers.map((r) => {
    if (r.server === selected && !r.link) {
      const link = api.serverSettings!.open(r.server);
      const unlisten = observeServer(link);
      return { ...r, link, dispose: () => { unlisten(); link.dispose(); } };
    }
    if (r.dispose && r.server !== selected && !sessions.some((s) => s.server === r.server)) {
      r.dispose();
      const { name, server, fingerprint, token, remembered } = r;
      return idleRelay({ name, server, fingerprint, token, remembered });
    }
    return r;
  });
}

function selection(servers: RelayState[], selectedServer: string) {
  const draft = state.selectedServer && state.selectedServer !== selectedServer
    ? { ...state.draft, code: "", pairing: "", error: null, resolutionError: false }
    : state.draft;
  return { servers: activeLinks(servers, selectedServer, state.sessions), selectedServer, draft };
}

function selectServer(server: string) {
  if (state.draft.busy || state.savingServers || server === state.selectedServer) return;
  if (state.servers.some((r) => r.server === server)) set(selection(state.servers, server));
}

/** 仅地址或固定指纹变了才需要换连接；保存列表、修改名字不影响现有的 Worker。 */
function configureServers(app: AppInfo, cfg?: ServerConfig, select?: string) {
  const [primary, ...previous] = state.servers;
  const server = cfg?.server ?? app.server;
  // 主服务器的状态由原 WebSocket 上的订阅负责。保存命令返回时它可能已经重连。
  const main = { ...primary, server, fingerprint: cfg?.fingerprint ?? "" };
  const extras = (cfg?.relays ?? []).map((r) => {
    const old = previous.find((x) => x.server === r.server && x.fingerprint === r.fingerprint);
    return old ? { ...old, ...r } : idleRelay(r);
  });
  for (const old of previous) {
    if (old.link && !extras.some((x) => x.link === old.link)) old.dispose?.();
  }
  const servers = [main, ...extras];
  const wanted = select ?? state.selectedServer;
  const next = servers.some((r) => r.server === wanted) ? wanted : server;
  set({
    app: cfg ? { ...app, server, pinned: !!cfg.fingerprint } : app,
    ...selection(servers, next),
    recent: state.recent.filter((entry) => servers.some((r) => r.server === entry.server)),
  });
}

/** 标签栏从左到右的顺序（设置不是标签） */
export function tabOrder(st: State = state): View[] {
  return ["home", ...(showGrid(st) ? ["grid"] : []), ...st.sessions.map((s) => s.id)];
}

/** 有几个控制端正在控制本机（标题栏、主页上提示） */
export const controlledBy = (st: State) =>
  st.host?.available && st.host.runtime === "running" ? st.host.controllers.length : 0;

export const store = {
  get: () => state,
  subscribe: (fn: () => void) => {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
  configureServers,
  selectServer,
  setSavingServers: (savingServers: boolean) => set({ savingServers }),
  setHost: (host: HostState) => set({ host }),
  setLock: (lock: ClientLockView | null) => {
    // 关掉锁定、清掉密码时界面也解开
    if (lock === null || !lock.enabled || !lock.hasPassword) set({ lock, locked: false });
    else set({ lock });
  },
  setLocked: (locked: boolean) => set({ locked }),
  setAccount: (account: AccountView | null) => set({ account }),
  setAccountDevices: (accountDevices: AccountDevice[]) => set({ accountDevices }),
  setAccountBusy: (accountBusy: boolean) => set({ accountBusy }),
  setAccountProblem: (accountProblem: string | null) => set({ accountProblem }),
  setWakingDevice: (wakingDevice: string | null) => set({ wakingDevice }),
  setUpdate: (update: UpdateStatus) => set({ update }),
  setWebDecoders: (web: Codec[]) => set(decoderSupport(web, state.nativeDecoders)),
  setConsoleHidden: (consoleHidden: boolean) => {
    if (consoleHidden !== state.consoleHidden) set({ consoleHidden });
  },
  setView: (view: View) => {
    if (view === "settings") return store.openSettings();
    const isSession = state.sessions.some((s) => s.id === view);
    set({ view: isSession || view === "grid" ? view : "home", immersive: isSession ? state.immersive : false });
  },
  setImmersive: (immersive: boolean) => {
    set({ immersive });
    // 在请求窗口全屏前切换指针，不能等 resize 或下一包远端光标。
    const active = state.sessions.find((s) => s.id === state.view);
    if (active && isDesktop(active)) active.refreshCursor();
  },
  setRoute: (route: RoutePolicy) => {
    saveLocal(ROUTE_KEY, route);
    set({ route });
  },
  setPlayRemoteSound: async (playRemoteSound: boolean) => {
    if (playRemoteSound === state.playRemoteSound) return;
    set({ playRemoteSound, soundSaveFailed: false });
    const soundSaveFailed = api.savePlayRemoteSound
      ? await api.savePlayRemoteSound(playRemoteSound).then(() => false, () => true)
      : !saveLocal(PLAY_REMOTE_SOUND_KEY, playRemoteSound ? "1" : "0");
    if (state.playRemoteSound === playRemoteSound && state.soundSaveFailed !== soundSaveFailed) set({ soundSaveFailed });
  },
  setToolbar: async (change: Partial<ToolbarPreferences>) => {
    const toolbar = { ...state.toolbar, ...change };
    if (toolbar.edge === state.toolbar.edge && toolbar.pinned === state.toolbar.pinned) return;
    set({ toolbar, toolbarSaveFailed: false });
    const saved = api.saveToolbar
      ? await api.saveToolbar(toolbar).then(() => true, () => false)
      : saveLocal(TOOLBAR_EDGE_KEY, toolbar.edge) && saveLocal(TOOLBAR_PINNED_KEY, toolbar.pinned ? "1" : "0");
    if (!saved && state.toolbar === toolbar) set({ toolbarSaveFailed: true });
  },
  /** 画面增强：记下来，所有会话马上按它重画 */
  setEnhance: (enhance: EnhanceLevel) => {
    if (enhance === state.enhance) return;
    saveLocal(ENHANCE_KEY, enhance);
    set({ enhance });
    for (const s of state.sessions.filter(isDesktop)) s.refreshLayout();
  },
  /** 画面里有光标时显不显示本机的光标：记下来，所有会话马上换指针 */
  setLocalCursor: (localCursor: boolean) => {
    if (localCursor === state.localCursor) return;
    saveLocal(LOCAL_CURSOR_KEY, localCursor ? "1" : "0");
    set({ localCursor });
    for (const s of state.sessions.filter(isDesktop)) s.refreshCursor();
  },
  /** 滚屏方式：记下来，下一次移动指针时生效 */
  setScrollStyle: (scrollStyle: ScrollStyle) => {
    if (scrollStyle === state.scrollStyle) return;
    saveLocal(SCROLL_STYLE_KEY, scrollStyle);
    set({ scrollStyle });
  },

  // ── 标签 ──

  /** 回到主页，键盘放到控制码的输入框里（Ctrl+T、标签栏的 +） */
  goHome: () => set({ view: "home", immersive: false, homeFocus: state.homeFocus + 1 }),
  patchDraft: (patch: Partial<Draft>) => set({ draft: { ...state.draft, ...patch } }),
  /** 打开设置（`section`：直接到那一部分）。再打开一次是关掉 */
  openSettings: (section?: SettingsSection) => {
    if (state.view === "settings" && !section) return store.closeSettings();
    set({
      view: "settings",
      settingsFrom: state.view === "settings" ? state.settingsFrom : state.view,
      settingsSection: section ?? state.settingsSection,
      immersive: false,
    });
  },
  setSettingsSection: (settingsSection: SettingsSection) => set({ settingsSection }),
  /** 关掉设置：回到打开它之前的地方（那个会话已经关了的话回主页） */
  closeSettings: () => {
    if (state.view !== "settings") return;
    const back = state.settingsFrom;
    const ok = back === "grid" ? showGrid(state) : state.sessions.some((s) => s.id === back);
    set({ view: ok ? back : "home" });
  },
  /** 连上了：清空控制码，保留画质。连续打开仅观看会话时不能自动切回控制。 */
  add: (s: Session) =>
    set({
      sessions: [...state.sessions, s],
      view: s.id,
      draft: { ...emptyDraft(), preset: state.draft.preset, resolution: state.draft.resolution,
        mode: isDesktop(s) && (s.initialMode === "viewOnly" || s.extension) ? s.initialMode : "desktop" },
      recent: state.recent.filter((r) => !sameDevice(r, s) || r.mode !== sessionMode(s)),
    }),
  /** 关闭会话标签（断开连接）。和浏览器一样，关掉当前标签后显示右边的，没有就显示左边的 */
  remove: (id: string) => {
    const idx = state.sessions.findIndex((s) => s.id === id);
    if (idx < 0) return;
    const s = state.sessions[idx];
    s.dispose();
    const sessions = state.sessions.filter((x) => x.id !== id);
    const settings = isDesktop(s) ? s.settings : null;
    const mode = sessionMode(s);
    const recent = [
      { server: s.server, code: s.code, name: s.hostName, settings, mode, extension: isDesktop(s) ? s.extension : undefined },
      ...state.recent.filter((r) => !sameDevice(r, s) || r.mode !== mode),
    ].slice(0, MAX_RECENT);
    let { view } = state;
    if (view === id || (view === "grid" && !sessions.some(isDesktop))) {
      view = sessions[idx]?.id ?? sessions[idx - 1]?.id ?? "home";
    }
    const servers = activeLinks(state.servers, state.selectedServer, sessions);
    set({ sessions, servers, view, recent, immersive: view === state.view ? state.immersive : false });
  },
  /** 拖动标签：把会话移到第 `to` 个（只在会话之间排序） */
  move: (id: string, to: number) => {
    const from = state.sessions.findIndex((s) => s.id === id);
    if (from < 0 || from === to || to < 0 || to >= state.sessions.length) return;
    const sessions = [...state.sessions];
    const [s] = sessions.splice(from, 1);
    sessions.splice(to, 0, s);
    set({ sessions });
  },
  /** 切到相邻的标签（循环） */
  cycle: (delta: number) => {
    const tabs = tabOrder();
    const i = tabs.indexOf(state.view);
    store.setView(tabs[(i + delta + tabs.length) % tabs.length]);
  },
  /** Ctrl+1…8 切到第 n 个标签，Ctrl+9 切到最后一个（和浏览器一样） */
  selectTab: (n: number) => {
    const tabs = tabOrder();
    const v = n >= 9 ? tabs[tabs.length - 1] : tabs[n - 1];
    if (v) store.setView(v);
  },
  setDevices: (devices: SavedDevice[], saved = state.devicesSaved) => set({ devices, devicesSaved: saved }),
  setDevicesSaveFailed: (failed: boolean) => {
    if (state.devicesSaveFailed !== failed) set({ devicesSaveFailed: failed });
  },

  setConfirm: (confirm: Confirm) => set({ confirm }),
};

export function useStore<T>(select: (s: State) => T): T {
  return useSyncExternalStore(store.subscribe, () => select(state));
}

/** 会话显示的名字：在我的设备里起过名字就用它，否则用对方的设备名，都没有就是控制码 */
export function useSessionTitle(s: Session): string {
  const alias = useStore((st) => st.devices.find((d) => sameDevice(d, s))?.alias ?? null);
  const name = alias || s.hostName || fmtCode(s.code);
  return s.kind === "terminal" && s.number !== null ? `#${s.number} · ${name}` : name;
}

/** 订阅单个会话的变化 */
export function useSession(s: Session | undefined): number {
  const sub = useCallback(
    (fn: () => void) => {
      if (!s) return () => {};
      const off = s.subscribe(fn);
      return () => void off();
    },
    [s],
  );
  const get = useCallback(() => (s ? s.getVersion() : 0), [s]);
  return useSyncExternalStore(sub, get);
}
