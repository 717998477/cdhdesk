// 桌面端把本机和连接表单并列；控制端没有被控服务，用相同位置展示最近连接。
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { api, type HostState } from "../lib/api";
import { fmtCode, hostAction } from "../lib/actions";
import { useT, type MsgKey } from "../lib/i18n";
import { problemText } from "../lib/messages";
import { store, useStore } from "../lib/store";
import { AccountDevices } from "./AccountPanel";
import { ConnectCard } from "./ConnectCard";
import { DeviceList } from "./DeviceList";
import { IconCheck, IconChevron, IconCopy, IconInfo, IconLock, IconMonitor, IconRefresh, IconShieldCheck, IconTerminal, IconWarn } from "./Icons";
import { PairingCode } from "./PairingCode";
import { AccessToggle } from "./SettingsView";

const LocalTerminals = lazy(() => import("./LocalTerminals"));

export function HomeView() {
  const t = useT();
  const host = useStore((s) => s.host);
  const root = useRef<HTMLDivElement>(null);
  const showHost = !!api.host && (host === null || host.available);

  // 跟手的高光只在主页、精确指针移动时更新。不要把帧循环或监听器留给远程画面。
  useEffect(() => {
    const home = root.current!;
    const mark = home.querySelector<HTMLElement>(".crystal-mark")!;
    const motion = matchMedia("(prefers-reduced-motion: no-preference) and (hover: hover)");
    let frame = 0;
    const move = (e: PointerEvent) => {
      if (!motion.matches) return;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const target = (e.target as Element).closest<HTMLElement>(".glass-panel, .choices, .connect-button, .code-entry");
        const box = target?.getBoundingClientRect();
        if (target && box) {
          target.style.setProperty("--shine-x", `${e.clientX - box.x}px`);
          target.style.setProperty("--shine-y", `${e.clientY - box.y}px`);
        }
        mark.style.setProperty("--tilt-x", `${(e.clientX / innerWidth - 0.5) * 26}deg`);
        mark.style.setProperty("--tilt-y", `${(0.5 - e.clientY / innerHeight) * 24}deg`);
      });
    };
    const reset = () => {
      cancelAnimationFrame(frame);
      mark.style.removeProperty("--tilt-x");
      mark.style.removeProperty("--tilt-y");
    };
    motion.addEventListener("change", reset);
    home.addEventListener("pointermove", move);
    home.addEventListener("pointerleave", reset);
    return () => {
      cancelAnimationFrame(frame);
      motion.removeEventListener("change", reset);
      home.removeEventListener("pointermove", move);
      home.removeEventListener("pointerleave", reset);
    };
  }, []);
  return (
    <div className="home" ref={root}>
      <div className={`home-inner ${showHost ? "with-host" : "controller-only"}`}>
        <div className="connect-scroll"><ConnectCard /></div>
        <aside className="device-pane glass-panel">
          <div className="device-scroll">
            {showHost && <ThisDevice host={host} />}
            <DeviceList />
            {/* 同账号的设备：登录了才显示 */}
            <AccountDevices />
            {showHost && host?.runtime === "running" && host.controllers.length === 0 && (
              <p className="card-foot"><IconLock size={19} />{t("host.share")}</p>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}

type Tone = "good" | "warn" | "bad" | "muted";

function hostStatus(h: HostState | null): { tone: Tone; label: MsgKey } {
  if (!h) return { tone: "muted", label: "host.status.starting" };
  if (h.runtime === "stopped") return { tone: "bad", label: "host.status.stopped" };
  if (h.runtime === "starting") return { tone: "warn", label: "host.status.starting" };
  if (h.runtime === "elsewhere") return { tone: "muted", label: "host.status.elsewhere" };
  if (h.server.state === "connected" && h.code) return { tone: "good", label: "host.status.online" };
  if (h.server.state === "disconnected") return { tone: "bad", label: "host.status.offline" };
  return { tone: "warn", label: "host.status.connecting" };
}

function ThisDevice({ host }: { host: HostState | null }) {
  const t = useT();
  const name = useStore((s) => s.app?.hostname);
  const status = hostStatus(host);
  const running = host?.runtime === "running";
  const [viewing, setViewing] = useState(false);
  const count = host?.terminals.length ?? 0;
  useEffect(() => {
    if (!count) setViewing(false);
  }, [count]);
  return (
    <section className="card host-card" aria-labelledby="host-title">
      <header className="card-head">
        <div className="host-identity">
          <h2 id="host-title" className="card-title"><IconMonitor size={26} />{t("host.title")}</h2>
          {name && <p className="host-name ellipsis" title={name}>{name}</p>}
        </div>
        <span className={`status-pill ${status.tone}`}><span className="dot" />{t(status.label)}</span>
      </header>
      {running && host.controllers.length > 0 && <Controllers host={host} />}
      {running && count > 0 && (
        <>
          <button className="ghost-btn small" onClick={() => setViewing(true)}>
            <IconTerminal size={17} />{t("terminal.viewLocal", { n: count })}
          </button>
          {viewing && (
            <Suspense fallback={<span className="spinner tiny" />}>
              <LocalTerminals terminals={host.terminals} onClose={() => setViewing(false)} />
            </Suspense>
          )}
        </>
      )}
      {host && <HostAlerts host={host} />}
      {running && <Codes host={host} />}
      {running && host.viewOnly != null && (
        <details className="host-access">
          <summary>
            <IconShieldCheck size={21} />{t(host.viewOnly ? "host.accessView" : "host.accessControl")}
            <IconChevron size={20} />
          </summary>
          <AccessToggle viewOnly={host.viewOnly} />
          <button className="text-btn" onClick={() => store.openSettings("host")}>{t("settings.remote")}</button>
        </details>
      )}
    </section>
  );
}

/** 要本机的用户处理的问题：服务没运行、在别的用户那里、macOS 没给权限、Windows To Go */
function HostAlerts({ host }: { host: HostState }) {
  const t = useT();
  return (
    <>
      {host.runtime === "stopped" && (
        <div className="alert bad" role="alert">
          <IconWarn size={16} />
          <span className="alert-text">{t("host.stopped")}</span>
          <button className="primary-btn small" onClick={() => hostAction({ cmd: "startService" })}>
            {t("host.startService")}
          </button>
        </div>
      )}
      {host.runtime === "starting" && (
        <div className="alert" role="status">
          <span className="spinner tiny" />
          <span className="alert-text">{t("host.starting")}</span>
        </div>
      )}
      {host.runtime === "elsewhere" && (
        <div className="alert" role="status">
          <IconInfo size={16} />
          <span className="alert-text">{t("host.elsewhere")}</span>
        </div>
      )}
      {host.permissions && (!host.viewOnly || host.permissions.screen) && (
        <div className="alert warn stack" role="alert">
          <div className="alert-title">
            <IconWarn size={16} />
            {t(host.viewOnly ? "host.perm.view" : "host.perm.title")}
          </div>
          {host.permissions.screen && (
            <div className="alert-row">
              <span>{t("host.perm.screen")}</span>
              <button className="ghost-btn small" onClick={() => hostAction({ cmd: "openPermission", pane: "screen" })}>
                {t("host.perm.open")}
              </button>
            </div>
          )}
          {host.permissions.input && !host.viewOnly && (
            <div className="alert-row">
              <span>{t("host.perm.input")}</span>
              <button className="ghost-btn small" onClick={() => hostAction({ cmd: "openPermission", pane: "input" })}>
                {t("host.perm.open")}
              </button>
            </div>
          )}
        </div>
      )}
      {host.windowsToGo && (
        <div className="alert warn">
          <IconWarn size={16} />
          <span className="alert-text">{t("host.windowsToGo")}</span>
        </div>
      )}
    </>
  );
}

function Codes({ host }: { host: HostState }) {
  const t = useT();
  const primary = useStore((st) => st.servers.length > 1 ? st.servers[0].server : null);
  const { code, pairing } = host;
  const [copied, setCopied] = useState<"code" | "pairing" | "failed" | null>(null);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(null), 1800);
    return () => clearTimeout(timer);
  }, [copied]);
  const copy = async (what: "code" | "pairing") => {
    const value = host[what];
    if (!value) return;
    try {
      await navigator.clipboard.writeText(value);
      setCopied(what);
    } catch {
      setCopied("failed");
    }
  };
  return (
    <div className="codes">
      <div className="code-main">
        <div className="code-label">
          <span>{t("host.code")}</span>
          {primary && <span className="field-hint ellipsis" title={primary}>{primary}</span>}
          <button className="icon-btn" title={t("host.newCode")} aria-label={t("host.newCode")} disabled={!code}
            onClick={() => store.setConfirm({ kind: "newCode" })}><IconRefresh size={20} /></button>
        </div>
        <button className="big-code" title={t("host.clickToCopy")} disabled={!code} onClick={() => copy("code")}>
          <span>{code ? fmtCode(code) : "––– –––"}</span>
          <span className={`copy-action ${copied === "code" ? "done" : ""}`}>
            {copied === "code" ? <IconCheck size={20} /> : <IconCopy size={20} />}
            <span className="visually-hidden">{t(copied === "code" ? "common.copied" : "host.copyCode")}</span>
          </span>
        </button>
        {!code && host.server.state === "disconnected" && <p className="field-error">{problemText(host.server.reason)}</p>}
      </div>
      {host.pairingLocked ? (
        <div className="alert warn" role="alert">
          <IconWarn size={16} />
          <span className="alert-text">{t("host.pairingLocked")}</span>
          <button className="ghost-btn small" onClick={() => hostAction({ cmd: "newPairing" })}>
            {t("host.pairingLockedAction")}
          </button>
        </div>
      ) : pairing && (
        <div className="pairing-row">
          <div className="code-label">
            <span>{t("host.pairing")}</span><span className="field-hint">{t("host.pairingHint")}</span>
          </div>
          <div className="pairing-actions">
            <PairingCode value={pairing} />
            <button className="icon-btn" title={t("host.copyPairing")} aria-label={t("host.copyPairing")} onClick={() => copy("pairing")}>
              {copied === "pairing" ? <IconCheck size={20} /> : <IconCopy size={20} />}
            </button>
            <button className="icon-btn" title={t("host.newPairing")} aria-label={t("host.newPairing")}
              onClick={() => hostAction({ cmd: "newPairing" })}><IconRefresh size={20} /></button>
          </div>
        </div>
      )}
      <span role="status" className={copied === "failed" ? "field-error" : "visually-hidden"}>
        {copied && t(copied === "failed" ? "common.copyFailed" : "common.copied")}
      </span>
    </div>
  );
}

