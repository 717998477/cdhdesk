import { useEffect, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import {
  deviceAction, forgetDevice, openSession, openTerminal, renameDevice, resetDraft, restoreDevice, setAutoCamera,
  setAutoHostMute, setAutoPrivacy,
} from "../lib/actions";
import { api, type DevicePresence, type SavedDevice } from "../lib/api";
import { bestCodec } from "../lib/codec";
import { devicePlatform, deviceTitle, fmtCode, matchDevice, relativeTime } from "../lib/devices";
import { getLang, useT } from "../lib/i18n";
import { sessionStateText } from "../lib/messages";
import { matchPreset, presetName, presetSettings } from "../lib/presets";
import type { RemoteSession } from "../lib/session";
import { isDesktop, selectedRelay, store, useSession, useStore, type Draft } from "../lib/store";
import { ToggleRow } from "./SettingsView";
import devicesIllustration from "./devices.svg";
import {
  IconAndroid, IconApple, IconAppWindow, IconCamera, IconExtension, IconEye, IconFolder, IconHistory, IconLayers, IconLinux,
  IconLock, IconMonitor, IconMore, IconPencil, IconPlus, IconPower, IconRefresh, IconSearch, IconShield, IconTerminal,
  IconTrash, IconVolumeOff, IconWindows,
} from "./Icons";
import { openTransfer } from "./TransferView";

const DEVICE_ICONS = {
  mac: IconApple, ios: IconApple, windows: IconWindows, linux: IconLinux, android: IconAndroid, unknown: IconMonitor,
};

/** 网页版的列表只在本次访问中有效；不为显示历史额外存储设备数据。 */
export function DeviceList() {
  const t = useT();
  const relay = useStore(selectedRelay);
  const allDevices = useStore((s) => s.devices);
  const devices = allDevices.filter((d) => d.server === relay.server);
  const savingServers = useStore((s) => s.savingServers);
  const [presence, setPresence] = useState<DevicePresence>(() => new Map());
  useLayoutEffect(() => {
    if (savingServers || !relay.link || !relay.server) {
      setPresence(new Map());
      return;
    }
    return relay.link.watchDevices(relay.server, allDevices, setPresence);
  }, [relay.link, relay.server, allDevices, savingServers]);
  const saved = useStore((s) => s.devicesSaved);
  const saveFailed = useStore((s) => s.devicesSaveFailed);
  const sessions = useStore((s) => s.sessions);
  const busy = useStore((s) => s.draft.busy || s.savingServers);
  const disabled = busy || relay.status.state !== "connected";
  const preset = useStore((s) => s.draft.preset);
  const codec = bestCodec(useStore((s) => s.decoders));
  const [query, setQuery] = useState("");
  const [removed, setRemoved] = useState<SavedDevice | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const web = api.kind === "web";
  // 设备行始终对应远程桌面，不跟随控制码表单的连接方式。
  const desktops = new Map(sessions.filter(isDesktop)
    .filter((s) => s.server === relay.server && s.mode === "desktop").map((s) => [s.code, s]));
  const shown = devices.filter((d) => matchDevice(d, query));

  useEffect(() => {
    if (!removed) return;
    const timer = window.setTimeout(() => setRemoved(null), 6000);
    return () => clearTimeout(timer);
  }, [removed]);

  return (
    <section className="card devices" aria-labelledby="devices-title">
      <header className="card-head">
        <h2 id="devices-title" className="card-title">
          <IconLayers size={22} />{t(web ? "devices.recent" : "devices.title")}
          {devices.length > 0 && <span className="count">{devices.length}</span>}
        </h2>
        <button className="icon-btn" title={t("grid.add")} aria-label={t("grid.add")} disabled={busy}
          onClick={() => {
            resetDraft();
            store.goHome();
          }}><IconPlus size={24} /></button>
      </header>
      {(devices.length > 0 || query) && (
        <search className="device-search">
          <IconSearch size={19} />
          <input type="search" name="devices" ref={search} value={query} autoComplete="off" spellCheck={false}
            placeholder={t("devices.search")} aria-label={t("devices.search")}
            onChange={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && !e.nativeEvent.isComposing) setQuery("");
            }} />
        </search>
      )}
      {removed?.server === relay.server && (
        <div className="undo-bar" role="status">
          <span className="ellipsis">{t("devices.removed", { name: deviceTitle(removed) })}</span>
          <button className="text-btn" onClick={() => {
            restoreDevice(removed);
            setRemoved(null);
          }}>{t("devices.undo")}</button>
        </div>
      )}
      {shown.length > 0 ? (
        <ul className="device-grid" role="list">
          {shown.map((d) => (
            <DeviceItem key={`${d.server}/${d.code}`} device={d} online={presence.get(d.code)}
              session={desktops.get(d.code)} disabled={disabled} videoReady={!!codec}
              onOpen={(mode) => {
                if (mode === "terminal") void openTerminal(d.code);
                else if (codec) void openSession(d.code, d.quality ?? presetSettings(preset, codec), { mode });
              }}
              onForget={() => {
                forgetDevice(d);
                setRemoved(d);
              }} />
          ))}
        </ul>
      ) : query ? (
        <div className="devices-empty">
          <p>{t("devices.noMatch")}</p>
          <button className="text-btn" onClick={() => {
            setQuery("");
            search.current?.focus();
          }}>{t("devices.clearSearch")}</button>
        </div>
      ) : (
        <div className="devices-empty">
          <img src={devicesIllustration} width="252" height="158" alt="" />
          <div>
            <h3>{t("devices.none")}</h3>
            {saved && <p>{t("devices.empty")}</p>}
          </div>
        </div>
      )}
      {saveFailed && <p className="field-error" role="alert">{t("devices.saveFailed")}</p>}
      {!saved && <p className="card-foot"><IconHistory size={16} />{t("devices.hintWeb")}</p>}
    </section>
  );
}

