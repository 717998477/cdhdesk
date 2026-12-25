// Windows 桌面版在 src-tauri/src/fullscreen.rs 拦下了 Tauri 的自动全屏同步，可以只为
// Keyboard Lock 进入网页全屏，保留窗口大小、标签栏和工具栏。真正的窗口全屏仍由调用方管。
// 每个窗口一份：同一网页的不同会话共用 navigator.keyboard，弹出窗口有自己的。
export const SHORTCUT_MODES = ["local", "fullscreen", "focus"] as const;
export type ShortcutMode = (typeof SHORTCUT_MODES)[number];
export type ShortcutStatus = "off" | "locked" | "failed";

type Keyboard = { lock(): Promise<void>; unlock(): void };
const pages = new WeakMap<Document, PageFullscreen>();

export function pageFullscreen(doc: Document) {
  let page = pages.get(doc);
  if (!page) {
    page = new PageFullscreen(doc);
    pages.set(doc, page);
  }
  return page;
}

class PageFullscreen {
  private readonly doc: Document;
  private readonly keyboard?: Keyboard;
  private immersive = false;
  /** 点过画面才为窗口模式请求网页全屏。短暂失焦只解键盘锁，不用再点一次。 */
  private windowed = false;
  private entering?: Promise<void>;
  private focused = false;
  private request?: Promise<void>;
  private status: ShortcutStatus = "off";
  private notify?: (status: ShortcutStatus) => void;
  private unbind?: () => void;

  constructor(doc: Document) {
    this.doc = doc;
    const { keyboard } = (doc.defaultView?.navigator ?? {}) as { keyboard?: Partial<Keyboard> };
    if (keyboard?.lock && keyboard.unlock) this.keyboard = keyboard as Keyboard;
    doc.addEventListener("fullscreenchange", () => {
      // 进入由 requestFullscreen 的结果处理。这里只跟进浏览器主动退出（例如长按 Esc）。
      if (doc.fullscreenElement) return;
      this.windowed = false;
      if (this.request) this.unlock();
    });
  }

  /** 全屏按钮（和系统退出全屏）。不能因仅为键盘进入了网页全屏就跳过窗口全屏。 */
  async setImmersive(on: boolean) {
    this.immersive = on;
    if (on) await this.enter();
    else if (!this.windowed) await this.leave();
  }

  private enter() {
    if (this.entering) return this.entering;
    if (this.doc.fullscreenElement) return this.syncLock();
    if (!this.doc.documentElement.requestFullscreen) return;
    this.entering = this.doc.documentElement.requestFullscreen().then(() => {
      // 等待期间可能已经离开这个会话，也可能从窗口模式切到了真正全屏。
      if (this.immersive || this.windowed) this.syncLock();
      else void this.leave();
    }).catch(() => {
      if (this.windowed && this.focused) this.report("failed");
      this.windowed = false;
    }).finally(() => { this.entering = undefined; });
    return this.entering;
  }

  private leave() {
    this.unlock();
    if (this.doc.fullscreenElement) return this.doc.exitFullscreen?.().catch(() => {});
  }

  private report(status: ShortcutStatus) {
    if (status === this.status) return;
    this.status = status;
    this.notify?.(status);
  }

  private unlock() {
    if (this.request) {
      this.request = undefined;
      this.keyboard?.unlock();
    }
    this.report("off");
  }

  private syncLock() {
    if (!this.focused || !this.doc.fullscreenElement || !(this.immersive || this.windowed)) return this.unlock();
    if (this.request || !this.keyboard) return;
    const request = this.keyboard.lock();
    this.request = request;
    // 失焦时 unlock() 也取消尚未完成的请求；旧请求的结果不能覆盖新会话。
    void request.then(() => {
      if (this.request === request) this.report("locked");
    }, () => {
      if (this.request !== request) return;
      this.request = undefined;
      if (!this.immersive) this.releaseWindowed();
      this.report("failed");
    });
  }

  get windowedLocked() {
    return !this.immersive && this.windowed && this.status === "locked";
  }

  /** 长按 Esc 放开，到下次点击前不会再锁。 */
  releaseWindowed() {
    if (!this.windowed) return;
    this.windowed = false;
    if (!this.immersive) void this.leave();
  }

  /** 只给当前可操作的画面（或终端）绑定。切换标签时先解绑旧画面。 */
  bind(screen: HTMLElement, mode: ShortcutMode, notify?: (status: ShortcutStatus) => void) {
    this.unbind?.();
    if (mode === "local") return () => {};
    const doc = this.doc;
    const win = doc.defaultView!;
    const abort = new AbortController();
    const { signal } = abort;
    this.notify = notify;
    const blur = () => {
      this.focused = false;
      this.unlock();
    };
    const sync = () => {
      this.focused = !doc.hidden && doc.hasFocus() && screen.contains(doc.activeElement);
      this.syncLock();
    };
    // 画面会自动聚焦；只有用户真的点了它才能 requestFullscreen。鼠标在按下时、
    // 触摸在抬起时才有用户激活。RemoteInput 已经在按下时把焦点放到了画面上。
    const activate = (e: PointerEvent) => {
      if (e.type !== (e.pointerType === "mouse" ? "pointerdown" : "pointerup")) return;
      sync();
      if (!this.focused || this.immersive || this.request) return;
      if (!this.keyboard || !doc.documentElement.requestFullscreen) return this.report("failed");
      this.windowed = true;
      void this.enter();
    };
    if (mode === "focus") {
      screen.addEventListener("pointerdown", activate, { signal });
      screen.addEventListener("pointerup", activate, { signal });
    }
    screen.addEventListener("focusin", sync, { signal });
    screen.addEventListener("focusout", blur, { signal });
    win.addEventListener("focus", sync, { signal });
    win.addEventListener("blur", blur, { signal });
    win.addEventListener("pagehide", blur, { signal });
    doc.addEventListener("visibilitychange", sync, { signal });
    sync();
    this.unbind = () => {
      if (signal.aborted) return; // 旧标签晚到的清理不能释放另一个画面的锁
      abort.abort();
      this.unbind = undefined;
      this.notify = undefined;
      blur();
      this.releaseWindowed();
    };
    return this.unbind;
  }
}
