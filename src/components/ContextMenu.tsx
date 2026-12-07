import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check } from "lucide-react";
import { useAndroidBack } from "../androidBack";
import { useI18n } from "../i18n";
import { NOTE_COLORS, type CustomColor, type ThemePreset } from "../types";

export type ContextMenuEntry =
  | {
      type: "item";
      id: string;
      label: string;
      icon?: React.ReactNode;
      danger?: boolean;
      disabled?: boolean;
      onSelect: () => void;
    }
  | {
      type: "divider";
      id: string;
    }
  | {
      type: "colors";
      id: string;
      currentColor: string;
      customColors: CustomColor[];
      onSelectColor: (colorId: string) => void;
    };

interface ContextMenuProps {
  x: number;
  y: number;
  theme: ThemePreset;
  entries: ContextMenuEntry[];
  onClose: () => void;
}

export const ContextMenu: React.FC<ContextMenuProps> = ({
  x,
  y,
  theme,
  entries,
  onClose,
}) => {
  const { t, colorLabel } = useI18n();
  const menuRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useAndroidBack(true, () => onClose());

  useLayoutEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 8;
    const left = Math.max(pad, Math.min(x, window.innerWidth - rect.width - pad));
    const top = Math.max(pad, Math.min(y, window.innerHeight - rect.height - pad));
    setPos({ left, top });
  }, [x, y, entries]);

  useEffect(() => {
    const handlePointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        onClose();
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    const handleDismiss = () => onClose();

    window.addEventListener("mousedown", handlePointerDown, true);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleDismiss);
    window.addEventListener("blur", handleDismiss);
    window.addEventListener("scroll", handleDismiss, true);
    return () => {
      window.removeEventListener("mousedown", handlePointerDown, true);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleDismiss);
      window.removeEventListener("blur", handleDismiss);
      window.removeEventListener("scroll", handleDismiss, true);
    };
  }, [onClose]);

  const isModern = theme === "modern";
  const surfaceClass = isModern
    ? "bg-slate-900/95 text-slate-100 border-white/15 shadow-2xl backdrop-blur-xl"
    : theme === "minimal"
    ? "bg-white text-zinc-900 border-zinc-200 shadow-xl"
    : "bg-[#faf7f2] text-[#292524] border-[#d6cfc2] shadow-xl";

  const dividerClass = isModern ? "border-white/10" : "border-black/10";

  return (
    <div
      ref={menuRef}
      role="menu"
      onContextMenu={(e) => e.preventDefault()}
      style={{ left: pos.left, top: pos.top }}
      className={`fixed z-[70] min-w-[210px] max-w-[260px] py-1.5 rounded-xl border text-xs select-none ${surfaceClass}`}
    >
      {entries.map((entry) => {
        if (entry.type === "divider") {
          return <div key={entry.id} className={`my-1 border-t ${dividerClass}`} />;
        }

        if (entry.type === "colors") {
          const allSwatches = [
            ...NOTE_COLORS.map((c) => ({ id: c.id, label: colorLabel(c.id, c.label), hex: c.swatch })),
            ...entry.customColors.map((c) => ({ id: c.id, label: c.label, hex: c.hex })),
          ];
          return (
            <div key={entry.id} className="px-2.5 py-1.5 space-y-1.5">
              <div className="text-[10px] font-semibold uppercase tracking-wider opacity-60">
                {t("Cor do Post-it", "Note Color")}
              </div>
              <div className="flex flex-wrap gap-1.5">
                {allSwatches.map((sw) => {
                  const selected = entry.currentColor === sw.id;
                  return (
                    <button
                      key={sw.id}
                      type="button"
                      title={sw.label}
                      onClick={() => {
                        entry.onSelectColor(sw.id);
                        onClose();
                      }}
                      style={{ backgroundColor: sw.hex }}
                      className={`w-5 h-5 rounded-full border flex items-center justify-center transition-transform hover:scale-110 ${
                        selected
                          ? "border-black/70 ring-2 ring-amber-500/70"
                          : "border-black/20"
                      }`}
                    >
                      {selected && <Check className="w-3 h-3 text-black/80" />}
                    </button>
                  );
                })}
              </div>
            </div>
          );
        }

        return (
          <button
            key={entry.id}
            type="button"
            role="menuitem"
            disabled={entry.disabled}
            onClick={() => {
              if (entry.disabled) return;
              onClose();
              entry.onSelect();
            }}
            className={`w-full px-3 py-1.5 text-left flex items-center gap-2.5 transition disabled:opacity-40 disabled:cursor-not-allowed ${
              entry.danger
                ? isModern
                  ? "text-rose-400 hover:bg-rose-500/20"
                  : "text-rose-700 hover:bg-rose-100/80"
                : isModern
                ? "hover:bg-white/10"
                : "hover:bg-black/[0.06]"
            }`}
          >
            {entry.icon && <span className="w-3.5 h-3.5 shrink-0 flex items-center justify-center opacity-85">{entry.icon}</span>}
            <span className="truncate">{entry.label}</span>
          </button>
        );
      })}
    </div>
  );
};
