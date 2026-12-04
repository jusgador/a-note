import React, { useEffect, useState } from "react";
import { useI18n } from "../i18n";
import type { CloudSyncConfig } from "../types";

interface SyncScheduleProps {
  link: CloudSyncConfig;
  busy: boolean;
  onApply: (intervalSeconds: number, syncOnSave: boolean) => void;
}

const DEFAULT_INTERVAL = 300;

/** When the vault syncs by itself: interval in seconds or minutes, and on every save. */
export const SyncSchedule: React.FC<SyncScheduleProps> = ({ link, busy, onApply }) => {
  const { t } = useI18n();
  const seconds = link.syncIntervalSeconds ?? DEFAULT_INTERVAL;
  const onSave = link.syncOnSave ?? true;
  const [unit, setUnit] = useState<"seconds" | "minutes">("minutes");
  const [value, setValue] = useState(0);

  useEffect(() => {
    const inMinutes = seconds % 60 === 0;
    setUnit(inMinutes ? "minutes" : "seconds");
    setValue(inMinutes ? seconds / 60 : seconds);
  }, [seconds]);

  const every =
    seconds === 0
      ? null
      : seconds % 60 === 0
      ? t(`a cada ${seconds / 60} min`, `every ${seconds / 60} min`)
      : t(`a cada ${seconds} s`, `every ${seconds} s`);
  const parts = [every, onSave ? t("ao salvar", "on save") : null].filter(Boolean);
  const summary = parts.length
    ? parts.join(t(" e ", " and "))
    : t("só quando eu clicar", "only when I click");

  return (
    <details className="pt-2 border-t border-black/10 text-xs">
      <summary className="cursor-pointer font-semibold">
        {t("Sincroniza sozinho: ", "Syncs by itself: ")}
        <span className="font-normal">{summary}</span>
      </summary>
      <div className="mt-2 space-y-2">
        <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
          {[
            { label: "30 s", secs: 30 },
            { label: "1 min", secs: 60 },
            { label: "5 min", secs: 300 },
            { label: "15 min", secs: 900 },
            { label: "Manual", secs: 0 },
          ].map((preset) => (
            <button
              key={preset.secs}
              type="button"
              disabled={busy}
              onClick={() => onApply(preset.secs, onSave)}
              className={`px-2 py-0.5 rounded-full border font-semibold disabled:opacity-45 ${
                seconds === preset.secs
                  ? "bg-[#422006] text-[#fef08a] border-[#422006]"
                  : "bg-white hover:bg-amber-50 border-[#d6cfc2]"
              }`}
            >
              {preset.label}
            </button>
          ))}
          <input
            type="number"
            min={0}
            max={unit === "minutes" ? 1440 : 86400}
            value={value}
            onChange={(e) => setValue(Math.max(0, Number(e.target.value) || 0))}
            aria-label={t("Outro intervalo", "Another interval")}
            title={t(
              "0 para somente manual; mínimo de 10 segundos quando ativo",
              "0 for manual only; minimum 10 seconds when enabled"
            )}
            className="w-16 px-2 py-1 rounded border border-[#d6cfc2] bg-white font-mono text-center"
          />
          <select
            value={unit}
            onChange={(e) => setUnit(e.target.value as "seconds" | "minutes")}
            className="px-2 py-1 rounded border border-[#d6cfc2] bg-white"
          >
            <option value="seconds">{t("segundos", "seconds")}</option>
            <option value="minutes">{t("minutos", "minutes")}</option>
          </select>
          <button
            type="button"
            disabled={busy}
            onClick={() => onApply(unit === "minutes" ? value * 60 : value, onSave)}
            className="px-2.5 py-1 rounded bg-amber-200 hover:bg-amber-300 text-[#422006] font-bold disabled:opacity-45"
          >
            {t("Aplicar", "Apply")}
          </button>
        </div>
        <label className="flex items-center gap-2 text-[11px] cursor-pointer">
          <input
            type="checkbox"
            checked={onSave}
            disabled={busy}
            onChange={(e) => onApply(seconds, e.target.checked)}
            className="accent-amber-700"
          />
          {t(
            "Sincronizar alguns segundos depois de salvar ou apagar uma nota",
            "Sync a few seconds after saving or deleting a note"
          )}
        </label>
      </div>
    </details>
  );
};
