import assert from "node:assert/strict";
import { test } from "node:test";
import { TOOLBAR_EDGES, watchToolbarEdge, type ToolbarEdge } from "../src/lib/toolbar.ts";

/** 独立窗口，工具栏只占所选边缘的中段。 */
function toolbar(edge: ToolbarEdge) {
  const win = Object.assign(new EventTarget(), { innerWidth: 1000, innerHeight: 600 });
  const doc = Object.assign(new EventTarget(), { defaultView: win });
  const [left, top, right, bottom] = {
    top: [200, 48, 800, 96], // 顶部另有 40 像素的刘海区域
    bottom: [200, 544, 800, 592],
    left: [8, 100, 116, 500],
    right: [884, 100, 992, 500],
  }[edge];
  let visible = false;
  const bar = {
    ownerDocument: doc,
    contains: () => false,
    classList: { contains: () => visible },
    getBoundingClientRect: () => ({ left, top, right, bottom }),
  } as unknown as HTMLElement;
  const stop = watchToolbarEdge(bar, edge, (v) => { visible = v; });
  const fire = (clientX: number, clientY: number, type = "pointermove", buttons = 0) => {
    const target = type === "mouseout" ? doc : win;
    target.dispatchEvent(Object.assign(new Event(type), { clientX, clientY, buttons }));
    return visible;
  };
  return { fire, win, stop };
}

test("悬浮条只从选定的边缘唤出，跨过间隙、靠近工具栏时不收起，移开后收起", () => {
  const points: Record<ToolbarEdge, [number, number, number, number]> = {
    // 热区里的点和移向工具栏时经过的点
    top: [500, 0, 500, 7],
    bottom: [500, 599, 500, 593],
    left: [0, 300, 7, 300],
    right: [999, 300, 993, 300],
  };
  for (const edge of TOOLBAR_EDGES) {
    const { fire, stop } = toolbar(edge);
    for (const other of TOOLBAR_EDGES) {
      const [x, y] = points[other];
      if (other !== edge) assert.equal(fire(x, y), false, `${edge} / ${other}`);
    }
    const [x, y, gapX, gapY] = points[edge];
    assert.equal(fire(x, y, "pointermove", 1), false, "拖动经过热区");
    assert.equal(fire(x, y), true, edge);
    assert.equal(fire(gapX, gapY), true, "间隙");
    assert.equal(fire(500, 300), false, "返回画面");
    assert.equal(fire(x, y, "pointerdown", 1), true, "触摸热区");
    assert.equal(fire(500, 300), false);
    stop();
    assert.equal(fire(x, y), false, "退出全屏后不再监听");
  }
});

test("右侧和底部热区随所在窗口的大小变化，只有顶部为系统菜单栏留出额外距离", () => {
  const right = toolbar("right");
  const bottom = toolbar("bottom");
  right.win.innerWidth = 1440;
  bottom.win.innerHeight = 900;
  assert.equal(right.fire(999, 300), false);
  assert.equal(right.fire(1439, 300), true);
  assert.equal(bottom.fire(500, 599), false);
  assert.equal(bottom.fire(500, 899), true);
  assert.equal(bottom.fire(500, 870, "mouseout"), false);
  const top = toolbar("top");
  assert.equal(top.fire(500, 30, "mouseout"), true);
  assert.equal(top.fire(500, 30, "mouseout", 1), false);
});
