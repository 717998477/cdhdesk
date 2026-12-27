// 弹出窗口里的界面（对方的一个显示器放在单独的窗口里，见 lib/popout.ts）：主窗口的 React 用 portal 渲染进那个窗口，
// 事件、状态都和主窗口共用。桌面版应用只显示应用本身，管理操作留在主窗口。
// 画质、声音、键盘这些还在主窗口的工具栏里。
import { useEffect } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { t, useT } from "../lib/i18n";
import { sessionStateText } from "../lib/messages";
import type { Popout } from "../lib/popout";
import type { RemoteSession } from "../lib/session";
import { isDesktop, useSession, useSessionTitle, useStore } from "../lib/store";
import { IconPopIn, IconWarn } from "./Icons";
import { SessionToolbar, ToolbarControls } from "./SessionToolbar";
import { SystemShortcuts } from "./SystemShortcuts";
import { ApplicationStatus } from "./ApplicationPanel";
import { AnnotationPanel, AnnotationToggle } from "./Annotation";
import { RouteIndicator } from "./Route";

/** 所有会话的弹出窗口里的界面 */
export function Popouts() {
  const sessions = useStore((st) => st.sessions);
  return (
    <>
      {sessions.filter(isDesktop).map((s) => (
        <SessionPopouts key={s.id} s={s} />
      ))}
    </>
  );
}

function SessionPopouts({ s }: { s: RemoteSession }) {
  useSession(s);
  return (
    <>
      {s.popoutWindows.map(({ display, popout, gamePaused }) =>
        createPortal(
          <PopoutView s={s} p={popout} display={display} gamePaused={gamePaused} />,
          popout.ui,
          popout.label,
        ),
      )}
    </>
  );
}

function PopoutView({ s, p, display, gamePaused }: { s: RemoteSession; p: Popout; display: number; gamePaused: boolean }) {
  // 订阅语言切换（文案直接用导入的 t）
  useT();
  const host = useSessionTitle(s);
  const seamless = s.application && api.kind === "desktop";
  const title = s.appWindow ? `${s.appWindow.title} · ${host}${seamless ? "" : " — Airhand"}`
    : `${host} · ${t("session.display", { n: display + 1 })}${s.viewOnly ? ` · ${t("connect.viewOnly")}` : ""}`;
  // 窗口标题（桌面版由 Rust 同步到系统标题栏）
  useEffect(() => p.setTitle(title), [p, title]);
  const fullscreen = p.fullscreen;
  const live = s.state === "live";
  const st = s.stats;
  const rtt = st.rttMs != null ? Math.round(st.rttMs) : null;

  return (
    <>
      {!seamless && <SessionToolbar fullscreen={fullscreen} popout>
        <span className={`dot ${s.state}`} />
        <span className="popout-title ellipsis" title={title}>{title}</span>
        <span className="popout-stats">
          {live ? `${Math.round(st.fps)} fps · ${rtt != null ? rtt : "—"} ms` : sessionStateText(s)}
        </span>
        <div className="tb-right">
          {live && st.direct !== null && <RouteIndicator direct={st.direct} route={st.route} target={p} popout />}
          <SystemShortcuts s={s} screen={p.screen} fullscreen={fullscreen} />
          <AnnotationToggle s={s} screen={p.screen} />
        </div>
        <ToolbarControls fullscreen={fullscreen} target={p} onToggle={() => void p.setFullscreen(!fullscreen)}>
          <button
            className="tb-btn icon"
            title={t("session.popIn")}
            aria-label={t("session.popIn")}
            onClick={() => {
              s.dockDisplay(display);
              window.focus();
              s.focus();
            }}
          >
            <IconPopIn size={17} />
          </button>
        </ToolbarControls>
      </SessionToolbar>}
      {!live && (
        <div className="stage-overlay">
          <div className="overlay-card">
            {s.state === "closed" ? <IconWarn size={28} /> : <span className="spinner large" />}
            <div className="overlay-title">{sessionStateText(s)}</div>
            {s.state === "closed" && <div className="muted small">{t("session.popoutClosedHint")}</div>}
          </div>
        </div>
      )}
      {live && s.application && (!seamless || !s.appReady || s.appState === "minimized") && <ApplicationStatus s={s} />}
      {live && s.annotating && <AnnotationPanel s={s} screen={p.screen} />}
      {live && !s.annotating && gamePaused && <div className="lock-hint">{t("session.clickToLock")}</div>}
    </>
  );
}
