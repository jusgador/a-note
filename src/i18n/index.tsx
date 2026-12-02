import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api } from "../api";
import type { AppLanguage, AppSettings, NoteColorId } from "../types";

export type ResolvedLang = "pt" | "en";

export function detectSystemLang(): ResolvedLang {
  if (typeof navigator === "undefined") return "en";
  const langs =
    navigator.languages && navigator.languages.length > 0
      ? navigator.languages
      : [navigator.language || "en"];
  const primary = (langs[0] || "en").toLowerCase();
  return primary.startsWith("pt") ? "pt" : "en";
}

export function resolveAppLanguage(setting?: string | null): ResolvedLang {
  const norm = (setting || "auto").trim().toLowerCase();
  if (norm === "pt" || norm.startsWith("pt-") || norm.startsWith("pt_")) {
    return "pt";
  }
  if (norm === "en" || norm.startsWith("en-") || norm.startsWith("en_")) {
    return "en";
  }
  return detectSystemLang();
}

const COLOR_LABELS: Record<NoteColorId, { pt: string; en: string }> = {
  yellow: { pt: "Amarelo Clássico", en: "Classic Yellow" },
  mint: { pt: "Menta", en: "Mint" },
  pink: { pt: "Rosa", en: "Pink" },
  sky: { pt: "Azul Céu", en: "Sky Blue" },
  lavender: { pt: "Lavanda", en: "Lavender" },
  peach: { pt: "Pêssego", en: "Peach" },
  cream: { pt: "Papel Creme", en: "Cream Paper" },
  slate: { pt: "Grafite", en: "Slate" },
};

export interface I18nContextValue {
  lang: ResolvedLang;
  locale: "pt-BR" | "en-US";
  languageSetting: AppLanguage;
  setPreviewLanguage: (next: AppLanguage | null) => void;
  t: (pt: string, en: string) => string;
  colorLabel: (id: string, fallback?: string) => string;
}

const I18nContext = createContext<I18nContextValue | null>(null);

export const I18nProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [savedSetting, setSavedSetting] = useState<AppLanguage>("auto");
  const [previewSetting, setPreviewSetting] = useState<AppLanguage | null>(null);

  useEffect(() => {
    let active = true;
    api
      .getSettings()
      .then((s) => {
        if (active && s?.language) {
          setSavedSetting(s.language);
        }
      })
      .catch(() => {});

    let unlisten: (() => void) | null = null;
    listen<AppSettings>("settings:updated", (ev) => {
      if (ev.payload?.language) {
        setSavedSetting(ev.payload.language);
        setPreviewSetting(null);
      }
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  const effectiveSetting = previewSetting ?? savedSetting;
  const lang = useMemo(() => resolveAppLanguage(effectiveSetting), [effectiveSetting]);
  const locale: "pt-BR" | "en-US" = lang === "pt" ? "pt-BR" : "en-US";

  useEffect(() => {
    if (typeof document !== "undefined") {
      document.documentElement.lang = locale;
    }
  }, [locale]);

  const t = useCallback(
    (pt: string, en: string) => (lang === "pt" ? pt : en),
    [lang]
  );

  const colorLabel = useCallback(
    (id: string, fallback?: string) => {
      const entry = COLOR_LABELS[id as NoteColorId];
      if (entry) return lang === "pt" ? entry.pt : entry.en;
      return fallback ?? id;
    },
    [lang]
  );

  const value = useMemo<I18nContextValue>(
    () => ({
      lang,
      locale,
      languageSetting: effectiveSetting,
      setPreviewLanguage: setPreviewSetting,
      t,
      colorLabel,
    }),
    [lang, locale, effectiveSetting, t, colorLabel]
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
};

export function useI18n(): I18nContextValue {
  const ctx = useContext(I18nContext);
  if (!ctx) {
    const lang = detectSystemLang();
    return {
      lang,
      locale: lang === "pt" ? "pt-BR" : "en-US",
      languageSetting: "auto",
      setPreviewLanguage: () => {},
      t: (pt, en) => (lang === "pt" ? pt : en),
      colorLabel: (id, fallback) => {
        const entry = COLOR_LABELS[id as NoteColorId];
        if (entry) return lang === "pt" ? entry.pt : entry.en;
        return fallback ?? id;
      },
    };
  }
  return ctx;
}
