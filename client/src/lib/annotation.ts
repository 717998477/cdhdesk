import type { Annotation, DisplayInfo } from "./api";

export type Tool = "pen" | "line" | "arrow" | "rectangle" | "ellipse";
type Point = [number, number];
type Bounds = Pick<DOMRect, "left" | "top" | "width" | "height">;
const MAX_POINTS = 2048;
const clamp = (n: number, max: number) => Math.max(0, Math.min(max, n));

/** 始终在起笔那块显示器的物理像素坐标系里构造形状。先归一化再算角度会拉歪箭头。 */
export class Stroke {
  readonly display: DisplayInfo;
  readonly width: number;
  readonly color: number;
  private tool: Tool;
  private points: Point[] = [];

  constructor(display: DisplayInfo, tool: Tool, color: number, thick: boolean) {
    this.display = display;
    this.tool = tool;
    this.color = color;
    const scale = Math.min(display.width, display.height) / 1080;
    this.width = Math.min(32, Math.max(2, Math.round(4 * scale)) * (thick ? 2 : 1));
  }

  add(x: number, y: number, rect: Bounds) {
    if (rect.width <= 0 || rect.height <= 0) return;
    const p: Point = [
      clamp((x - rect.left) / rect.width, 1) * (this.display.width - 1),
      clamp((y - rect.top) / rect.height, 1) * (this.display.height - 1),
    ];
    if (this.tool !== "pen") {
      this.points[this.points.length ? 1 : 0] = p;
      return;
    }
    const last = this.points.at(-1);
    if (last && Math.hypot(p[0] - last[0], p[1] - last[1]) < 0.5) return;
    // 很长的笔迹逐次抽稀，保留起点和最新位置，不截断也不拆成多次撤销。
    if (this.points.length >= MAX_POINTS) this.points = this.points.filter((_, i) => i % 2 === 0);
    this.points.push(p);
  }

  path(): Point[] {
    const [a, b] = this.points;
    if (!a) return [];
    if (this.tool === "pen") {
      if (b) return this.points;
      // 单击也能点出一个标记；有的系统不画零长度的线段。
      return [a, [a[0] + (a[0] < this.display.width / 2 ? 1 : -1), a[1]]];
    }
    if (!b) return [];
    const [x, y] = a;
    const dx = b[0] - x, dy = b[1] - y;
    const length = Math.hypot(dx, dy);
    if (length < 1) return [];
    switch (this.tool) {
      case "line": return [a, b];
      case "rectangle": return [a, [b[0], y], b, [x, b[1]], a];
      case "ellipse": return Array.from({ length: 97 }, (_, i) => {
        const angle = i * Math.PI / 48;
        return [x + dx * (1 + Math.cos(angle)) / 2, y + dy * (1 + Math.sin(angle)) / 2];
      });
      case "arrow": {
        const f = Math.min(0.45, 5 * this.width / length);
        const wing = (side: number): Point => [
          clamp(b[0] - (dx + side * dy * 0.55) * f, this.display.width - 1),
          clamp(b[1] - (dy - side * dx * 0.55) * f, this.display.height - 1),
        ];
        return [a, b, wing(1), b, wing(-1)];
      }
    }
  }

  finish(): Annotation | null {
    const points = this.path();
    if (points.length < 2) return null;
    const unit = (v: number, size: number) => Math.round(clamp(v / Math.max(1, size - 1), 1) * 65535);
    return {
      type: "stroke", display: this.display.index, width: this.width, color: this.color,
      points: points.map(([x, y]) => [unit(x, this.display.width), unit(y, this.display.height)]),
    };
  }
}
