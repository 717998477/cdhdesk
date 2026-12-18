import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { trackAppearanceSave } from "../lib/actions";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { localImage } from "../lib/local-image";
import { WALLPAPERS, type Wallpaper, type WallpaperPreset } from "../lib/wallpaper";
import { IconCheck, IconImage } from "./Icons";
import { GlassOptics } from "./LiquidGlass";
import smoke from "./smoke.webp";

function useWallpaper() {
  const [scene, setScene] = useState<WallpaperPreset | { url: string }>("smoke");
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState<"wallpaper.invalid" | "wallpaper.temporary" | null>(null);
  const display = (value: Wallpaper) => setScene(typeof value === "string" ? value : { url: URL.createObjectURL(value) });
  useEffect(() => {
    let live = true;
    void api.loadWallpaper().then((value) => {
      if (live) display(value);
    }, () => {
      if (live) setError("wallpaper.temporary");
    }).finally(() => { if (live) setBusy(false); });
    return () => { live = false; };
  }, []);
  useEffect(() => {
    if (typeof scene !== "string") return () => URL.revokeObjectURL(scene.url);
  }, [scene]);
  const save = async (choice: WallpaperPreset | File) => {
    if (busy) return;
    setError(null);
    setBusy(true);
    try {
      const next = typeof choice === "string" ? choice : await localImage(choice, "image/webp");
      display(next);
      await api.saveWallpaper(next).catch(() => setError("wallpaper.temporary"));
    } catch {
      setError("wallpaper.invalid");
    } finally {
      setBusy(false);
    }
  };
  const choose = (choice: WallpaperPreset | File) => trackAppearanceSave(save(choice));
  const invalidPhoto = () => {
    setScene("smoke");
    setError("wallpaper.invalid");
  };
  const current = typeof scene === "string" ? scene : "photo";
  return { current, photo: typeof scene === "string" ? "" : scene.url, busy, error, choose, invalidPhoto };
}

const Appearance = createContext<ReturnType<typeof useWallpaper> | null>(null);

export function WallpaperProvider({ visible, children }: { visible: boolean; children: ReactNode }) {
  const value = useWallpaper();
  const { current, photo } = value;
  const src = current === "photo" ? photo : smoke;
  return (
    <Appearance.Provider value={value}>
      {visible && <GlassOptics />}
      {visible && src && (
        <div className={`wallpaper ${current}`} key={current + src} aria-hidden>
          <img className={`scene ${current}`} src={src} alt="" draggable={false} fetchPriority="high"
            onError={current === "photo" ? value.invalidPhoto : undefined} />
        </div>
      )}
      {children}
    </Appearance.Provider>
  );
}

export function WallpaperPicker() {
  const t = useT();
  const picker = useRef<HTMLInputElement>(null);
  const { current, photo, busy, choose, error } = useContext(Appearance)!;
  const custom = current === "photo";
  return (
    <div className="row stack wallpaper-picker" aria-busy={busy}>
      <div className="field-label">
        <span className="row-title" id="wallpaper-label">{t("wallpaper.title")}</span>
        {current !== "smoke" && (
          <button className="text-btn" disabled={busy} onClick={() => choose("smoke")}>{t("wallpaper.reset")}</button>
        )}
      </div>
      <div className="swatches" role="group" aria-labelledby="wallpaper-label">
        {WALLPAPERS.map((id) => (
          <button key={id} className="swatch" disabled={busy} aria-pressed={current === id} onClick={() => choose(id)}>
            <img className={`scene ${id}`} src={smoke} alt="" />
            <span>{t(`wallpaper.${id}`)}</span>
            {current === id && <IconCheck size={18} />}
          </button>
        ))}
        <button className="swatch upload" disabled={busy} aria-pressed={custom} onClick={() => picker.current?.click()}>
          {custom && photo ? <img className="scene photo" src={photo} alt="" /> : <IconImage size={22} />}
          <span>{t(custom ? "wallpaper.replace" : "wallpaper.photo")}</span>
          {custom && <IconCheck size={18} />}
        </button>
        <input ref={picker} hidden disabled={busy} type="file" accept="image/png,image/jpeg,image/webp" onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (file) choose(file);
        }} />
      </div>
      <p className={error ? "field-error" : "row-desc"} role="status">{t(error ?? "wallpaper.hint")}</p>
    </div>
  );
}
