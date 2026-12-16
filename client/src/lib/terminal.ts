import { codeToNumber } from "./code";
// 远程终端（终端会话，见 Rust 的 airhand_proto::terminal）：不传画面，在对方电脑上开一个终端，用 xterm.js 显示。
// 只想在对方电脑上跑命令行程序（pi、claude、codex、编译……）时不用传整个桌面。
//
// * 连接、断线重连和桌面会话一样（重连凭证、配对码、等对方上线），只是连接选项里带着 terminal：对方不采集画面；
// * 一个标签一个终端，关标签只断开。新标签从被控端列出的终端里接回；断线重连时屏幕还在，只要补上缺少的输出；
// * 流量控制：xterm 处理完一段输出才确认（terminalAck）。对方发出去、没确认的输出有上限，`cat` 大文件时输出不会在中间
//   越积越多，Ctrl+C 也马上起作用；
// * 复制粘贴：选中文字后 Ctrl+C（macOS 是 ⌘C）复制，没选中时 Ctrl+C 照常发给终端；Ctrl+V（⌘V）、右键粘贴。
//   Linux 终端的习惯 Ctrl+Shift+C / V 也行。
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import {
  api,
  toProblem,
  type AvailableTerminal,
  type Command,
  type Platform,
  type Problem,
  type ResumeToken,
  type SavedDevice,
  type SessionEvent,
  type SessionTarget,
  type TermError,
} from "./api";
import { ConnectionAttempt } from "./connection-attempt";
import { chunks, cut } from "./term-text";
import { t } from "./i18n";
import { OS } from "./platform";
import type { SessionState } from "./session";
import { store } from "./store";

/** 连不上服务器时多久试一次（连上时马上试，见 serverConnected） */
const NO_SERVER_RETRY_MS = 5_000;
/** 等对方上线时，保险起见每隔这么久也试一次（正常情况下服务器会在对方上线时马上通知） */
const WAIT_CHECK_MS = 60_000;
const MAX_RETRIES = 30;
/** 和桌面会话一样（session.ts）：服务器的明确回答、要用户决定的问题，不自动重试 */
const GIVE_UP = new Set<Problem["kind"]>([
  "codeNotFound", "rateLimited", "invalidCode", "kicked",
  "hostKeyChanged", "pairingRequired", "pairingFailed", "pairingUnavailable", "peerIncompatible",
  "terminalUnavailable",
]);
const NO_SERVER = new Set<Problem["kind"]>(["notConnected", "serverLost", "serverUnreachable", "consoleLost"]);
/** 显示了这么多还没确认就马上确认，不然攒一会儿（对方的窗口是 128 KiB） */
const ACK_BYTES = 32 * 1024;
const ACK_DELAY_MS = 30;
/** 窗口大小停下来这么久才告诉对方（拖动窗口边框时不用每一下都让对方重排） */
const RESIZE_DELAY_MS = 80;
/** 一次最多粘贴这么多（再多控制台和对方之间的队列放不下） */
const MAX_PASTE = 512 * 1024;
/** 一条输入最多这么长（长的粘贴分几条发） */
const INPUT_CHUNK = 64 * 1024;
/** 开终端之后这么久没有回答：对方的 Airhand 多半太旧，不认识终端的消息 */
const OPEN_TIMEOUT_MS = 15_000;
/** 字号：可以调，记在这台电脑上 */
const FONT_KEY = "airhand.termFontSize";
export const FONT_SIZES = [11, 12, 13, 14, 15, 16, 18, 20, 22, 24] as const;
const DEFAULT_FONT = 14;

/** 终端现在怎么样（会话连着的时候）：opening = 正在开 / 接回；open；exited = 里面的程序退出了；failed = 开不了 */
export type TermState = "opening" | "choosing" | "open" | "exited" | "failed";

let nextId = 1;

function loadFontSize(): number {
  try {
    const v = Number(globalThis.localStorage?.getItem(FONT_KEY));
    return (FONT_SIZES as readonly number[]).includes(v) ? v : DEFAULT_FONT;
  } catch {
    return DEFAULT_FONT;
  }
}

/** 复制文字：浏览器不给剪贴板接口（网页版不是 HTTPS）时用老办法 */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    ta.remove();
    return ok;
  }
}

