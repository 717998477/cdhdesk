/** 已按画面的显示比例缩放过的光标，热点和大小都是 CSS 像素。 */
export interface CursorShape {
  url: string;
  hx: number;
  hy: number;
}

export type Cursor = "default" | "none" | CursorShape;
type Point = Pick<MouseEvent, "clientX" | "clientY">;

// 还没有收到形状，或桌面模式下对方隐藏了光标：软件光标也要有一支看得见的箭头。
const ARROW: CursorShape = {
  url: `data:image/svg+xml,${encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="24"><path d="M2 2v18l5-5 4 8 4-2-4-8h7Z" fill="white" stroke="black" stroke-width="1.5" stroke-linejoin="round"/></svg>',
  )}`,
  hx: 2, hy: 2,
};

/**
 * 每个画面（含弹出窗口）一份。通常交给系统画；一些显卡全屏时指针图像会停在原地，
 * 可改为在画面上方跟随本机鼠标绘制。不等网络、视频帧或 React，也不改变发给对方的输入。
 */
export class LocalCursor {
  private readonly screen: HTMLElement;
  private shape: Cursor | null = null;
  private software = false;
  private image: HTMLImageElement | null = null;
  private at: Point | null = null;
  private ui: CursorShape | null = null;
  private root: HTMLElement | null = null;
  private events?: AbortController;

  constructor(screen: HTMLElement) {
    this.screen = screen;
  }

  /** 画面和工具栏是同级节点。窗口模式也记住全屏按钮上的位置，进入全屏前就能接手。 */
  attach(root: HTMLElement) {
    this.detach();
    this.root = root;
    const doc = root.ownerDocument;
    this.events = new AbortController();
    const { signal } = this.events;
    const move = (e: PointerEvent) => {
      if (e.pointerType === "pen") return this.leave();
      if (e.pointerType !== "mouse" || doc.pointerLockElement) return;
      const el = e.target as Element;
      if (this.screen.contains(el)) {
        // 标注等暂停控制期间 RemoteInput 不处理移动。仍要记住画面上的位置，
        // 否则按 Esc 或对方撤回标注时会在上一个工具按钮处恢复光标。
        if (!this.software) this.move({ clientX: e.clientX, clientY: e.clientY });
        return;
      }
      const hand = el.closest('button:enabled, a[href], label, [role="button"], input:enabled, select:enabled');
      this.update({ clientX: e.clientX, clientY: e.clientY }, hand ? HAND : ARROW);
    };
    for (const type of ["pointerover", "pointermove", "pointerdown"] as const) {
      root.addEventListener(type, move, { capture: true, passive: true, signal });
    }
    const leave = (e: PointerEvent) => { if (e.pointerType === "mouse") this.leave(); };
    root.addEventListener("pointerleave", leave, { signal });
    root.addEventListener("pointercancel", leave, { signal });
    doc.addEventListener("pointerlockchange", () => {
      if (doc.pointerLockElement && this.ui) this.leave();
    }, { signal });
  }

  detach() {
    this.events?.abort();
    this.events = undefined;
    this.leave();
    this.root = null;
  }

  set(shape: Cursor, software: boolean) {
    if (this.shape === shape && this.software === software) return;
    this.shape = shape;
    this.software = software;
    this.render();
  }

  /** 拖动时事件目标固定在画面上，只有绘制按实际命中位置切换，按键仍交给原来的画面。 */
  move(at: Point, dragging = false) {
    if (dragging && this.software && this.root) {
      const hit = this.screen.ownerDocument.elementFromPoint(at.clientX, at.clientY);
      if (!hit || !this.root.contains(hit)) return this.leave();
      if (!this.screen.contains(hit)) return this.update(at, ARROW);
    }
    this.update(at, null);
  }

  /** 只记坐标，不持有事件。对方换光标或解除隐藏时，鼠标没动也能在原位显示。 */
  private update(at: Point, ui: CursorShape | null) {
    const changed = this.ui !== ui;
    this.ui = ui;
    this.at = at;
    if (!this.software) return;
    if (changed || (!this.image && this.shape !== "none")) this.render();
    else if (this.image) this.position(this.image, at);
  }

  /** 边缘滚动推回系统指针的异步结果可能晚于 pointerleave，不能把光标重新画出来。 */
  repoint(at: Point, dragging = false) {
    if (this.at && (!this.ui || dragging)) this.move(at, dragging);
  }

  leave(next?: EventTarget | null) {
    // 从画面到工具栏由同一个光标接手，不在 pointerleave 和 pointerover 之间露出系统指针。
    if (next && "nodeType" in next && this.root?.contains(next as Node)) return;
    this.at = null;
    this.ui = null;
    if (this.image) this.render();
  }

  private render() {
    const { screen, at } = this;
    const shape = this.software && this.ui ? this.ui : this.shape;
    if (!shape) return;
    if (!this.software || !at || shape === "none") {
      if (this.image) {
        this.image.remove();
        this.image = null;
        this.root?.removeAttribute("data-software-session");
      }
      // 还不知道指针位置时不藏系统指针（例如刚切回窗口）。
      screen.style.cursor = typeof shape === "string" ? shape
        : this.software ? "default" : `url(${shape.url}) ${shape.hx} ${shape.hy}, default`;
      return;
    }
    // 远端像素只能在画面层里显示。切换层时不用旧 img，避免新图片解码前露出上一张。
    const icon = shape === "default" ? ARROW : shape;
    const layer = icon === ARROW || icon === HAND ? screen.ownerDocument.body : screen;
    if (this.image && this.image.parentElement !== layer) {
      this.image.remove();
      this.image = null;
    }
    const { url, hx, hy } = icon;
    const img = this.image ?? screen.ownerDocument.createElement("img");
    if (img.src !== url) img.src = url;
    img.style.left = `${-hx}px`;
    img.style.top = `${-hy}px`;
    if (!this.image) {
      img.className = "software-cursor";
      img.alt = "";
      img.draggable = false;
      layer.appendChild(img);
      this.image = img;
      this.root?.setAttribute("data-software-session", "");
      screen.style.cursor = "none";
    }
    this.position(img, at);
  }

  private position(img: HTMLImageElement, at: Point) {
    img.style.transform = `translate3d(${at.clientX}px, ${at.clientY}px, 0)`;
  }
}

const HAND: CursorShape = {
  url: `data:image/svg+xml,${encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="26" viewBox="0 0 24 26"><path fill="white" stroke="#111" stroke-width="1.4" stroke-linejoin="round" d="M7 14V3a2 2 0 0 1 4 0v7a1.9 1.9 0 0 1 3.8 0v1a1.9 1.9 0 0 1 3.8.4v1a1.8 1.8 0 0 1 3.5.7v3.3c0 3.3-2 5.2-2 7.5H9c0-3.3-6.9-8-7-10.2-.1-1.8 1.8-2.4 3.1-1.2Z"/><path d="M11 10v4m3.8-4v4m3.8-3v3" stroke="#111" stroke-linecap="round"/></svg>'
  )}`,
  hx: 9, hy: 1,
};
