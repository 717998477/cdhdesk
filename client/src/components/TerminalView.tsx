// 远程终端的标签页（见 lib/terminal.ts）：上面一条工具栏（连的是哪台、延迟、字号、全屏、断开），下面是终端。
// 工具栏、连接中 / 断开时盖在上面的卡片和桌面会话（SessionView）一样。
import { useEffect, useLayoutEffect, useRef } from "react";
import "@xterm/xterm/css/xterm.css";
import { closeTab, fmtCode, toggleFullscreen } from "../lib/actions";
import { t, useT } from "../lib/i18n";
import { pageFullscreen } from "../lib/keyboard-lock";
import { sessionStateText } from "../lib/messages";
import { OS } from "../lib/platform";
import { store, useSession, useSessionTitle, useStore } from "../lib/store";
import { FONT_SIZES, termErrorText, type TerminalSession } from "../lib/terminal";
import { IconInfo, IconPlus, IconPower, IconRefresh, IconTerminal, IconTrash, IconWarn } from "./Icons";
import { FullscreenControls, SessionToolbar } from "./SessionToolbar";
import { SessionOverlay } from "./SessionOverlay";

/** 把终端挂到当前位置（同一时刻只会挂在一个地方） */
function TermHost({ s }: { s: TerminalSession }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const host = ref.current!;
    s.attach(host);
    const unbind = pageFullscreen(host.ownerDocument).bind(host, "fullscreen");
    return () => { unbind(); s.detach(); };
  }, [s]);
  return <div ref={ref} className="term-stage-host" inert={s.termState === "choosing"} />;
}

export function TerminalView({ s }: { s: TerminalSession }) {
  useT();
  useSession(s);
  const immersive = useStore((st) => st.immersive);
  const title = useSessionTitle(s);

  // 程序退出了、开不了终端：卡片里的按钮拿走了键盘，回来时还给终端
  const termDone = s.state === "live" && (s.termState === "exited" || s.termState === "failed");
  useEffect(() => {
    if (s.state === "live" && s.termState === "open") s.focus();
  }, [s, s.state, s.termState]);

  const fontIndex = FONT_SIZES.indexOf(s.fontSize as (typeof FONT_SIZES)[number]);
  const rtt = s.rttMs != null ? Math.round(s.rttMs) : null;
  const rttClass = rtt == null ? "" : rtt < 60 ? "good" : rtt < 150 ? "ok" : "bad";
  const live = s.state === "live";
  const number = s.number;

  const fullscreen = async () => {
    await toggleFullscreen();
    s.focus();
  };

  return (
    <div className={`session-view terminal-view ${immersive ? "immersive" : ""}`}>
      <SessionToolbar fullscreen={immersive}>
        <div className="addr">
          <div className="addr-title">
            <span className={`dot ${s.state}`} />
            <IconTerminal size={15} className="addr-kind" />
            <h1 className="host" title={title}>{title}</h1>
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
            aria-label={t("terminal.fontSmaller")}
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
            aria-label={t("terminal.fontLarger")}
            disabled={fontIndex >= FONT_SIZES.length - 1}
            onClick={() => {
              s.setFontSize(FONT_SIZES[Math.min(FONT_SIZES.length - 1, fontIndex + 1)]);
              s.focus();
            }}
          >
            A<sup>+</sup>
          </button>
          <FullscreenControls fullscreen={immersive} target={s} onToggle={fullscreen} />
          <span className="tb-sep" />
          {live && s.termState === "open" && number !== null && (
            <button className="tb-btn icon danger" title={t("confirm.endTerminal.ok")} aria-label={t("confirm.endTerminal.ok")}
              onClick={() => store.setConfirm({ kind: "endTerminal", n: number, session: s })}>
              <IconTrash size={17} />
            </button>
          )}
          <button className="tb-btn icon" title={t("terminal.disconnect")} aria-label={t("terminal.disconnect")} onClick={() => closeTab(s.id)}>
            <IconPower size={17} />
          </button>
        </div>
      </SessionToolbar>

      <div className="stage term-stage">
        <TermHost s={s} />

        {live && s.termState === "choosing" && (
          <div className="stage-overlay">
            <div className="overlay-card">
              <IconTerminal size={28} />
              <h2 className="overlay-title">{t("terminal.choose")}</h2>
              <div className="term-choices">
                {s.choices.map((item, i) => (
                  <button className="ghost-btn small" key={item.number} autoFocus={i === 0} onClick={() => s.choose(item)}>
                    {t("terminal.label")} #{item.number}
                  </button>
                ))}
              </div>
              <button className="primary-btn small" onClick={() => s.choose()}>
                <IconPlus size={16} />{t("terminal.new")}
              </button>
            </div>
          </div>
        )}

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

        {!live && <SessionOverlay key={s.state} s={s} />}
      </div>
    </div>
  );
}
