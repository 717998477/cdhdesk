import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../lib/i18n";
import { store, useStore } from "../lib/store";
import { TOOLBAR_EDGES, watchToolbarEdge } from "../lib/toolbar";
import { IconExpand, IconShrink, IconToolbar } from "./Icons";
import { Popover } from "./Popover";

/** 桌面、终端和单独窗口共用。单独打开的远程应用在窗口模式下仍从顶部唤出。 */
export function SessionToolbar({ fullscreen, popout = false, application = false, children }: {
  fullscreen: boolean;
  popout?: boolean;
  application?: boolean;
  children: ReactNode;
}) {
  const edge = useStore((st) => fullscreen ? st.toolbarEdge : application ? "top" : undefined);
  const bar = useRef<HTMLElement>(null);
  // 在全屏中切换连接时鼠标还在工具栏上，先显示新工具栏。
  const [revealed, setRevealed] = useState(!!edge);
  useEffect(() => {
    if (!edge) {
      setRevealed(false);
      return;
    }
    return watchToolbarEdge(bar.current!, edge, setRevealed);
  }, [edge]);
  const classes = [popout ? "popout-bar" : "toolbar"];
  if (edge) classes.push("floating-bar");
  if (edge === "left" || edge === "right") classes.push("side-bar");
  if (revealed) classes.push("revealed");
  return (
    <>
      {edge && <div className="hot-edge" data-edge={edge} />}
      <header ref={bar} className={classes.join(" ")} data-edge={edge}>
        {children}
      </header>
    </>
  );
}

/** 设置页和全屏中的快捷菜单都改本机的同一份偏好。 */
export function ToolbarPositionPicker({ onPick }: { onPick?: () => void }) {
  const t = useT();
  const current = useStore((st) => st.toolbarEdge);
  return (
    <div className="segmented" role="group" aria-label={t("toolbar.position")}>
      {TOOLBAR_EDGES.map((edge) => (
        <button
          type="button"
          key={edge}
          className={current === edge ? "active" : ""}
          aria-pressed={current === edge}
          onClick={() => {
            store.setToolbarEdge(edge);
            onPick?.();
          }}
        >
          {t(`toolbar.${edge}`)}
        </button>
      ))}
    </div>
  );
}

/** 全屏时，位置选择和退出全屏始终排在一起。选完位置后把焦点还给原来的画面或终端。 */
export function FullscreenControls({ fullscreen, target, onToggle }: {
  fullscreen: boolean;
  target: { focus(): void };
  onToggle: () => void;
}) {
  const t = useT();
  const label = t(fullscreen ? "session.exitFullscreen" : "session.fullscreen");
  return (
    <div className="fullscreen-controls">
      {fullscreen && <ToolbarPositionButton target={target} />}
      <button
        type="button"
        className={`tb-btn icon ${fullscreen ? "on" : ""}`}
        title={label}
        aria-label={label}
        onClick={onToggle}
      >
        {fullscreen ? <IconShrink size={17} /> : <IconExpand size={17} />}
      </button>
    </div>
  );
}

function ToolbarPositionButton({ target }: { target: { focus(): void } }) {
  const t = useT();
  const edge = useStore((st) => st.toolbarEdge);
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
