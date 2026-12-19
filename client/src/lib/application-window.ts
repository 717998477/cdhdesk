// 桌面版的应用弹窗：本机管理位置，远端决定应用内容和真实窗口大小。
// 不能用视频分辨率调整本机窗口：编码器会取偶数、降分辨率，网络也可能改变画质。
import type { AppWindow, AppWindowAction } from "./api";
import type { Area } from "./enhance";

/** 容许 DPI 和工作区等比限制产生的一个像素误差。 */
function sameShape({ w, h }: Area, { width, height }: AppWindow) {
  return Math.abs(w * height - h * width) <= width + height;
}

export class ApplicationWindow {
  private remote: AppWindow;
  private area: Area | null;
  private readonly local: (action: AppWindowAction) => void;
  private readonly resizeRemote: (size: [number, number]) => boolean;
  private settling?: ReturnType<typeof setTimeout>;
  private waiting?: ReturnType<typeof setTimeout>;
  /** 系统设置相同尺寸时没有 resize 通知，标记也要能自行失效。 */
  private fittingUntil = 0;

  constructor(
    remote: AppWindow,
    area: Area | null,
    local: (action: AppWindowAction) => void,
    resizeRemote: (size: [number, number]) => boolean,
  ) {
    this.remote = remote;
    this.area = area;
    this.local = local;
    this.resizeRemote = resizeRemote;
    if (remote.frame?.maximized || (area && !sameShape(area, remote))) this.fitRemote();
  }

  /** RemoteInput 只拦截真正的拖动，单击和双击仍交给远端。 */
  hit(x: number, y: number, alt: boolean) {
    if (alt) return true;
    const { width, height, frame } = this.remote;
    const px = x * width, py = y * height;
    if (frame?.drag.length) {
      return py < frame.captionHeight && frame.drag.some(([l, r]) => l <= px && px < r);
    }
    // WebView 自绘标题栏可能全报 HTCLIENT。和旧端一样在顶部兜底，按远端 DPI
    // 留出两侧的菜单和窗口按钮；即使是小窗口也保留中间一段。
    const caption = frame?.captionHeight || 30;
    const inset = Math.min(width / 3, caption * 4.5);
    return py < Math.min(caption, height / 4) && inset <= px && px < width - inset;
  }

  start() { this.local({ type: "drag" }); }

  minimize() {
    this.cancel();
    this.local({ type: "minimize" });
  }

  /** 最小化期间对方仍可能改变布局，本地系统那时不接受改尺寸。 */
  restored(area: Area | null) {
    this.cancel();
    this.area = area;
    if (area && !sameShape(area, this.remote)) this.fitRemote();
  }

  /** 应用自己改变了大小（包括双击标题栏、最大化、还原）。不把读回值再发回去。 */
  update(next: AppWindow) {
    const old = this.remote;
    this.remote = next;
    const zoomChanged = !!old.frame?.maximized !== !!next.frame?.maximized;
    if (!zoomChanged && old.width === next.width && old.height === next.height) return;
    if (!zoomChanged && this.settling !== undefined) return; // 还在拖边框，等最后一次
    const reply = this.waiting !== undefined;
    this.cancel();
    // 对方工作区较小时，会按请求的宽高比调整。不要把本地窗口也缩回去。
    if (!zoomChanged && reply && this.area && sameShape(this.area, next)) return;
    this.fitRemote();
  }

  private fitRemote() {
    const { width, height, frame } = this.remote;
    this.fit([width, height], !!frame?.maximized);
  }

  private fit(size: [number, number], maximized: boolean) {
    this.fittingUntil = performance.now() + 500;
    this.local({ type: "fit", size, maximized });
  }

  /** 只在用户停止拖动后改一次远端尺寸，避免每个指针事件都重建采集纹理和编码器。 */
  resized(area: Area | null) {
    if (!area || !area.w || !area.h) return;
    const previous = this.area;
    this.area = area;
    if (previous && previous.w === area.w && previous.h === area.h) return;
    if (!previous) {
      this.restored(area);
      return;
    }
    // 系统还原再设大小，可能先回报一次中间尺寸。保留标记直到尺寸稳定。
    const fittingUntil = this.fittingUntil;
    const fitting = fittingUntil > performance.now();
    this.cancel();
    if (fitting && sameShape(area, this.remote)) return;
    this.fittingUntil = fittingUntil;
    this.settling = setTimeout(() => {
      this.settling = undefined;
      this.fittingUntil = 0;
      const { width, height, frame } = this.remote;
      // 旧版本、固定大小和不接受改大小的程序：让外框回到画面的比例，不裁剪也不留黑边。
      const snap = () => {
        this.waiting = undefined;
        if (sameShape(area, this.remote)) return;
        const byWidth = Math.abs(area.w - previous.w) / width >= Math.abs(area.h - previous.h) / height;
        const scale = byWidth ? area.w / width : area.h / height;
        this.fit([Math.round(width * scale), Math.round(height * scale)], false);
      };
      if (!fitting && frame?.resizable && !frame.maximized && this.resizeRemote([area.w, area.h])) {
        this.waiting = setTimeout(snap, 1500);
      } else snap();
    }, 160);
  }

  cancel() {
    clearTimeout(this.settling);
    clearTimeout(this.waiting);
    this.settling = this.waiting = undefined;
    this.fittingUntil = 0;
  }
}
