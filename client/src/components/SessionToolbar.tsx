import { useCallback, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../lib/i18n";
import { store, useStore } from "../lib/store";
import { TOOLBAR_EDGES, watchToolbarEdge } from "../lib/toolbar";
import { IconExpand, IconPin, IconShrink, IconToolbar } from "./Icons";
import { Popover } from "./Popover";
import { useToolbar } from "./useToolbar";

/** 固定和自动隐藏只影响浮层，不改变画面大小、终端行数或远端请求的分辨率。 */
export function SessionToolbar({ fullscreen, popout = false, children }: {
  fullscreen: boolean;
  popout?: boolean;
  children: ReactNode;
}) {
  const t = useT();
  const { edge, pinned } = useStore((st) => st.toolbar);
  const bar = useToolbar();
  const handle = useRef<HTMLDivElement>(null);
  const [revealed, setRevealed] = useState(false);
  useLayoutEffect(() => {
    setRevealed(false);
    return watchToolbarEdge(bar.current!, handle.current!, fullscreen, setRevealed);
  }, [bar, edge, fullscreen]);
  const side = edge === "left" || edge === "right";
  // 窄窗口里工具栏可能换行。只让提示和标注按钮避开固定的工具栏，画面仍铺满。
  useLayoutEffect(() => {
    if (!pinned || side) return;
    const el = bar.current!;
    const parent = el.parentElement!;
    const offset = `--pinned-${edge}`;
    const observer = new el.ownerDocument.defaultView!.ResizeObserver(() => {
      parent.style.setProperty(offset, `${el.offsetHeight + 8}px`);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      parent.style.removeProperty(offset);
    };
  }, [bar, edge, pinned, side]);
  const classes = ["floating-bar"];
  if (popout) classes.push("popout-bar");
  if (side) classes.push("side-bar");
  if (pinned || revealed) classes.push("revealed");
  return (
    <>
      <div ref={handle} className="hot-edge" data-edge={edge} hidden={pinned} aria-hidden />
      <div ref={bar} className={classes.join(" ")} data-edge={edge}
        role="toolbar" aria-label={t("toolbar.title")} aria-orientation={side ? "vertical" : "horizontal"}
        {...{ focusgroup: side ? "toolbar wrap block" : "toolbar wrap" }}>
        {children}
      </div>
    </>
  );
}

/** 设置页和悬浮条中的快捷菜单都改本机的同一份偏好。 */
export function ToolbarPositionPicker({ onPick }: { onPick?: () => void }) {
  const t = useT();
  const current = useStore((st) => st.toolbar.edge);
  return (
    <div className="segmented" role="group" aria-label={t("toolbar.position")}>
      {TOOLBAR_EDGES.map((edge) => (
        <button
          type="button"
          key={edge}
          className={current === edge ? "active" : ""}
          aria-pressed={current === edge}
          onClick={() => {
            void store.setToolbar({ edge });
            onPick?.();
          }}
        >
          {t(`toolbar.${edge}`)}
        </button>
      ))}
    </div>
  );
}

/** 固定、停靠位置和全屏始终排在一起。操作后把焦点还给原来的画面或终端。 */
export function ToolbarControls({ fullscreen, target, onToggle, children }: {
  fullscreen: boolean;
  target: { focus(): void };
  onToggle: () => void;
  children: ReactNode;
}) {
  const t = useT();
  const pinned = useStore((st) => st.toolbar.pinned);
  const label = t(fullscreen ? "session.exitFullscreen" : "session.fullscreen");
  return (
    <div className="toolbar-controls" role="group" aria-label={t("toolbar.view")}>
      <button
        type="button"
        className="tb-btn icon pin"
        title={t(pinned ? "toolbar.unpin" : "toolbar.pin")}
        aria-label={t("toolbar.pin")}
        aria-pressed={pinned}
        onClick={() => {
          void store.setToolbar({ pinned: !pinned });
          target.focus();
        }}
      >
        <IconPin size={17} />
      </button>
      <ToolbarPositionButton target={target} />
      <button
        type="button"
        className={`tb-btn icon ${fullscreen ? "on" : ""}`}
        title={label}
        aria-label={label}
        onClick={onToggle}
      >
        {fullscreen ? <IconShrink size={17} /> : <IconExpand size={17} />}
      </button>
      {children}
    </div>
  );
}

function ToolbarPositionButton({ target }: { target: { focus(): void } }) {
  const t = useT();
  const edge = useStore((st) => st.toolbar.edge);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => {
    setOpen(false);
    target.focus();
  }, [target]);
  return (
    <div className="menu-anchor">
      <button
        type="button"
        className="tb-btn icon"
        title={t("toolbar.position")}
        aria-label={t("toolbar.position")}
        aria-expanded={open}
        onClick={() => open ? close() : setOpen(true)}
      >
        <IconToolbar size={18} edge={edge} />
      </button>
      {open && (
        <Popover className="toolbar-position" onClose={close}>
          <div className="pop-title">{t("toolbar.position")}</div>
          <ToolbarPositionPicker onPick={close} />
        </Popover>
      )}
    </div>
  );
}
