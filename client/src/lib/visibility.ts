/** Windows 主窗口先隐藏创建。等 WebView2 真正画出内容再通知托盘，不等设备列表和服务器。 */
export async function reportFirstPaint(win: { isVisible(): Promise<boolean>; emit(event: string): Promise<void> }) {
  if (await win.isVisible()) return;
  if (globalThis.PerformanceObserver?.supportedEntryTypes?.includes("paint")) {
    await new Promise<void>((resolve) => {
      const observer = new PerformanceObserver((list) => {
        if (!list.getEntriesByName("first-contentful-paint").length) return;
        observer.disconnect();
        resolve();
      });
      // 查窗口状态期间可能已经绘制。
      observer.observe({ type: "paint", buffered: true });
    });
  }
  await win.emit("console-painted");
}

/** 桌面版的原生窗口。WebView 不一定把最小化反映到 document.hidden（特别是 WebView2）。 */
export interface VisibilityWindow {
  isMinimized(): Promise<boolean>;
  onResized(cb: () => void): Promise<() => void>;
  onFocusChanged(cb: () => void): Promise<() => void>;
}

/** 主窗口和每个弹出窗口单独观察。失焦不表示看不见，只用来重新询问系统。 */
export function watchVisibility(
  doc: Document,
  changed: (hidden: boolean) => void,
  native?: Promise<VisibilityWindow | null>,
): () => void {
  const abort = new AbortController();
  const { signal } = abort;
  let last: boolean | undefined;
  let minimized = false;
  const sync = () => {
    const hidden = doc.hidden || minimized;
    if (hidden === last || signal.aborted) return;
    last = hidden;
    changed(hidden);
  };
  doc.addEventListener("visibilitychange", sync, { signal });
  sync();

  // 先注册再查初值，避免注册期间窗口已经还原；只采用最后一次查询的结果。
  void native?.then(async (w) => {
    if (!w || signal.aborted) return;
    let generation = 0;
    const check = () => {
      const id = ++generation;
      // 查询失败时退回网页可见性，不能因为上次查到最小化就一直暂停。
      void w.isMinimized().catch(() => false).then((value) => {
        if (id !== generation || signal.aborted) return;
        minimized = value;
        sync();
      });
    };
    const listen = async (pending: Promise<() => void>) => {
      const off = await pending;
      if (signal.aborted) off();
      else signal.addEventListener("abort", off, { once: true });
    };
    await Promise.allSettled([listen(w.onResized(check)), listen(w.onFocusChanged(check))]);
    if (!signal.aborted) {
      doc.addEventListener("visibilitychange", check, { signal });
      check();
    }
  }).catch(() => {}); // 原生窗口不可用时仍有网页的可见性
  return () => abort.abort();
}