/** 终端的配色：和控制台的深色界面一致 */
const THEME = {
  background: "#0b0d14",
  foreground: "#e3e6ef",
  cursor: "#aab8ff",
  cursorAccent: "#0b0d14",
  selectionBackground: "rgba(124, 149, 255, 0.35)",
  black: "#1b1e28",
  red: "#ff5d6c",
  green: "#35d49a",
  yellow: "#f5b84a",
  blue: "#7c95ff",
  magenta: "#c792ea",
  cyan: "#5ccfe6",
  white: "#d5d8e2",
  brightBlack: "#5c6370",
  brightRed: "#ff7a86",
  brightGreen: "#5ee3b0",
  brightYellow: "#ffcc6b",
  brightBlue: "#9aaeff",
  brightMagenta: "#dcb0f5",
  brightCyan: "#86e1f0",
  brightWhite: "#ffffff",
};

/** 被控端查看和远程交互使用同一种渲染器。本机观察者不接键盘，也不答复终端查询。 */
export function createTerminal(fontSize: number, readOnly = false) {
  const term = new Terminal({
    allowProposedApi: true,
    cursorBlink: !readOnly,
    disableStdin: readOnly,
    fontFamily: '"Cascadia Mono", "Cascadia Code", Consolas, "SF Mono", Menlo, "DejaVu Sans Mono", "Noto Sans Mono", "Microsoft YaHei UI", monospace',
    fontSize,
    lineHeight: 1.1,
    scrollback: 10_000,
    theme: THEME,
    macOptionIsMeta: true,
    rightClickSelectsWord: false,
  });
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = "11";
  return term;
}

export class TerminalSession {
  readonly kind = "terminal" as const;
  readonly id = `t${nextId++}`;
  readonly code: string;
  readonly server: string;
  private readonly link: SessionTarget["link"];
  state: SessionState = "connecting";
  closedReason: Problem | null = null;
  sid: number | null = null;
  hostName = "";
  hostOs = "";
  hostPlatform: Platform | null = null;
  /** 对方的端到端加密公钥：我的设备里记着的，或者第一次连上时记下的 */
  hostKey: string | null = null;
  safety: string | null = null;
  /** 往返时延（输入、输出都走控制通道，直连通着时两条路各发一份，先到的算数） */
  rttMs: number | null = null;
  retries = 0;
  termState: TermState = "opening";
  number: number | null = null;
  choices: AvailableTerminal[] = [];
  exitCode: number | null = null;
  termError: { error: TermError; detail: string | null } | null = null;
  fontSize = loadFontSize();

  /** 连上了（第一次和每次重连）：记进我的设备 */
  onConnected: ((s: TerminalSession) => void) | null = null;

  version = 0;
  private listeners = new Set<() => void>();
  private readonly codeNum: number;
  private readonly attempt = new ConnectionAttempt();
  private disposed = false;
  private retryTimer: number | undefined;
  private resume: ResumeToken | null = null;
  private pairing: string | null = null;
  private connectedOnce = false;
  private attemptAt = 0;
  private onlineAt = -1;

  /** xterm 和它所在的元素：一直是同一个，切换标签时整个挪走、挪回来 */
  readonly element: HTMLDivElement;
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private opened = false;
  private host: HTMLElement | null = null;
  private resizeObs: ResizeObserver | null = null;
  private resizeTimer: number | undefined;
  /** 这个会话里的终端的编号（重开一个时加一） */
  private termId = 0;
  /** 接回终端用的凭证（对方开好时给的） */
  private token: string | null = null;
  /** 交给 xterm 的输出到了哪里（下一个字节的位置）：接回终端时从这里接着要 */
  private received = 0;
  /** 新屏幕重放到这里之前的输出时，不能把旧的终端查询再答一次。 */
  private replay = 0;
  /** xterm 处理完了的、告诉了对方的 */
  private processed = 0;
  private acked = 0;
  private ackTimer: number | undefined;
  private openTimer: number | undefined;

