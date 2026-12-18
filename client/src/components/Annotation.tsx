import { useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { createPortal } from "react-dom";
import { Stroke, type Tool } from "../lib/annotation";
import { useT } from "../lib/i18n";
import type { RemoteSession } from "../lib/session";
import {
  IconArrow, IconClose, IconEllipse, IconLine, IconPencil, IconRectangle, IconToolbar, IconTrash, IconUndo,
} from "./Icons";

const TOOLS = { pen: IconPencil, line: IconLine, arrow: IconArrow, rectangle: IconRectangle, ellipse: IconEllipse };
const COLORS = { red: 0xff4254, yellow: 0xffd33d, green: 0x32da83, blue: 0x38baff };
type Color = keyof typeof COLORS;
type Props = { s: RemoteSession; screen: HTMLElement };

export function AnnotationToggle({ s, screen }: Props) {
  const t = useT();
  if (!s.canAnnotate) return null;
  return (
    <button type="button" className="tb-btn icon" aria-pressed={s.annotating}
      title={t("annotation.title")} aria-label={t("annotation.title")}
      onClick={() => {
        s.setAnnotating(!s.annotating);
        screen.focus({ preventScroll: true });
      }}>
      <IconPencil size={17} />
    </button>
  );
}

/** 没有原生 focusgroup 的 WebView：Tab 只停一次，左右键在各组之间移动。 */
function useToolbar() {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const bar = ref.current!;
    if ("focusGroup" in bar) return;
    const buttons = Array.from(bar.querySelectorAll("button"));
    const activate = (index: number) => buttons.forEach((b, i) => b.tabIndex = i === index ? 0 : -1);
    activate(0);
    const focus = (e: FocusEvent) => activate(buttons.indexOf(e.target as HTMLButtonElement));
    const key = (e: KeyboardEvent) => {
      const i = buttons.indexOf(e.target as HTMLButtonElement);
      const n = buttons.length;
      const step = getComputedStyle(bar).direction === "rtl" ? -1 : 1;
      const next = e.key === "Home" ? 0 : e.key === "End" ? n - 1
        : e.key === "ArrowRight" ? (i + n + step) % n : e.key === "ArrowLeft" ? (i + n - step) % n : -1;
      if (next < 0) return;
      e.preventDefault();
      buttons[next].focus();
    };
    bar.addEventListener("focusin", focus);
    bar.addEventListener("keydown", key);
    return () => {
      bar.removeEventListener("focusin", focus);
      bar.removeEventListener("keydown", key);
    };
  }, []);
  return ref;
}

/** 主窗口和独立显示器各有一个画板。浮条不在画面里，缩放或滚动时不会跟着走。 */
export function AnnotationPanel({ s, screen }: Props) {
  const t = useT();
  const [tool, setTool] = useState<Tool>("pen");
  const [color, setColor] = useState<Color>("red");
  const [thick, setThick] = useState(false);
  const [top, setTop] = useState(false);
  const bar = useToolbar();
  const generation = s.annotationGeneration;
  const exit = () => {
    s.setAnnotating(false);
    screen.focus({ preventScroll: true });
  };
  const move = t(top ? "annotation.bottom" : "annotation.top");
  const separator = <span className="tb-sep" role="separator" aria-orientation="vertical" />;
  return (
    <>
      {createPortal(
        <DrawingSurface key={generation} s={s} screen={screen} generation={generation}
          tool={tool} color={COLORS[color]} thick={thick} />, screen,
      )}
      <div ref={bar} className={`annotation-tools ${top ? "top" : ""}`} role="toolbar"
        aria-label={t("annotation.title")} {...{ focusgroup: "toolbar wrap" }}>
        <div role="group" aria-label={t("annotation.tool")}>
          {(Object.keys(TOOLS) as Tool[]).map((name) => {
            const Icon = TOOLS[name];
            const label = t(`annotation.${name}`);
            return (
              <button key={name} type="button" className="tb-btn icon" aria-pressed={tool === name}
                aria-label={label} title={label} onClick={() => setTool(name)}>
                <Icon />
              </button>
            );
          })}
        </div>
        {separator}
        <div role="group" aria-label={t("annotation.color")}>
          {(Object.keys(COLORS) as Color[]).map((name) => (
            <button key={name} type="button" className="tb-btn icon" aria-pressed={color === name}
              aria-label={t(`annotation.${name}`)} title={t(`annotation.${name}`)} onClick={() => setColor(name)}>
              <span className="ink-color" style={{ background: `#${COLORS[name].toString(16)}` }} />
            </button>
          ))}
          <button type="button" className="tb-btn icon" aria-pressed={thick} aria-label={t("annotation.thick")}
            title={t("annotation.thick")} onClick={() => setThick(!thick)}>
            <IconLine strokeWidth={5} />
          </button>
        </div>
        {separator}
        <div role="group" aria-label={t("annotation.edit")}>
          <button type="button" className="tb-btn icon" aria-label={t("annotation.undo")} title={t("annotation.undo")}
            aria-keyshortcuts="Control+Z Meta+Z" onClick={() => s.annotate(generation, { type: "undo" })}><IconUndo /></button>
          <button type="button" className="tb-btn icon" aria-label={t("annotation.clear")} title={t("annotation.clear")}
            onClick={() => s.annotate(generation, { type: "clear" })}><IconTrash /></button>
          <button type="button" className="tb-btn icon" aria-label={move} title={move}
            onClick={() => setTop(!top)}><IconToolbar edge={top ? "bottom" : "top"} /></button>
          <button type="button" className="tb-btn" title={t("annotation.exitHint")} onClick={exit}>
            <IconClose size={16} />{t("annotation.exit")}
          </button>
        </div>
      </div>
    </>
  );
}

