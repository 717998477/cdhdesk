import assert from "node:assert/strict";
import { test } from "node:test";
import { Stroke } from "../src/lib/annotation.ts";

const display = { index: 2, name: "D", width: 1920, height: 1080, x: -1920, y: 50, primary: false };
const rect = { left: 100, top: -40, width: 960, height: 540 };

test("标注按起笔屏幕的实际画面缩放，越界截到本屏边缘", () => {
  const stroke = new Stroke(display, "line", 0xff0022, true);
  stroke.add(580, 230, rect);
  assert.equal(stroke.finish(), null);
  stroke.add(800, 320, rect);
  stroke.add(-100, 2000, rect);
  assert.deepEqual(stroke.finish(), {
    type: "stroke", display: 2, width: 8, color: 0xff0022, points: [[32768, 32768], [0, 65535]],
  });
});

test("斜箭头的两翼在被控端等长，反向拖出的框和椭圆闭合", () => {
  const path = (tool: "arrow" | "ellipse" | "rectangle") => {
    const stroke = new Stroke(display, tool, 0x123456, false);
    stroke.add(940, 420, rect);
    stroke.add(200, 20, rect);
    return stroke.path();
  };
  const [start, tip, a, back, b] = path("arrow");
  assert.deepEqual(back, tip);
  const len = ([x, y]: number[]) => Math.hypot(x - tip[0], y - tip[1]);
  assert.ok(len(a) > 0 && Math.abs(len(a) - len(b)) < 0.001);
  assert.deepEqual(path("rectangle"), [start, [tip[0], start[1]], tip, [start[0], tip[1]], start]);
  const ellipse = path("ellipse");
  assert.ok(Math.abs(ellipse.at(-1)![1] - ellipse[0][1]) < 0.001);
  assert.ok(ellipse.every(([x, y]) => x >= tip[0] - 0.001 && x <= start[0] && y >= tip[1] - 0.001 && y <= start[1]));
});

test("画笔可以单击点出标记，超长手绘保留首尾并限制为一笔", () => {
  const stroke = new Stroke(display, "pen", 0xff0022, false);
  stroke.add(100, -40, rect);
  assert.equal(stroke.path().length, 2);
  for (let i = 0; i < 10000; i++) stroke.add(200 + i % 600, 50 + i % 100, rect);
  stroke.add(1060, 500, rect);
  const mark = stroke.finish();
  assert.ok(mark?.type === "stroke");
  assert.ok(mark.points.length <= 2048);
  assert.deepEqual(mark.points[0], [0, 0]);
  assert.deepEqual(mark.points.at(-1), [65535, 65535]);
});
