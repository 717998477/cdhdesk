import { useEffect, useId, useState } from "react";
import { watchLocalScreen } from "../lib/actions";
import type { VirtualDisplayStatus } from "../lib/api";
import { extensionResolution, resolutionPresets, screenResolution } from "../lib/connection-form";
import { t } from "../lib/i18n";
import type { RemoteSession } from "../lib/session";

export function useVirtualDisplayFollow(s: RemoteSession) {
  const status = s.virtualDisplay;
  useEffect(() => {
    if (!status?.settings.follow || s.extension || status.state === "shared" || status.state === "applying") return;
    return watchLocalScreen((screen) => {
      const size = extensionResolution({ local: true, width: "", height: "" }, screen);
      const old = status.settings;
      if (s.virtualDisplay === status && size && (size.width !== old.width || size.height !== old.height)) {
        s.configureVirtualDisplay({ ...old, ...size });
      }
    });
  }, [s, status]);
}

export function VirtualDisplayPanel({ s, status }: { s: RemoteSession; status: VirtualDisplayStatus }) {
  const id = useId();
  const initial = status.settings;
  const [screen, setScreen] = useState(screenResolution);
  useEffect(() => watchLocalScreen(setScreen), []);
  const [mode, setMode] = useState(initial.follow ? "local" : initial.width ? "custom" : "host");
  const [width, setWidth] = useState(String(initial.width || status.width || screen.width));
  const [height, setHeight] = useState(String(initial.height || status.height || screen.height));
  const [scale, setScale] = useState(initial.scale);
  const [invalid, setInvalid] = useState(false);
  const sizes = resolutionPresets(screen);
  const busy = status.state === "applying" || status.state === "shared";
  return (
    <form className="virtual-panel" aria-label={t("virtual.title")} onChange={() => setInvalid(false)}
      onSubmit={(event) => {
        event.preventDefault();
        const size = mode === "host" ? { width: 0, height: 0 }
          : extensionResolution({ local: mode === "local", width, height }, screen);
        if (!size) {
          setInvalid(true);
          event.currentTarget.querySelector<HTMLElement>(mode === "local" ? "select" : "input")?.focus();
          return;
        }
        s.configureVirtualDisplay({ ...size, scale, follow: mode === "local" });
      }}>
      <strong>{t("virtual.title")}</strong>
      {!s.extension && <>
        <label htmlFor={`${id}-size`}>{t("virtual.resolution")}</label>
        <select className="text-input" id={`${id}-size`} name="resolution" disabled={busy} value={mode}
          onChange={(e) => {
            const value = e.currentTarget.value;
            const preset = sizes[Number(value)];
            if (preset) {
              setWidth(String(preset.width));
              setHeight(String(preset.height));
            }
            setMode(preset ? "custom" : value);
          }}>
          <option value="host">{t("virtual.primary")}</option>
          <option value="local">{t("virtual.follow")} · {screen.width} × {screen.height}</option>
          <option value="custom">{t("extension.custom")}</option>
          <optgroup label={t("extension.presets")}>
            {sizes.map((p, i) => <option key={i} value={i}>{p.width} × {p.height}</option>)}
          </optgroup>
        </select>
        {mode === "custom" && <div className="virtual-size">
          {(["width", "height"] as const).map((axis) => (
            <div key={axis}>
              <label htmlFor={`${id}-${axis}`}>{t(`extension.${axis}`)}</label>
              <input type="number" className="text-input" min={320} max={8192} inputMode="numeric"
                required id={`${id}-${axis}`} name={axis} disabled={busy} aria-invalid={invalid}
                aria-describedby={invalid ? `${id}-error` : undefined}
                value={axis === "width" ? width : height}
                onChange={(e) => (axis === "width" ? setWidth : setHeight)(e.currentTarget.value)} />
            </div>
          ))}
        </div>}
        {invalid && <span role="alert" className="field-error" id={`${id}-error`}>{t("extension.invalid")}</span>}
      </>}
      <label htmlFor={`${id}-scale`}>{t("virtual.scale")}</label>
      <select className="text-input" id={`${id}-scale`} name="scale" disabled={busy} value={scale}
        onChange={(e) => setScale(Number(e.currentTarget.value))}>
        <option value={0}>{t("virtual.primary")}</option>
        <option value={1}>{t("virtual.recommended")}</option>
        {[100, 125, 150, 175, 200].map((n) => <option value={n} key={n}>{n}%</option>)}
      </select>
      <div className="field-hint" role="status">
        {status.width > 0 && <div>{status.width} × {status.height}{status.scale ? ` · ${status.scale}%` : ""}</div>}
        {t(`virtual.${status.state}`)}
      </div>
      <button type="submit" className="primary-btn small" disabled={busy}>{t("virtual.apply")}</button>
    </form>
  );
}
