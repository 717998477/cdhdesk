/** 全屏悬浮条停靠的屏幕边缘，主窗口和弹出窗口共用。 */
export const TOOLBAR_EDGES = ["top", "bottom", "left", "right"] as const;
export type ToolbarEdge = (typeof TOOLBAR_EDGES)[number];

/** 和 .hot-edge 的厚度一致 */
const HOT_EDGE = 6;
/** 顶端可能还有常驻菜单栏或刘海，鼠标移出网页时留出这部分高度。 */
const LEAVE_TOP = 48;
/** 跨过热区与工具栏之间的空隙时不要收起 */
const KEEP_NEAR = 32;

/**
 * 只在指针明确移开时收起，不能只用 :hover：macOS 菜单栏滑下来盖住网页时也会失去悬停。
 * 弹出窗口和主窗口的大小可能不同，坐标都以工具栏所在窗口为准。
 */
export function watchToolbarEdge(bar: HTMLElement, edge: ToolbarEdge, show: (visible: boolean) => void) {
  const doc = bar.ownerDocument;
  const win = doc.defaultView!;
  const distance = (e: MouseEvent) => {
    switch (edge) {
      case "top": return e.clientY;
      case "bottom": return win.innerHeight - e.clientY;
      case "left": return e.clientX;
      case "right": return win.innerWidth - e.clientX;
    }
  };
  const onPointer = (e: PointerEvent) => {
    // 拖动远程窗口经过热区时不弹出；触摸屏点一下也能唤出。
    const trigger = (!e.buttons || e.type === "pointerdown") && distance(e) <= HOT_EDGE;
    if (trigger || (e.target !== win && bar.contains(e.target as Node))) {
      show(true);
    } else if (bar.classList.contains("revealed")) {
      const r = bar.getBoundingClientRect();
      // 顶部到工具栏之间可能有刘海留出的黑边（--fullscreen-top），跨过它时仍保持显示。
      const nearX = e.clientX >= r.left - KEEP_NEAR && e.clientX <= r.right + KEEP_NEAR;
      const nearY = (edge === "top" || e.clientY >= r.top - KEEP_NEAR) && e.clientY <= r.bottom + KEEP_NEAR;
      if (!nearX || !nearY) show(false);
    }
  };
  const onLeave = (e: MouseEvent) => {
    if (e.relatedTarget) return;
    show(!e.buttons && distance(e) <= (edge === "top" ? LEAVE_TOP : HOT_EDGE));
  };
  win.addEventListener("pointermove", onPointer);
  win.addEventListener("pointerdown", onPointer);
  doc.addEventListener("mouseout", onLeave);
  return () => {
    win.removeEventListener("pointermove", onPointer);
    win.removeEventListener("pointerdown", onPointer);
    doc.removeEventListener("mouseout", onLeave);
  };
}
