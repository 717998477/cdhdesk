import { useEffect, useRef, useState } from "react";
import { forgetDevice, openSession, openTerminal, renameDevice, resetDraft, restoreDevice, setAutoPrivacy } from "../lib/actions";
import { api, type SavedDevice } from "../lib/api";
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
  IconAndroid, IconApple, IconAppWindow, IconFolder, IconHistory, IconLayers, IconLinux, IconMonitor,
  IconMore, IconPencil, IconPlus, IconSearch, IconShield, IconTerminal, IconTrash, IconWindows,
} from "./Icons";
import { openTransfer } from "./TransferView";

const DEVICE_ICONS = {
  mac: IconApple, ios: IconApple, windows: IconWindows, linux: IconLinux, android: IconAndroid, unknown: IconMonitor,
};

/** 网页版的列表只在本次访问中有效；不为显示历史额外存储设备数据。 */
export function DeviceList() {
  const t = useT();
  const relay = useStore(selectedRelay);
  const devices = useStore((s) => s.devices).filter((d) => d.server === relay.server);
  const saved = useStore((s) => s.devicesSaved);
  const saveFailed = useStore((s) => s.devicesSaveFailed);
  const sessions = useStore((s) => s.sessions);
  const busy = useStore((s) => s.draft.busy || s.savingServers);
  const disabled = busy || relay.status.state !== "connected";
  const preset = useStore((s) => s.draft.preset);
  const mode = useStore((s) => s.draft.mode);
  const codec = bestCodec(useStore((s) => s.decoders));
  const [query, setQuery] = useState("");
  const [removed, setRemoved] = useState<SavedDevice | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const web = api.kind === "web";
  const open = new Map(sessions.filter(isDesktop).filter((s) => s.server === relay.server && s.mode === mode).map((s) => [s.code, s]));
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
            <DeviceItem key={`${d.server}/${d.code}`} device={d} session={mode === "application" ? undefined : open.get(d.code)} disabled={disabled}
              mode={mode}
              onOpen={() => mode === "terminal" ? void openTerminal(d.code)
                : void openSession(d.code, d.quality ?? presetSettings(preset, codec), { mode })}
              onApp={() => void openSession(d.code, d.quality ?? presetSettings(preset, codec), { mode: "application" })}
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

function DeviceItem({ device, session, disabled, mode, onOpen, onApp, onForget }: {
  device: SavedDevice;
  session?: RemoteSession;
  disabled: boolean;
  mode: Draft["mode"];
  onOpen: () => void;
  onApp: () => void;
  onForget: () => void;
}) {
  const t = useT();
  useSession(session);
  const [editing, setEditing] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const more = useRef<HTMLButtonElement>(null);
  const actions = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (expanded) actions.current?.scrollIntoView({ block: "nearest" });
  }, [expanded]);
  const title = deviceTitle(device);
  const action = mode === "application" ? t("apps.choose") : mode === "desktop" ? "" : t(`connect.${mode}`);
  const platform = session?.hostPlatform ?? devicePlatform(device.os);
  const canUsePrivacy = platform === "windows" || platform === "mac";
  const Icon = DEVICE_ICONS[platform];
  const preset = device.quality && matchPreset(device.quality);
  const status = session
    ? session.state === "live" ? t("devices.open") : sessionStateText(session)
    : relativeTime(device.lastUsed, Date.now(), getLang() === "zh" ? "zh-CN" : "en");
  const quality = !session && device.quality && (preset ? presetName(preset) : t("connect.customQuality"));
  const detail = [device.name !== title && device.name, device.os, fmtCode(device.code), status, quality].filter(Boolean).join(" · ");
  const meta = (
    <span className="device-sub">
      {session && <span className={`dot ${session.state}`} />}
      {mode === "desktop" && !session && canUsePrivacy && device.autoPrivacy && (
        <span className="device-auto-privacy" title={t("devices.autoPrivacy")}>
          <IconShield size={14} /><span className="visually-hidden">{t("devices.autoPrivacy")}</span>
        </span>
      )}
      <span>{fmtCode(device.code)}</span>
      {status && <span className="ellipsis">· {status}</span>}
      {quality && <span className="ellipsis">· {quality}</span>}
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
            {action && <span className="visually-hidden">{action} </span>}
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
        if (e.target instanceof Element && e.target.closest(".device-open, .more, label")) e.preventDefault();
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
        <button className="device-main device-open" title={action ? `${action} · ${detail}` : detail}
          disabled={disabled && !session} onClick={(e) => {
            e.currentTarget.focus({ preventScroll: true });
            onOpen();
          }}>
          {summary}
        </button>
      )}
      <button ref={more} className="icon-btn more" aria-label={t("devices.actions", { name: title })}
        aria-expanded={expanded} onClick={(e) => {
          e.currentTarget.focus({ preventScroll: true });
          setExpanded(!expanded);
        }}><IconMore size={21} /></button>
      {expanded && (
        <div className="device-actions" ref={actions} onClick={() => setExpanded(false)}>
          {canUsePrivacy && (
            <div className="device-privacy" onClick={(e) => e.stopPropagation()}>
              <ToggleRow
                title={t("devices.autoPrivacy")}
                desc={t("devices.autoPrivacyHint")}
                checked={device.autoPrivacy === true}
                onChange={(on) => setAutoPrivacy(device, on)}
              />
            </div>
          )}
          {mode === "desktop" && platform === "windows" && (
            <button disabled={disabled} onClick={onApp}><IconAppWindow size={17} />{t("apps.choose")}</button>
          )}
          {mode !== "viewOnly" && mode !== "terminal" && (
            <button disabled={disabled} title={t("devices.terminal")} onClick={() => void openTerminal(device.code)}>
              <IconTerminal size={17} />{t("connect.openTerminal")}
            </button>
          )}
          {api.pane && mode !== "viewOnly" && (
            <button disabled={disabled} title={t("files.title")} onClick={() => openTransfer(device.code)}>
              <IconFolder size={17} />{t("files.title")}
            </button>
          )}
          <button onClick={() => setEditing(true)}><IconPencil size={16} />{t("devices.rename")}</button>
          <button onClick={onForget}><IconTrash size={16} />{t("devices.forget")}</button>
        </div>
      )}
    </li>
  );
}
