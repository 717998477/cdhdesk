import { useLayoutEffect, useState } from "react";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { pageFullscreen, SHORTCUT_MODES, type ShortcutStatus } from "../lib/keyboard-lock";
import { OS } from "../lib/platform";
import type { RemoteSession } from "../lib/session";
import { IconCheck, IconKeyboard, IconWarn } from "./Icons";

// 只有 Windows 桌面版的 WebView2 能在保持原窗口大小的同时进入网页全屏并锁定键盘。
const WINDOWED = api.kind === "desktop" && OS === "win";

export function ShortcutPicker({ s }: { s: RemoteSession }) {
  const t = useT();
  if (!WINDOWED || s.hostPlatform === "ios") return null;
  return (
    <>
      <div className="dd-sep" />
      <fieldset className="shortcut-modes" aria-describedby="shortcut-hint">
        <legend className="pop-title">{t("shortcuts.title")}</legend>
        {SHORTCUT_MODES.map((mode) => (
          <label key={mode} className="dd-item toggle">
            {t(`shortcuts.${mode}`)}
            <input type="radio" className="visually-hidden" name="shortcuts" value={mode} checked={s.shortcutMode === mode}
              onChange={() => s.setShortcutMode(mode)} />
            <IconCheck className="choice-check" />
          </label>
        ))}
        <div id="shortcut-hint" className="dd-foot muted small">{t("shortcuts.hint")}</div>
      </fieldset>
    </>
  );
}

/** 主窗口和每个独立窗口只管自己的画面。仅观看、等首帧、重连时不占用快捷键。 */
export function SystemShortcuts({ s, screen, fullscreen }: {
  s: RemoteSession; screen: HTMLElement; fullscreen: boolean;
}) {
  const t = useT();
  const [status, setStatus] = useState<ShortcutStatus>("off");
  const mode = !s.canCaptureKeyboard ? "local" : WINDOWED ? s.shortcutMode : "fullscreen";
  useLayoutEffect(() => {
    setStatus("off");
    return pageFullscreen(screen.ownerDocument).bind(screen, mode, setStatus);
  }, [screen, mode]);

  if (fullscreen || mode !== "focus" || status === "off") return null;
  return status === "locked" ? (
    <span className="badge" role="status" title={t("shortcuts.hint")}><IconKeyboard size={15} />{t("shortcuts.locked")}</span>
  ) : (
    <span className="badge warn" role="status"><IconWarn size={15} />{t("shortcuts.failed")}</span>
  );
}
