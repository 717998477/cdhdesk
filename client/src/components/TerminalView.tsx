import { codeChars } from "../lib/code";
// 远程终端的标签页（见 lib/terminal.ts）：上面一条工具栏（连的是哪台、延迟、字号、全屏、断开），下面是终端。
// 工具栏、连接中 / 断开时盖在上面的卡片和桌面会话（SessionView）一样。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import "@xterm/xterm/css/xterm.css";
import { closeTab, fmtCode, toggleFullscreen } from "../lib/actions";
import { t, useT } from "../lib/i18n";
import { problemText, sessionStateText } from "../lib/messages";
import { OS } from "../lib/platform";
import { useSession, useSessionTitle, useStore } from "../lib/store";
import { FONT_SIZES, termErrorText, type TerminalSession } from "../lib/terminal";
import { IconExpand, IconInfo, IconPower, IconRefresh, IconShrink, IconTerminal, IconWarn } from "./Icons";
import { useToolbarReveal } from "./SessionView";

/** 把终端挂到当前位置（同一时刻只会挂在一个地方） */
function TermHost({ s }: { s: TerminalSession }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    s.attach(ref.current!);
    s.focus();
    return () => s.detach();
  }, [s]);
  return <div ref={ref} className="term-stage-host" />;
}

const PAIRING_PROBLEMS = new Set(["pairingRequired", "pairingFailed", "pairingUnavailable", "hostKeyChanged"]);