function DeviceItem({ device, online, session, disabled, videoReady, onOpen, onForget }: {
  device: SavedDevice;
  online?: boolean;
  session?: RemoteSession;
  disabled: boolean;
  videoReady: boolean;
  onOpen: (mode: Draft["mode"]) => void;
  onForget: () => void;
}) {
  const t = useT();
  useSession(session);
  const [editing, setEditing] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [powerError, setPowerError] = useState<string | null>(null);
  const more = useRef<HTMLButtonElement>(null);
  const actions = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (expanded) actions.current?.scrollIntoView({ block: "nearest" });
  }, [expanded]);
  const title = deviceTitle(device);
  const code = fmtCode(device.code);
  const moreLabel = t("devices.actions", { name: title });
  const open = (mode: Draft["mode"]) => (e: MouseEvent<HTMLButtonElement>) => {
    e.currentTarget.focus({ preventScroll: true });
    setExpanded(false);
    onOpen(mode);
  };
  const platform = session?.hostPlatform ?? devicePlatform(device.os);
  const windowsOrMac = platform === "windows" || platform === "mac";
  // 有些 Linux 发行版的名称识别不出来。实际请求要等对方报告支持静音。
  const isComputer = platform !== "android" && platform !== "ios";
  const Icon = DEVICE_ICONS[platform];
  const preset = device.quality && matchPreset(device.quality);
  const status = session
    ? session.state === "live" ? t("devices.open") : sessionStateText(session)
    : relativeTime(device.lastUsed, Date.now(), getLang() === "zh" ? "zh-CN" : "en");
  const quality = !session && device.quality && (preset ? presetName(preset) : t("connect.customQuality"));
  const subtitle = [status, quality].filter(Boolean).join(" · ");
  const presenceLabel = !session && online !== undefined ? t(online ? "devices.online" : "devices.offline") : undefined;
  const detail = [
    t("connect.desktop"), title, presenceLabel, device.name !== title && device.name, device.os, code !== title && code, subtitle,
  ].filter(Boolean).join(" · ");
  const meta = (
    <span className="device-sub">
      {session ? (
        <span className={`dot ${session.state}`} aria-hidden="true" />
      ) : presenceLabel && (
        <span className={`dot ${online ? "online" : "offline"}`} role="img" aria-label={presenceLabel} title={presenceLabel} />
      )}
      {!session && windowsOrMac && device.autoPrivacy && (
        <span className="device-pref-icon" title={t("devices.autoPrivacy")}>
          <IconShield size={14} /><span className="visually-hidden">{t("devices.autoPrivacy")}</span>
        </span>
      )}
      {!session && isComputer && device.autoHostMute && (
        <span className="device-pref-icon" title={t("devices.autoHostMute")}>
          <IconVolumeOff size={14} /><span className="visually-hidden">{t("devices.autoHostMute")}</span>
        </span>
      )}
      {!session && isComputer && device.autoCamera && (
        <span className="device-pref-icon" title={t("devices.autoCamera")}>
          <IconCamera size={14} /><span className="visually-hidden">{t("devices.autoCamera")}</span>
        </span>
      )}
      <span>{code}</span>
      {subtitle && <span className="ellipsis">· {subtitle}</span>}
    </span>
  );
  const summary = (
    <>
      <span className="avatar"><Icon size={19} /></span>
      <span className="device-meta">
        {editing ? (
          <input className="device-rename" autoFocus defaultValue={title} maxLength={60} aria-label={t("devices.rename")}
            autoComplete="off" spellCheck={false} enterKeyHint="done"
            onFocus={(e) => e.currentTarget.select()}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
              if (e.key === "Escape") e.currentTarget.value = title;
              if (e.key === "Escape" || e.key === "Enter") {
                e.preventDefault();
                e.currentTarget.blur();
              }
            }}
            onBlur={(e) => {
              if (e.currentTarget.value !== title) renameDevice(device, e.currentTarget.value);
              setEditing(false);
            }} />
        ) : (
          <>
            <span className="visually-hidden">{t("connect.desktop")} </span>
            <span className="device-name ellipsis">{title}</span>
            {device.os && <span className="visually-hidden">{device.os}</span>}
          </>
        )}
        {meta}
      </span>
    </>
  );
  return (
    <li className={`device-item ${session ? "open" : ""}`}
      // 按下时先别让上一行失焦收起：列表会移动，松手时可能点不到原来的按钮。
      // 点击标签时也要等浏览器把焦点交给开关。
      onMouseDown={(e) => {
        if (e.target instanceof Element && e.target.closest("button, label")) e.preventDefault();
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setExpanded(false);
      }}
      onKeyDown={(e) => {
        if (expanded && e.key === "Escape") {
          setExpanded(false);
          more.current?.focus();
        }
      }}>
      {editing ? (
        <div className="device-main">{summary}</div>
      ) : (
        <button type="button" className="device-main device-open" title={detail}
          disabled={(disabled || !videoReady) && (!session || session.state === "closed")} onClick={open("desktop")}>
          {summary}
        </button>
      )}
      {isComputer && (
        <button type="button" className="icon-btn" disabled={disabled} title={t("devices.terminal")}
          aria-label={`${t("connect.openTerminal")} · ${title}`} onClick={open("terminal")}>
          <IconTerminal size={17} />
        </button>
      )}
      <button type="button" ref={more} className="icon-btn more" aria-label={moreLabel} title={moreLabel}
        aria-expanded={expanded} onClick={(e) => {
          e.currentTarget.focus({ preventScroll: true });
          setExpanded(!expanded);
        }}><IconMore size={21} /></button>
      {expanded && (
        <div className="device-actions" ref={actions}>
          <div className="device-modes" role="group" aria-label={t("connect.mode")}>
            <button type="button" disabled={disabled || !videoReady} onClick={open("viewOnly")} title={t("connect.viewOnlyTip")}>
              <IconEye size={17} />{t("connect.viewOnly")}
            </button>
            {isComputer && (
              <button type="button" disabled={disabled} onClick={open("terminal")} title={t("devices.terminal")}>
                <IconTerminal size={17} />{t("connect.openTerminal")}
              </button>
            )}
            {windowsOrMac && (
              <button type="button" disabled={disabled || !videoReady} onClick={open("extension")}>
                <IconExtension size={17} />{t("connect.extension")}
              </button>
            )}
            {platform === "windows" && (
              <button type="button" disabled={disabled || !videoReady} onClick={open("application")} title={t("apps.choose")}>
                <IconAppWindow size={17} />{t("connect.application")}
              </button>
            )}
          </div>
          {isComputer && (
            <div className="device-power" role="group" aria-label={t("devices.powerMenu")}>
              <button type="button" disabled={disabled} title={t("devices.lockScreen")}
                onClick={() => {
                  if (!device.hostKey) { setPowerError(t("devices.pairFirst")); return; }
                  setPowerError(null);
                  void deviceAction(device, "lockScreen").then(() => setExpanded(false), () => setPowerError(t("devices.actionFailed")));
                }}><IconLock size={16} />{t("devices.lockScreen")}</button>
              <button type="button" className="danger" disabled={disabled} title={t("devices.restart")}
                onClick={() => {
                  if (!device.hostKey) { setPowerError(t("devices.pairFirst")); return; }
                  if (!window.confirm(t("devices.confirmRestart", { name: title }))) return;
                  setPowerError(null);
                  void deviceAction(device, "restart").then(() => setExpanded(false), () => setPowerError(t("devices.actionFailed")));
                }}><IconRefresh size={16} />{t("devices.restart")}</button>
              <button type="button" className="danger" disabled={disabled} title={t("devices.shutdown")}
                onClick={() => {
                  if (!device.hostKey) { setPowerError(t("devices.pairFirst")); return; }
                  if (!window.confirm(t("devices.confirmShutdown", { name: title }))) return;
                  setPowerError(null);
                  void deviceAction(device, "shutdown").then(() => setExpanded(false), () => setPowerError(t("devices.actionFailed")));
                }}><IconPower size={16} />{t("devices.shutdown")}</button>
            </div>
          )}
          {powerError && <p className="device-power-error" role="alert">{powerError}</p>}
          {isComputer && (
            <div className="device-preferences">
              {windowsOrMac && (
                <ToggleRow
                  title={t("devices.autoPrivacy")}
                  desc={t("devices.autoPrivacyHint")}
                  checked={device.autoPrivacy === true}
                  onChange={(on) => setAutoPrivacy(device, on)}
                />
              )}
              <ToggleRow
                title={t("devices.autoHostMute")}
                desc={t("devices.autoHostMuteHint")}
                checked={device.autoHostMute === true}
                onChange={(on) => setAutoHostMute(device, on)}
              />
              <ToggleRow
                title={t("devices.autoCamera")}
                desc={t("devices.autoCameraHint")}
                checked={device.autoCamera === true}
                onChange={(on) => setAutoCamera(device, on)}
              />
            </div>
          )}
          {api.pane && (
            <button type="button" disabled={disabled} title={t("files.title")} onClick={() => { setExpanded(false); openTransfer(device.code); }}>
              <IconFolder size={17} />{t("files.title")}
            </button>
          )}
          <button type="button" onClick={() => { setExpanded(false); setEditing(true); }}><IconPencil size={16} />{t("devices.rename")}</button>
          <button type="button" onClick={onForget}><IconTrash size={16} />{t("devices.forget")}</button>
        </div>
      )}
    </li>
  );
}
