// 界面主线程卡顿探针（0.6.26）。
//
// 0.6.25 的日志：拖动远程窗口时，每条输入命令从主线程发出到进控制端队列只要 1 ms，
// 但约 30 条 pointermove 全挤在同一瞬间成批到达（其余时间一条没有）——说明卡在界面主线程
// 或者浏览器的帧 / 事件派发这一层，不在传输上。这里直接量主线程自己：
//   raf  —— 相邻两次 requestAnimationFrame 回调之间最长的间隔（毫秒）：帧 / 合成被停住就会很大；
//   tlag —— 100 ms 定时器最长迟到多久（毫秒）：主线程被占住、或者页面被当成 hidden 被浏览器节流；
//   long —— PerformanceObserver 的 longtask 里最长的一个（毫秒）；
//   pgap —— JS 这边相邻两次收到 pointermove 之间最长的间隔（毫秒，在 input.ts 里记）；
//   hid  —— 页面变成 hidden 的次数。
// 这些数随下一条输入命令捎给控制端（session.ts），显示在控制端 `ctlw:` 行里。
// 纯诊断：不影响任何逻辑，出错就静默跳过。

const stat = { raf: 0, tlag: 0, long: 0, pgap: 0, hid: 0 };
let started = false;
let lastRaf = 0;
let lastPtr = 0;

export function startUiProbe(): void {
  if (started) return;
  started = true;
  if (typeof requestAnimationFrame === "function") {
    const frame = (now: number) => {
      if (lastRaf) stat.raf = Math.max(stat.raf, Math.round(now - lastRaf));
      lastRaf = now;
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  }
  if (typeof setInterval === "function") {
    let last = performance.now();
    setInterval(() => {
      const now = performance.now();
      stat.tlag = Math.max(stat.tlag, Math.round(now - last - 100));
      last = now;
    }, 100);
  }
  try {
    const obs = new PerformanceObserver((list) => {
      for (const e of list.getEntries()) stat.long = Math.max(stat.long, Math.round(e.duration));
    });
    obs.observe({ entryTypes: ["longtask"] });
  } catch {
    // 不支持 longtask 就不量
  }
  if (typeof document !== "undefined") {
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) stat.hid++;
    });
    if (document.hidden) stat.hid++;
  }
}

/** input.ts 每收到一个 pointermove 调一次 */
export function pointerEvent(): void {
  const now = performance.now();
  if (lastPtr) stat.pgap = Math.max(stat.pgap, Math.round(now - lastPtr));
  lastPtr = now;
}

/** 取出自上次以来的最大值 / 次数并清零 */
export function uiProbe(): { raf: number; tlag: number; long: number; pgap: number; hid: number } {
  const out = {
    raf: stat.raf,
    tlag: Math.max(0, stat.tlag),
    long: stat.long,
    pgap: stat.pgap,
    hid: stat.hid,
  };
  stat.raf = 0;
  stat.tlag = 0;
  stat.long = 0;
  stat.pgap = 0;
  stat.hid = 0;
  return out;
}

if (typeof window !== "undefined") startUiProbe();