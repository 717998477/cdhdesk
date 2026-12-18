import { createElement, useLayoutEffect, useRef, type ComponentProps, type CSSProperties, type PointerEvent } from "react";
import { IconChevron } from "./Icons";

/**
 * 只在玻璃边沿折射背景。R/G 是圆角矩形内法线的两个分量，离开倒角后位移归零。
 * 两张小贴图随窗口缩放复用，不读取 DOM、照片或远程画面，也没有逐帧的画布循环。
 */
function bevel(width: number, height: number, radius: number) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return "";
  const map = ctx.createImageData(width, height);
  const inset = (v: number, size: number) => Math.max(radius - v, 0) - Math.max(v + radius - size, 0);
  for (let y = 0; y < height; ++y) {
    for (let x = 0; x < width; ++x) {
      const dx = inset(x + 0.5, width);
      const dy = inset(y + 0.5, height);
      const depth = Math.min(1, Math.hypot(dx, dy) / radius);
      const bend = 127 * depth ** 3 / radius;
      const i = (y * width + x) * 4;
      map.data[i] = 128 + dx * bend;
      map.data[i + 1] = 128 + dy * bend;
      map.data[i + 3] = 255;
    }
  }
  ctx.putImageData(map, 0, 0);
  return canvas.toDataURL();
}

const optics = typeof CSS !== "undefined" && CSS.supports("backdrop-filter", "url(#glass)") ? [
  { id: "pane", map: bevel(192, 352, 18), scale: 54 },
  { id: "track", map: bevel(320, 44, 19), scale: 34 },
] : [];

export function GlassOptics() {
  return (
    <svg className="optics" width="0" height="0" aria-hidden>
      <defs>
        {optics.map(({ id, map, scale }) => map && (
          <filter key={id} id={`glass-${id}`} x="0%" y="0%" width="100%" height="100%" colorInterpolationFilters="sRGB">
            <feImage href={map} preserveAspectRatio="none" width="100%" height="100%" result="normal" />
            <feDisplacementMap in="SourceGraphic" in2="normal" scale={scale} xChannelSelector="R" yChannelSelector="G" />
          </filter>
        ))}
      </defs>
    </svg>
  );
}

/** 标题栏和设置导航：只移动高光，不移动标签文字，也不影响拖动排序使用的坐标。 */
export function useGlassNav(selected: string) {
  const nav = useRef<HTMLElement>(null);
  const previous = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    const from = previous.current;
    const to = nav.current?.querySelector<HTMLElement>(".active") ?? null;
    previous.current = to;
    if (!to) return;
    const travel = from?.isConnected && from !== to;
    to.style.setProperty("--slide-x", `${travel ? from.offsetLeft - to.offsetLeft : 0}px`);
    to.style.setProperty("--slide-y", `${travel ? from.offsetTop - to.offsetTop : 0}px`);
    to.style.setProperty("--slide-width", String(travel && to.offsetWidth ? from.offsetWidth / to.offsetWidth : 1));
  }, [selected]);
  return nav;
}

const customSelect = typeof CSS !== "undefined" && CSS.supports("(appearance: base-select) and selector(select::picker(select))");

/** 图标只做装饰，打开列表、定位、键盘操作和表单提交都交给原生 select。 */
export function GlassSelect({ icon: Icon, children, onKeyDown, ...props }: ComponentProps<"select"> & { icon?: typeof IconChevron }) {
  return (
    <span className="glass-select">
      {Icon && <Icon size={18} />}
      <select {...props} onKeyDown={(event) => {
        // 第一次 Esc 只收起原生列表，不同时退出设置或关闭工具栏菜单。
        if (event.key === "Escape" && event.currentTarget.matches(":is(:open)")) event.stopPropagation();
        onKeyDown?.(event);
      }}>
        {/* 只截短收起时的长地址或设备名，展开仍可读到完整文字。 */}
        {customSelect && <button type="button">{createElement("selectedcontent", { className: "ellipsis" })}</button>}
        {children}
      </select>
      <IconChevron size={18} />
    </span>
  );
}

/** 保留原生 radio 的焦点、表单与方向键行为。拖动只移动透镜，松手时才提交选择。 */
export function LiquidChoices({ index, count, children, className = "", ...props }:
  ComponentProps<"fieldset"> & { index: number; count: number }) {
  const lens = useRef<HTMLSpanElement>(null);
  const drag = useRef<{ id: number; start: number; width: number; offset: number } | null>(null);
  const last = useRef(index);
  useLayoutEffect(() => {
    const distance = Math.abs(last.current - index);
    last.current = index;
    if (!distance || !matchMedia("(prefers-reduced-motion: no-preference)").matches) return;
    lens.current?.animate([
      { scale: "1 1" },
      { scale: `${1.13 + distance * 0.045} .88`, offset: 0.28 },
      { scale: ".96 1.04", offset: 0.72 },
      { scale: "1 1" },
    ], { duration: 410, easing: "ease-out" });
  }, [index]);

  const start = (e: PointerEvent<HTMLFieldSetElement>) => {
    if (props.disabled || e.button !== 0 || !e.isPrimary || index < 0) return;
    const input = (e.target as Element).closest("label")?.querySelector("input");
    if (input?.checked && input.getAttribute("aria-disabled") !== "true") {
      drag.current = { id: e.pointerId, start: e.clientX, width: lens.current!.offsetWidth, offset: 0 };
    }
  };
  const move = (e: PointerEvent<HTMLFieldSetElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId || !e.buttons) return;
    const dx = e.clientX - d.start;
    if (!e.currentTarget.hasPointerCapture(d.id)) {
      if (Math.abs(dx) < 4) return;
      e.currentTarget.setPointerCapture(d.id);
      e.currentTarget.classList.add("dragging");
    }
    d.offset = Math.max(-index, Math.min(count - 1 - index, dx / d.width));
    lens.current!.style.setProperty("--pull", `${d.offset * 100}%`);
  };
  const end = (e: PointerEvent<HTMLFieldSetElement>) => {
    // 触摸起始时 input 有隐式捕获；交给 fieldset 时冒泡的 lostpointercapture 不代表松手。
    if (e.type === "lostpointercapture" && e.target !== e.currentTarget) return;
    const d = drag.current;
    if (d?.id !== e.pointerId) return;
    drag.current = null;
    e.currentTarget.classList.remove("dragging");
    lens.current!.style.removeProperty("--pull");
    if (e.type !== "pointerup" || props.disabled || !d.offset) return;
    const target = e.currentTarget.querySelectorAll("input")[Math.round(index + d.offset)];
    target?.focus({ preventScroll: true });
    target?.click();
  };
  return (
    <fieldset {...props} className={`choices ${className}`}
      style={{ "--selected": index, "--count": count } as CSSProperties}
      onPointerDown={start} onPointerMove={move} onPointerUp={end} onPointerCancel={end} onLostPointerCapture={end}>
      {children}
      <span ref={lens} className="choice-lens" hidden={index < 0} aria-hidden />
    </fieldset>
  );
}