export function TerminalView({ s }: { s: TerminalSession }) {
  useT();
  useSession(s);
  const immersive = useStore((st) => st.immersive);
  const title = useSessionTitle(s);
  const [pairing, setPairing] = useState("");
  const toolbarRef = useRef<HTMLElement>(null);
  const revealed = useToolbarReveal(immersive, toolbarRef);
  const needsPairing = s.state === "closed" && !!s.closedReason && PAIRING_PROBLEMS.has(s.closedReason.kind);

  // 程序退出了、开不了终端：卡片里的按钮拿走了键盘，回来时还给终端
  const termDone = s.state === "live" && (s.termState === "exited" || s.termState === "failed");
  useEffect(() => {
    if (s.state === "live" && s.termState === "open") s.focus();
  }, [s, s.state, s.termState]);

  const fontIndex = FONT_SIZES.indexOf(s.fontSize as (typeof FONT_SIZES)[number]);
  const rtt = s.rttMs != null ? Math.round(s.rttMs) : null;
  const rttClass = rtt == null ? "" : rtt < 60 ? "good" : rtt < 150 ? "ok" : "bad";
  const live = s.state === "live";

  const fullscreen = async () => {
    await toggleFullscreen();
    s.focus();
  };

  return (
    <div className={`session-view terminal-view ${immersive ? "immersive" : ""}`}>
      {immersive && <div className="hot-edge" />}
      <header ref={toolbarRef} className={`toolbar ${revealed ? "revealed" : ""}`}>
        <div className="addr">
          <div className="addr-title">
            <span className={`dot ${s.state}`} />
            <IconTerminal size={15} className="addr-kind" />
            <span className="host">{title}</span>
          </div>
          <span
            className="addr-code"
            title={s.safety ? `${t("session.safety", { code: s.safety })} · ${t("session.safetyHint")}` : undefined}
          >
            {fmtCode(s.code)}
          </span>
          <div className="addr-stats">
            {live ? (
              <span className={`rtt ${rttClass}`}>{rtt != null ? `${rtt} ms` : "— ms"}</span>
            ) : (
              <span className="muted">{sessionStateText(s)}</span>
            )}
          </div>
        </div>
        <div className="tb-right">
          <span className="tb-btn icon help" title={t(OS === "mac" ? "terminal.helpMac" : "terminal.help")}>
            <IconInfo size={17} />
          </span>
          <button
            className="tb-btn icon font-btn"
            title={t("terminal.fontSmaller")}
            disabled={fontIndex <= 0}
            onClick={() => {
              s.setFontSize(FONT_SIZES[Math.max(0, fontIndex - 1)]);
              s.focus();
            }}
          >
            A<sup>−</sup>
          </button>
          <button
            className="tb-btn icon font-btn"
            title={t("terminal.fontLarger")}
            disabled={fontIndex >= FONT_SIZES.length - 1}
            onClick={() => {
              s.setFontSize(FONT_SIZES[Math.min(FONT_SIZES.length - 1, fontIndex + 1)]);
              s.focus();
            }}
          >
            A<sup>+</sup>
          </button>
          <button
            className={`tb-btn icon ${immersive ? "on" : ""}`}
            title={immersive ? t("session.exitFullscreen") : t("session.fullscreen")}
            onClick={() => void fullscreen()}
          >
            {immersive ? <IconShrink size={17} /> : <IconExpand size={17} />}
          </button>
          <span className="tb-sep" />
          <button className="tb-btn icon danger" title={t("session.disconnect")} onClick={() => closeTab(s.id)}>
            <IconPower size={17} />
          </button>
        </div>
      </header>

      <div className="stage term-stage">
        <TermHost s={s} />

        {live && s.termState === "opening" && (
          <div className="term-banner">
            <span className="spinner tiny" />
            <span>{t("terminal.opening")}</span>
          </div>
        )}

        {termDone && (
          <div className="stage-overlay">
            <div className="overlay-card">
              {s.termState === "failed" ? <IconWarn size={28} /> : <IconTerminal size={28} />}
              <div className="overlay-title">
                {s.termState === "failed"
                  ? t("terminal.failed")
                  : t("terminal.exited", s.exitCode !== null ? { code: s.exitCode } : {})}
              </div>
              {s.termState === "failed" && s.termError && <div className="muted">{termErrorText(s.termError)}</div>}
              <div className="overlay-actions">
                <button className="primary-btn small" autoFocus onClick={() => s.restart()}>
                  <IconRefresh size={16} />
                  {t("terminal.restart")}
                </button>
                <button className="ghost-btn" onClick={() => closeTab(s.id)}>
                  {t("session.close")}
                </button>
              </div>
            </div>
          </div>
        )}

        {s.state !== "live" && (
          <div className="stage-overlay">
            {s.state === "closed" ? (
              <div className="overlay-card">
                <IconWarn size={28} />
                <div className="overlay-title">{s.retries > 0 ? t("session.reconnectFailed") : t("session.lost")}</div>
                <div className="muted">{s.closedReason ? problemText(s.closedReason) : t("session.ended")}</div>
                {needsPairing && (
                  <input
                    className="pairing-input"
                    value={pairing}
                    inputMode="numeric"
                    autoComplete="off"
                    placeholder="000 000"
                    aria-label={t("connect.pairing")}
                    autoFocus
                    onChange={(e) => setPairing(codeChars(e.target.value))}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && pairing.length === 6) s.pairWith(pairing);
                    }}
                  />
                )}
                <div className="overlay-actions">
                  {needsPairing ? (
                    <button className="primary-btn small" disabled={pairing.length !== 6} onClick={() => s.pairWith(pairing)}>
                      <IconRefresh size={16} />
                      {t("session.pairAndReconnect")}
                    </button>
                  ) : (
                    <button className="primary-btn small" onClick={() => s.reconnect()}>
                      <IconRefresh size={16} />
                      {t("session.reconnect")}
                    </button>
                  )}
                  <button className="ghost-btn" onClick={() => closeTab(s.id)}>
                    {t("session.close")}
                  </button>
                </div>
              </div>
            ) : s.state === "waiting" ? (
              <div className="overlay-card">
                <span className="spinner large" />
                <div className="overlay-title">{t("session.waiting")}</div>
                <div className="muted small">{t("session.waitingHint")}</div>
                <div className="overlay-actions">
                  <button className="ghost-btn" onClick={() => closeTab(s.id)}>
                    {t("session.close")}
                  </button>
                </div>
              </div>
            ) : (
              <div className="overlay-card">
                <span className="spinner large" />
                <div className="overlay-title">
                  {s.state === "reconnecting" ? t("session.reconnecting") : t("session.connecting")}
                </div>
                {s.closedReason && <div className="muted small">{problemText(s.closedReason)}</div>}
                {s.retries > 0 && <div className="muted small">{t("session.attempt", { n: s.retries })}</div>}
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
