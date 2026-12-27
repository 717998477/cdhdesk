import assert from "node:assert/strict";
import { test } from "node:test";
import { TOOLBAR_EDGES, watchToolbarEdge, type ToolbarEdge } from "../src/lib/toolbar.ts";

/** 模拟浏览器的命中目标。窗口模式下，画面上方另有一行 40px 的标签。 */
function toolbar(edge: ToolbarEdge, fullscreen = false) {
  const win = new EventTarget();
  const doc = Object.assign(new EventTarget(), { defaultView: win });
  const [left, top, right, bottom] = {
    top: [200, 48, 800, 96],
    bottom: [200, 544, 800, 592],
    left: [8, 100, 116, 500],
    right: [884, 100, 992, 500],
  }[edge];
  const handle = {
    dataset: { edge },
    getBoundingClientRect: () => ({ left: 444, right: 556 }),
  } as unknown as HTMLElement;
  const button = {};
  let visible = false;
  let measurements = 0;
  const bar = {
    ownerDocument: doc,
    contains: (target: unknown) => target === button,
    getBoundingClientRect: () => { measurements++; return { left, top, right, bottom }; },
  } as unknown as HTMLElement;
  const stop = watchToolbarEdge(bar, handle, fullscreen, (v) => { visible = v; });
  const fire = (clientX: number, clientY: number, target: object = win, type = "pointermove", buttons = 0) => {
    const event = Object.assign(new Event(type), { clientX, clientY, buttons });
    Object.defineProperty(event, "target", { value: target });
    (type === "mouseout" ? doc : win).dispatchEvent(event);
    return visible;
  };
  return { fire, handle, button, stop, measurements: () => measurements };
}

test("只有短线响应悬停和触摸，跨过间隙、使用工具栏时保持展开，移开后收起", () => {
  const points: Record<ToolbarEdge, [number, number, number, number]> = {
    top: [500, 41, 500, 47],
    bottom: [500, 599, 500, 593],
    left: [0, 300, 7, 300],
    right: [999, 300, 993, 300],
  };
  for (const edge of TOOLBAR_EDGES) {
    const { fire, stop, handle, button } = toolbar(edge);
    const [x, y, gapX, gapY] = points[edge];
    assert.equal(fire(x, y, handle, "pointermove", 1), false, "拖动经过短线");
    assert.equal(fire(x, y, handle), true, edge);
    assert.equal(fire(gapX, gapY), true, "间隙");
    assert.equal(fire(500, 300, button), true, "工具栏的菜单");
    assert.equal(fire(500, 300), false, "返回画面");
    assert.equal(fire(x, y, handle, "pointerdown", 1), true, "触摸短线");
    assert.equal(fire(gapX, gapY, {}, "pointerdown", 1), false, "点到外面即收起");
    stop();
    assert.equal(fire(x, y, handle), false, "离开会话后不再监听");
  }
});

test("标签栏、画面边角、远端捕获的拖动都不会唤出工具栏，隐藏时不测量布局", () => {
  const { fire, handle, measurements, stop } = toolbar("top");
  assert.equal(fire(500, 20), false);
  assert.equal(fire(500, 20, {}, "pointerdown", 1), false);
  assert.equal(fire(999, 40), false);
  assert.equal(fire(500, 41, {}, "pointermove", 1), false);
  assert.equal(fire(500, 0, {}, "mouseout"), false);
  assert.equal(measurements(), 0);
  assert.equal(fire(500, 41, handle), true);
  assert.equal(fire(500, 20), false);
  stop();
});

test("只有全屏顶部为系统菜单栏留出额外距离，各窗口互不干扰", () => {
  const top = toolbar("top", true);
  const other = toolbar("left", true);
  assert.equal(top.fire(100, 30, {}, "mouseout"), false);
  assert.equal(top.fire(500, 30, {}, "mouseout"), true);
  assert.equal(other.fire(500, 30, {}, "mouseout"), false);
  assert.equal(top.fire(500, 30, {}, "mouseout", 1), false);
  top.stop();
  other.stop();
});
