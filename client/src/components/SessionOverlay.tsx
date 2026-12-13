import { useId, useState } from "react";
import { closeTab } from "../lib/actions";
import { codeDigits, requestsPairing, validPairing } from "../lib/connection-form";
import { useT } from "../lib/i18n";
import { problemText } from "../lib/messages";
import type { Session } from "../lib/store";
import { IconKey, IconRefresh, IconWarn } from "./Icons";

/** 桌面和终端共用。每次离开断开状态时卸载，避免保留上一次的配对码。 */
export function SessionOverlay({ s }: { s: Session }) {
  const t = useT();
  const id = useId();
  const [pairing, setPairing] = useState("");
  const needsPairing = requestsPairing(s.closedReason?.kind);
  const waiting = s.state === "waiting";
  const reason = s.closedReason && problemText(s.closedReason);
  const close = <button type="button" className="ghost-btn" onClick={() => closeTab(s.id)}>{t("session.close")}</button>;
  return (
    <div className="stage-overlay">
      {s.state === "closed" ? (
        <form className="overlay-card" method="post" onSubmit={(e) => {
          e.preventDefault();
          if (!needsPairing) s.reconnect();
          else if (validPairing(pairing)) s.pairWith(pairing);
        }}>
          {needsPairing ? <IconKey size={26} /> : <IconWarn size={26} />}
          <h2 className="overlay-title">
            {needsPairing ? <label htmlFor={id}>{t("connect.pairing")}</label>
              : t(s.retries > 0 ? "session.reconnectFailed" : "session.lost")}
          </h2>
          <p className="muted" id={`${id}-detail`} role="status">{reason || t("session.ended")}</p>
          {needsPairing && (
            <input id={id} name="pairing" className="pairing-input" value={pairing} autoFocus required
              aria-describedby={`${id}-detail`} inputMode="text" autoComplete="off" enterKeyHint="go"
              placeholder="ABC 123" onChange={(e) => setPairing(codeDigits(e.currentTarget.value).slice(0, 6))} />
          )}
          <div className="overlay-actions">
            <button type="submit" className="primary-btn" disabled={needsPairing && !validPairing(pairing)}>
              <IconRefresh size={16} />{t(needsPairing ? "session.pairAndReconnect" : "session.reconnect")}
            </button>
            {close}
          </div>
        </form>
      ) : (
        <div className="overlay-card">
          <span className="spinner large" />
          <h2 className="overlay-title" role="status">
            {t(waiting ? "session.waiting" : s.state === "reconnecting" ? "session.reconnecting" : "session.connecting")}
          </h2>
          {(waiting || reason) && <p className="muted">{waiting ? t("session.waitingHint") : reason}</p>}
          {!waiting && s.retries > 0 && <p className="muted small">{t("session.attempt", { n: s.retries })}</p>}
          <div className="overlay-actions">{close}</div>
        </div>
      )}
    </div>
  );
}