  constructor(target: SessionTarget, code: string, saved?: Pick<SavedDevice, "resume" | "name" | "os" | "hostKey">, pairing?: string | null) {
    this.server = target.server;
    this.link = target.link;
    this.code = code;
    this.codeNum = codeToNumber(code);
    if (saved) {
      this.resume = saved.resume;
      this.hostName = saved.name;
      this.hostOs = saved.os;
      this.hostKey = saved.hostKey ?? null;
    }
    this.pairing = pairing ?? null;
    this.element = document.createElement("div");
    this.element.className = "term-host";
    this.term = createTerminal(this.fontSize);
    this.term.loadAddon(this.fit);
    this.term.onData((data) => this.input(data));
    this.term.onResize(() => this.scheduleResize());
    this.term.attachCustomKeyEventHandler((e) => this.onKey(e));
    // 右键：选中了就复制，没选中就粘贴（和 Windows Terminal 一样）
    this.element.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      if (this.term.hasSelection()) void this.copySelection();
      else void this.pasteClipboard();
    });
  }

  // ───────────────────────── 订阅 ─────────────────────────

  subscribe = (fn: () => void) => {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  };
  getVersion = () => this.version;

  private emit() {
    this.version++;
    for (const l of this.listeners) l();
  }

  // ───────────────────────── 连接 ─────────────────────────

  private async start(): Promise<void> {
    const gen = this.attempt.begin();
    // 事件和 connect 回复不保证先后。每次尝试只消费自己的列表一次。
    let available: AvailableTerminal[] | null = null;
    let waiting = false;
    const onEvent = (ev: SessionEvent) => {
      if (!this.attempt.accepts(gen)) return;
      if (ev.type === "terminalAvailable") {
        available = ev.terminals;
        if (waiting) {
          waiting = false;
          this.offer(available);
        }
      } else this.onEvent(ev);
    };
    this.attemptAt = performance.now();
    let info;
    try {
      info = await this.link.connect(
        this.code,
        {
          resume: this.resume,
          hostKey: this.hostKey,
          pairing: this.pairing,
          // 终端会话用不上画质和声音，Rust 那边按默认的
          settings: { fps: 30, bitrateKbps: 4000, maxShort: 1080, adaptive: true, codec: "h264" },
          audio: false,
          terminal: true,
          route: store.get().route,
        },
        null,
        onEvent,
        false,
      );
    } catch (e) {
      if (!this.attempt.accepts(gen) || this.disposed) return;
      throw e;
    } finally {
      this.attempt.finish(gen);
    }
    if (!this.attempt.accepts(gen) || this.disposed) {
      this.command({ cmd: "disconnect", sid: info.sid });
      return;
    }
    this.resume = info.resume;
    this.hostKey = info.hostKey;
    this.safety = info.safety;
    this.pairing = null;
    this.connectedOnce = true;
    this.sid = info.sid;
    this.hostName = info.hostName;
    this.hostOs = info.hostOs;
    this.retries = 0;
    this.closedReason = null;
    this.state = "live";
    if (this.token !== null) {
      this.openTerminal();
    } else if (this.termState !== "exited" && this.termState !== "failed") {
      this.termState = "opening";
      if (available !== null) this.offer(available);
      else {
        waiting = true;
        // 没有列表的旧被控端：仍然可以开新终端
        this.openTimer = window.setTimeout(() => {
          if (!waiting || !this.attempt.accepts(gen)) return;
          waiting = false;
          this.offer([]);
        }, 3_000);
      }
    }
    this.emit();
    this.onConnected?.(this);
  }

  /** 连一次；重连凭证作废了的处理和桌面会话一样（见 session.ts 的 connect） */
  private async connect(): Promise<void> {
    try {
      await this.start();
    } catch (e) {
      if (toProblem(e).kind !== "kicked" || this.resume === null || this.disposed) throw e;
      this.resume = null;
      if (this.connectedOnce) throw e;
      await this.start();
    }
  }

  /** 第一次连接：带着重连凭证时，对方不在线不算失败，等它上线（见 session.ts 的 open） */
  async open(): Promise<void> {
    try {
      await this.connect();
    } catch (e) {
      const p = toProblem(e);
      if (this.disposed || (p.kind !== "hostOffline" && !NO_SERVER.has(p.kind))) throw e;
      this.scheduleRetry(p);
    }
  }

  get resumeToken(): ResumeToken | null {
    return this.resume;
  }

  private scheduleRetry(reason: Problem | null) {
    if (this.disposed) return;
    this.sid = null;
    this.closedReason = reason;
    clearTimeout(this.retryTimer);
    clearTimeout(this.ackTimer);
    this.ackTimer = undefined;
    clearTimeout(this.openTimer);
    const kind = reason?.kind;
    let delay: number;
    if (kind === "hostOffline") {
      this.state = "waiting";
      this.retries = 0;
      delay = this.onlineAt >= this.attemptAt ? 0 : WAIT_CHECK_MS;
    } else if (kind && GIVE_UP.has(kind)) {
      this.state = "closed";
      this.emit();
      return;
    } else if (kind && NO_SERVER.has(kind)) {
      this.state = "reconnecting";
      delay = NO_SERVER_RETRY_MS;
    } else {
      if (this.retries >= MAX_RETRIES) {
        this.state = "closed";
        this.emit();
        return;
      }
      this.state = "reconnecting";
      delay = Math.min(1000 * 2 ** Math.min(this.retries, 3), 8000);
      this.retries++;
    }
    this.emit();
    this.retryTimer = window.setTimeout(() => this.retryNow(), delay);
  }

  private retryNow() {
    clearTimeout(this.retryTimer);
    this.retryTimer = undefined;
    if (this.disposed || this.attempt.attempting) return;
    this.connect().catch((e) => this.scheduleRetry(toProblem(e)));
  }

  /** 服务器通知：控制码为 `code` 的被控端重新上线了 */
  hostOnline(code: number) {
    if (code !== this.codeNum || this.disposed) return;
    this.onlineAt = performance.now();
    if (this.state === "waiting") this.retryNow();
  }

  /** 与服务器（重新）连上了 */
  serverConnected() {
    const kind = this.closedReason?.kind;
    if (this.state === "waiting" || (this.state === "reconnecting" && kind && NO_SERVER.has(kind))) this.retryNow();
  }

  /** 带着用户输入的配对码重新连（见 session.ts 的 pairWith） */
  pairWith(pairing: string) {
    this.pairing = pairing
      .toUpperCase()
      .replace(/[^0-9A-Z]/g, "")
      .slice(0, 6);
    this.reconnect();
  }

  /** 手动重连（关闭状态下） */
  reconnect() {
    if (this.disposed) return;
    this.retries = 0;
    this.state = "reconnecting";
    this.emit();
    this.retryNow();
  }

  dispose() {
    this.disposed = true;
    this.attempt.invalidate();
    clearTimeout(this.retryTimer);
    clearTimeout(this.ackTimer);
    clearTimeout(this.resizeTimer);
    clearTimeout(this.openTimer);
    if (this.sid !== null) this.command({ cmd: "disconnect", sid: this.sid });
    this.sid = null;
    this.state = "closed";
    this.detach();
    this.term.dispose();
    this.emit();
  }

  // ───────────────────────── 终端 ─────────────────────────

  private offer(available: AvailableTerminal[]) {
    clearTimeout(this.openTimer);
    if (available.length <= 1) return this.choose(available[0]);
    this.choices = available;
    this.termState = "choosing";
    this.emit();
  }

  /** 新标签没有历史，从位置 0 开始重放；多个终端时用户也可以选择新建。 */
  choose(terminal?: AvailableTerminal) {
    this.choices = [];
    this.number = terminal?.number ?? null;
    this.token = terminal?.token ?? null;
    this.received = this.processed = this.acked = this.replay = 0;
    this.openTerminal();
    this.emit();
  }

  /** 只有用户明确确认结束时才调用。关窗口和关标签只走 dispose。 */
  terminate() {
    if (this.sid !== null && this.termState === "open") {
      this.command({ cmd: "terminalClose", sid: this.sid, term: this.termId });
    }
  }

  /** 会话连上了：开终端，断线前开着的就接回来 */
  private openTerminal() {
    if (this.sid === null) return;
    // 程序退出了、开不了的不再接（用户点"重新打开"才开新的）
    if (this.termState === "exited" || this.termState === "failed") return;
    this.termState = "opening";
    this.termId++;
    const resume = this.token !== null ? { token: this.token, offset: this.received } : undefined;
    this.command({ cmd: "terminalOpen", sid: this.sid, term: this.termId, size: this.size(), resume });
    const term = this.termId;
    clearTimeout(this.openTimer);
    this.openTimer = window.setTimeout(() => {
      if (this.termId !== term || this.termState !== "opening" || this.sid === null) return;
      this.termState = "failed";
      this.termError = { error: "unavailable", detail: "no answer (the remote Airhand may be too old for terminals)" };
      this.emit();
    }, OPEN_TIMEOUT_MS);
  }

  /** 程序退出了 / 开不了之后，开一个新的终端 */
  restart() {
    this.termState = "opening";
    this.exitCode = null;
    this.termError = null;
    this.term.reset();
    this.choose();
    this.focus();
  }

  private size() {
    return { cols: Math.max(1, this.term.cols), rows: Math.max(1, this.term.rows) };
  }

  private onEvent(ev: SessionEvent) {
    switch (ev.type) {
      case "hello":
        this.hostName = ev.hostname;
        this.hostOs = ev.os;
        this.hostPlatform = ev.platform;
        // 对方是 Windows：输出来自 ConPTY（换行、改大小时的重排由它做）
        this.term.options.windowsPty = ev.platform === "windows" ? { backend: "conpty", buildNumber: 22000 } : {};
        break;
      case "stats":
        this.rttMs = ev.rttMs;
        break;
      case "terminalOpened": {
        if (ev.term !== this.termId) return;
        const resumedFrom = this.received;
        if (ev.resumed && ev.offset > resumedFrom) {
          // 断开太久，中间有一段输出对方没留住
          this.term.write(`\r\n\x1b[2m${t("terminal.gap")}\x1b[0m\r\n`);
        } else if (!ev.resumed && this.token !== null) {
          // 原来的终端已经不在了，这是新开的
          this.term.write(`\r\n\x1b[2m${t("terminal.newShell")}\x1b[0m\r\n`);
        }
        clearTimeout(this.openTimer);
        this.token = ev.token;
        this.number = ev.number;
        this.replay = ev.replay;
        this.received = this.processed = this.acked = ev.offset;
        this.termState = "open";
        // 对方开的时候按的是那时的大小：期间窗口可能变了
        this.sendResize();
        break;
      }
      case "terminalOutput": {
        if (ev.term !== this.termId) return;
        this.received += ev.bytes;
        const end = this.received;
        this.term.write(ev.data, () => {
          if (this.disposed || this.termId !== ev.term) return;
          this.processed = Math.max(this.processed, end);
          this.scheduleAck();
        });
        return;
      }
      case "terminalExited":
        if (ev.term !== this.termId) return;
        this.termState = "exited";
        this.exitCode = ev.code;
        this.token = null;
        break;
      case "terminalFailed":
        if (ev.term !== this.termId) return;
        clearTimeout(this.openTimer);
        // 本机用户可能刚刚结束了这个终端。不要在重连时悄悄再开一个。
        if (ev.error === "expired") this.token = null;
        this.termState = "failed";
        this.termError = { error: ev.error, detail: ev.detail };
        break;
      case "closed":
        if (this.disposed) return;
        this.attempt.invalidate();
        clearTimeout(this.retryTimer);
        if (ev.retry) {
          this.scheduleRetry(ev.reason);
        } else {
          this.sid = null;
          this.closedReason = ev.reason;
          if (ev.reason.kind === "codeChanged" || ev.reason.kind === "kicked") {
            this.resume = null;
            // 对方断开了所有控制端：终端也结束了
            this.token = null;
          }
          this.state = "closed";
          this.emit();
        }
        return;
      default:
        return;
    }
    this.emit();
  }

  /** xterm 处理完了一段输出：攒一会儿再确认（攒够了马上确认） */
  private scheduleAck() {
    if (this.processed - this.acked >= ACK_BYTES) {
      this.sendAck();
    } else if (this.ackTimer === undefined) {
      this.ackTimer = window.setTimeout(() => this.sendAck(), ACK_DELAY_MS);
    }
  }

  private sendAck() {
    clearTimeout(this.ackTimer);
    this.ackTimer = undefined;
    if (this.sid === null || this.termState !== "open" || this.processed <= this.acked) return;
    this.acked = this.processed;
    this.command({ cmd: "terminalAck", sid: this.sid, term: this.termId, offset: this.acked });
  }

  /** 键盘输入、粘贴 */
  private input(data: string) {
    if (this.sid === null || this.termState !== "open" || !data) return;
    if (this.processed < this.replay && this.processed < this.received) return;
    // 太长的粘贴截掉（控制台和对方之间的队列放不下）
    if (data.length > MAX_PASTE) data = data.slice(0, cut(data, MAX_PASTE));
    for (const part of chunks(data, INPUT_CHUNK)) {
      this.command({ cmd: "terminalInput", sid: this.sid, term: this.termId, data: part });
    }
  }

  private scheduleResize() {
    clearTimeout(this.resizeTimer);
    this.resizeTimer = window.setTimeout(() => this.sendResize(), RESIZE_DELAY_MS);
  }

  private sendResize() {
    clearTimeout(this.resizeTimer);
    if (this.sid === null || this.termState !== "open") return;
    this.command({ cmd: "terminalResize", sid: this.sid, term: this.termId, size: this.size() });
  }

  /** 复制粘贴的快捷键（见文件开头）。返回 false：xterm 不处理这个键 */
  private onKey(e: KeyboardEvent): boolean {
    if (e.type !== "keydown") return true;
    const mod = OS === "mac" ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
    if (!mod || e.altKey) return true;
    if (e.code === "KeyC" && (e.shiftKey || this.term.hasSelection())) {
      if (this.term.hasSelection()) void this.copySelection();
      e.preventDefault();
      return false;
    }
    // 粘贴：交给浏览器（xterm 在粘贴事件里处理，括号粘贴模式也由它加）
    if (e.code === "KeyV") return false;
    return true;
  }

  private async copySelection() {
    const text = this.term.getSelection();
    if (!text) return;
    await copyText(text);
    this.term.clearSelection();
    this.focus();
  }

  private async pasteClipboard() {
    try {
      const text = await api.localClipboardText();
      if (text) this.paste(text);
    } catch {
      // 读不了剪贴板（浏览器不让）：用 Ctrl+V
    }
    this.focus();
  }

  /** 粘贴一段文字（太长的截掉） */
  paste(text: string) {
    this.term.paste(text.slice(0, cut(text, MAX_PASTE)));
  }

  // ───────────────────────── 显示 ─────────────────────────

  /** 显示在 `host` 里（同一时刻只在一个地方） */
  attach(host: HTMLElement) {
    this.detach();
    this.host = host;
    host.appendChild(this.element);
    if (!this.opened) {
      this.term.open(this.element);
      this.opened = true;
    }
    this.resizeObs = new ResizeObserver(() => this.refit());
    this.resizeObs.observe(host);
    this.refit();
  }

  detach() {
    this.resizeObs?.disconnect();
    this.resizeObs = null;
    if (this.host && this.element.parentElement === this.host) this.host.removeChild(this.element);
    this.host = null;
  }

  /** 按显示区域的大小重排（行数、列数变了 xterm 会触发 onResize，再告诉对方） */
  private refit() {
    if (!this.host || this.host.clientWidth === 0 || this.host.clientHeight === 0) return;
    try {
      this.fit.fit();
    } catch {
      // 还没渲染出来（字体没加载完）：下一次再算
    }
  }

  focus() {
    this.term.focus();
  }

  /** 字号：所有终端共用，记在这台电脑上 */
  setFontSize(size: number) {
    if (!(FONT_SIZES as readonly number[]).includes(size) || size === this.fontSize) return;
    this.fontSize = size;
    this.term.options.fontSize = size;
    try {
      globalThis.localStorage?.setItem(FONT_KEY, String(size));
    } catch {
      // 存不了：只在这次有效
    }
    this.refit();
    this.emit();
  }

  /** 切到这个标签时重新计算终端尺寸。 */
  setForeground(foreground: boolean) {
    if (foreground) queueMicrotask(() => this.refit());
  }

  private command(c: Command) {
    void this.link.command(c).catch(() => {});
  }
}

/** 终端开不了的原因 */
export function termErrorText(e: { error: TermError; detail: string | null }): string {
  return t(`terminal.error.${e.error}` as const, { detail: e.detail ?? "—" });
}
