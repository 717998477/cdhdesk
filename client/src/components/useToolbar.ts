import { useLayoutEffect, useRef } from "react";

/** 旧 WebView 没有 focusgroup：Tab 只停一次，方向键沿停靠方向走。弹出菜单自己管理焦点。 */
export function useToolbar() {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const bar = ref.current!;
    if ("focusGroup" in bar) return;
    const win = bar.ownerDocument.defaultView!;
    let buttons: HTMLButtonElement[] = [];
    let active: HTMLButtonElement | undefined;
    const activate = (button: HTMLButtonElement | undefined) => {
      active = button;
      for (const b of buttons) b.tabIndex = b === active ? 0 : -1;
    };
    const refresh = () => {
      buttons = Array.from(bar.querySelectorAll<HTMLButtonElement>("button:not(:disabled, .popover *)"));
      activate(active && buttons.includes(active) ? active : buttons[0]);
    };
    refresh();
    // 连上后可能出现新的显示器、手柄等按钮。
    const observer = new win.MutationObserver(refresh);
    observer.observe(bar, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
    const focus = (e: FocusEvent) => {
      const button = e.target as HTMLButtonElement;
      if (buttons.includes(button)) activate(button);
    };
    const key = (e: KeyboardEvent) => {
      const i = buttons.indexOf(e.target as HTMLButtonElement);
      if (i < 0 || e.altKey || e.metaKey || e.ctrlKey) return;
      const vertical = bar.getAttribute("aria-orientation") === "vertical";
      const step = !vertical && win.getComputedStyle(bar).direction === "rtl" ? -1 : 1;
      const n = buttons.length;
      const next = e.key === "Home" ? 0 : e.key === "End" ? n - 1
        : e.key === (vertical ? "ArrowDown" : "ArrowRight") ? (i + n + step) % n
        : e.key === (vertical ? "ArrowUp" : "ArrowLeft") ? (i + n - step) % n : -1;
      if (next < 0) return;
      e.preventDefault();
      buttons[next].focus();
    };
    bar.addEventListener("focusin", focus);
    bar.addEventListener("keydown", key);
    return () => {
      observer.disconnect();
      bar.removeEventListener("focusin", focus);
      bar.removeEventListener("keydown", key);
    };
  }, []);
  return ref;
}