/** 拖动只画本地预览，松开时提交一笔。之后看到的是真正从远端桌面采集回来的笔迹。 */
function DrawingSurface({ s, screen, generation, tool, color, thick }: Props & {
  generation: number; tool: Tool; color: number; thick: boolean;
}) {
  const drag = useRef<{ id: number; canvas: HTMLCanvasElement; stroke: Stroke } | null>(null);
  const [preview, setPreview] = useState<React.ReactNode>(null);
  const cancel = () => {
    drag.current = null;
    setPreview(null);
  };
  useLayoutEffect(() => {
    const doc = screen.ownerDocument;
    const key = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || doc.querySelector(".popover, dialog[open]")) return;
      const undo = (e.ctrlKey || e.metaKey) && !e.shiftKey && e.code === "KeyZ";
      if (!undo && e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      if (e.repeat && !undo) return;
      if (drag.current) cancel();
      else if (undo) s.annotate(generation, { type: "undo" });
      else s.setAnnotating(false);
    };
    doc.addEventListener("keydown", key);
    doc.defaultView?.addEventListener("blur", cancel);
    return () => {
      doc.removeEventListener("keydown", key);
      doc.defaultView?.removeEventListener("blur", cancel);
    };
  }, [s, screen, generation]);

  const sample = (e: PointerEvent, finish = false) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const { canvas, stroke } = d;
    const rect = canvas.getBoundingClientRect();
    if (canvas.parentElement !== screen || rect.width <= 0 || rect.height <= 0) return cancel();
    stroke.add(e.clientX, e.clientY, rect);
    if (finish) {
      const action = stroke.finish();
      if (action) s.annotate(generation, action);
      return cancel();
    }
    const { left, top, width, height } = canvas.style;
    const points = stroke.path().map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
    setPreview(
      <svg style={{ left, top, width, height }} viewBox={`0 0 ${stroke.display.width} ${stroke.display.height}`}
        preserveAspectRatio="none" fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <polyline points={points} stroke="#242424" strokeWidth={stroke.width + 2} />
        <polyline points={points} stroke={`#${stroke.color.toString(16)}`} strokeWidth={stroke.width} />
      </svg>,
    );
  };
  return (
    <div className="annotation-surface"
      onPointerDown={(e) => {
        e.preventDefault();
        if (!e.isPrimary || e.button !== 0 || drag.current) return;
        const target = s.annotationTarget(screen, e.clientX, e.clientY);
        if (!target) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        screen.focus({ preventScroll: true });
        drag.current = { id: e.pointerId, canvas: target.canvas, stroke: new Stroke(target.display, tool, color, thick) };
        sample(e);
      }}
      onPointerMove={(e) => sample(e)}
      onPointerUp={(e) => sample(e, true)}
      onPointerCancel={(e) => { if (drag.current?.id === e.pointerId) cancel(); }}
      onLostPointerCapture={(e) => { if (drag.current?.id === e.pointerId) cancel(); }}>
      {preview}
    </div>
  );
}
