import { api, type ExtensionResolution } from "./api";
import { screenResolution } from "./connection-form";

export async function localScreen() {
  return (await api.frame?.monitorSize().catch(() => null)) ?? screenResolution();
}

/** 拖到另一块显示器、系统旋转时重新读屏幕像素，不根据窗口宽高判方向。 */
export function watchLocalScreen(update: (size: ExtensionResolution) => void) {
  let timer: number;
  let revision = 0;
  const refresh = () => {
    const current = ++revision;
    clearTimeout(timer);
    timer = window.setTimeout(async () => {
      const size = await localScreen();
      if (current === revision && size.width > 0 && size.height > 0) update(size);
    }, 150);
  };
  refresh();
  const unlisten = api.frame?.onMoved(refresh);
  window.addEventListener("resize", refresh);
  window.addEventListener("focus", refresh);
  window.screen.orientation?.addEventListener("change", refresh);
  return () => {
    revision++;
    clearTimeout(timer);
    unlisten?.();
    window.removeEventListener("resize", refresh);
    window.removeEventListener("focus", refresh);
    window.screen.orientation?.removeEventListener("change", refresh);
  };
}