/** 控制者和断开操作始终放在本机控制码上方，避免被长权限提示挤到屏幕外。 */
function Controllers({ host }: { host: HostState }) {
  const t = useT();
  const list = host.controllers;
  return (
    <div className="controllers" role="status">
      <div className="controllers-head">
        <span className="dot live-ring" />
        <span className="controllers-title">{t("host.controlledBy", { n: list.length })}</span>
        <button className="danger-ghost small" onClick={() => hostAction({ cmd: "kickAll" })}>
          {t("host.kickAll")}
        </button>
      </div>
      <ul className="controller-list">
        {list.map((c) => (
          <li key={c.id} className="controller">
            <span className="avatar small">{(c.name || "?").slice(0, 1).toUpperCase()}</span>
            <span className="controller-meta">
              <span className="controller-name">
                <span className="ellipsis">{c.name || t("host.unknownDevice")}</span>
                {c.terminal && <span className="badge">{t("host.viaTerminal")}</span>}
                {c.files && <span className="badge">{t("host.viaFiles")}</span>}
                {c.application && <span className="badge">{t("connect.application")}</span>}
                {c.extension && <span className="badge">{t("connect.extension")}</span>}
                {c.viewOnly && <span className="badge">{t("connect.viewOnly")}</span>}
              </span>
              <span className="controller-sub">
                {c.ip}
                {c.safety && (
                  <span title={t("host.safetyHint")}>
                    {" · "}
                    {t("host.safety", { code: c.safety })}
                  </span>
                )}
              </span>
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}
