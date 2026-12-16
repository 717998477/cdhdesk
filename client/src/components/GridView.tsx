import { closeTab, fmtCode } from "../lib/actions";
import { useT } from "../lib/i18n";
import { sessionStateText } from "../lib/messages";
import type { RemoteSession } from "../lib/session";
import { isDesktop, store, useSession, useSessionTitle, useStore } from "../lib/store";
import { IconClose, IconPlus } from "./Icons";
import { CanvasHost } from "./SessionView";

/** 多屏总览：所有桌面会话的实时画面（终端不在这里），点击进入控制 */
export function GridView() {
  const t = useT();
  const all = useStore((s) => s.sessions);
  const sessions = all.filter(isDesktop);
  const n = sessions.length;
  const total = n + 1;
  const cols = total <= 1 ? 1 : total <= 4 ? 2 : total <= 9 ? 3 : 4;
  return (
    <div className="grid-view">
      <h1 className="grid-head muted small">{t("grid.summary", { n })}</h1>
      <div className="grid" style={{ "--cols": cols } as React.CSSProperties}>
        {sessions.map((s) => (
          <Tile key={s.id} s={s} />
        ))}
        <button type="button" className="tile add" onClick={store.goHome}>
          <IconPlus size={26} />
          <span>{t("grid.add")}</span>
        </button>
      </div>
    </div>
  );
}

function Tile({ s }: { s: RemoteSession }) {
  const t = useT();
  useSession(s);
  const name = useSessionTitle(s);
  const relay = useStore((st) => st.servers.length > 1 && (st.servers.find((r) => r.server === s.server)?.name || s.server));
  return (
    <article className={`tile ${s.state}`}>
      <div className="tile-screen">
        {s.application && (!s.appWindow || s.isPopped(0)) ? (
          <div className="tile-overlay">{t(s.appWindow ? "session.inWindow" : "apps.choose")}</div>
        ) : <CanvasHost s={s} interactive={false} />}
        {s.state !== "live" && (
          <div className="tile-overlay">
            {s.state === "closed" || s.state === "waiting" ? (
              <span>{sessionStateText(s)}</span>
            ) : (
              <span className="spinner" />
            )}
          </div>
        )}
      </div>
      <div className="tile-bar">
        <span className={`dot ${s.state}`} aria-hidden="true" />
        <span className="tile-name">{s.appWindow?.title ?? name}</span>
        {relay && <span className="muted small ellipsis relay-name">{relay}</span>}
        {s.viewOnly && <span className="badge">{t("connect.viewOnly")}</span>}
        {s.extension && <span className="badge">{t("connect.extension")}</span>}
        <span className="muted small tile-stats">{s.state === "live" ? sessionStateText(s) : fmtCode(s.code)}</span>
      </div>
      <button
        type="button"
        className="tile-open"
        aria-label={`${t("grid.open")} ${name} ${fmtCode(s.code)}${relay ? ` · ${s.server}` : ""}`}
        title={relay ? `${t("grid.open")} · ${s.server}` : t("grid.open")}
        onClick={() => store.setView(s.id)}
      />
      <button
        type="button"
        className="icon-btn subtle tile-close"
        title={t("common.disconnect")}
        aria-label={`${t("common.disconnect")} ${name}`}
        onClick={() => closeTab(s.id)}
      >
        <IconClose size={14} />
      </button>
    </article>
  );
}
