import { useId } from "react";
import { EXTENSION_POSITIONS, type ExtensionPosition } from "../lib/api";
import { useT } from "../lib/i18n";
import { LiquidChoices } from "./LiquidGlass";

export function ExtensionPositionPicker({ value = "right", disabled, onChange }: {
  value?: ExtensionPosition; disabled: boolean; onChange: (position: ExtensionPosition) => void;
}) {
  const t = useT();
  const id = useId();
  return (
    <div className="field extension-position">
      <span className="field-label" id={id}>{t("extension.position")}</span>
      <LiquidChoices count={EXTENSION_POSITIONS.length} index={EXTENSION_POSITIONS.indexOf(value)}
        aria-labelledby={id} disabled={disabled}>
        {EXTENSION_POSITIONS.map((position) => (
          <label key={position} htmlFor={`${id}-${position}`}>
            <input type="radio" name={id} id={`${id}-${position}`} value={position}
              checked={value === position} onChange={() => onChange(position)} />
            <span>{t(`extension.${position}`)}</span>
          </label>
        ))}
      </LiquidChoices>
    </div>
  );
}
