import React, { useEffect, useMemo, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { ChevronDown, ChevronRight, FileText, Info, Search } from "lucide-react";
import { useI18n } from "../i18n";
import { openExternalLink } from "../links";

/** One third-party component shipped inside the app (scripts/third-party-notices.mjs). */
export interface ThirdPartyPackage {
  ecosystem: "rust" | "npm" | "android";
  name: string;
  version: string;
  license: string;
  platforms: ("windows" | "android")[];
  url: string;
  /** Ids into ThirdPartyNotices.texts: the copyright notices and license texts it requires. */
  texts: string[];
}

export interface ThirdPartyNotices {
  format: number;
  packages: ThirdPartyPackage[];
  texts: Record<string, string>;
}

/** Copied from public/ into the app by Vite; megabytes of license texts, so it is only read when
 *  the list is opened. */
export const NOTICES_URL = "/third-party-notices.json";
const REPOSITORY_URL = "https://github.com/jusgador/a-note";

export function filterPackages(packages: ThirdPartyPackage[], query: string): ThirdPartyPackage[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return packages;
  return packages.filter((p) => {
    const haystack = `${p.name} ${p.version} ${p.license}`.toLowerCase();
    return words.every((w) => haystack.includes(w));
  });
}

const ECOSYSTEM_LABEL: Record<ThirdPartyPackage["ecosystem"], string> = {
  rust: "Rust",
  npm: "npm",
  android: "Java/Kotlin",
};

export const AboutTab: React.FC = () => {
  const { t } = useI18n();
  const [version, setVersion] = useState<string | null>(null);
  const [notices, setNotices] = useState<ThirdPartyNotices | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);
  /** The list stays closed until asked for: it has hundreds of items. */
  const [listOpen, setListOpen] = useState(false);

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!listOpen || notices) return;
    let active = true;
    setLoadError(false);
    fetch(NOTICES_URL)
      .then((r) => {
        if (!r.ok) throw new Error(String(r.status));
        return r.json() as Promise<ThirdPartyNotices>;
      })
      .then((data) => {
        if (active) setNotices(data);
      })
      .catch(() => {
        if (active) setLoadError(true);
      });
    return () => {
      active = false;
    };
  }, [listOpen, notices]);

  const shown = useMemo(
    () => (notices ? filterPackages(notices.packages, query) : []),
    [notices, query]
  );

  const counts = useMemo(() => {
    const byEcosystem = { rust: 0, npm: 0, android: 0 };
    for (const p of notices?.packages ?? []) byEcosystem[p.ecosystem] += 1;
    return byEcosystem;
  }, [notices]);

  const open = (url: string) => void openExternalLink(url, t).catch(() => {});

  return (
    <>
      <section className="space-y-2.5">
        <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
          <Info className="w-4 h-4 text-amber-700" />
          A Note{version ? ` ${version}` : ""}
        </h3>
        <div className="p-3 rounded-lg bg-white border border-[#e5dfd3] text-xs text-[#44403c] space-y-2 leading-relaxed">
          <p>
            {t(
              "Software livre, distribuído sob a GNU General Public License, versão 3 ou posterior (GPL-3.0-or-later), sem nenhuma garantia.",
              "Free software, distributed under the GNU General Public License, version 3 or later (GPL-3.0-or-later), without any warranty."
            )}
          </p>
          <div className="flex flex-wrap gap-x-4 gap-y-1">
            <button
              type="button"
              onClick={() => open(REPOSITORY_URL)}
              className="text-[11px] font-semibold text-amber-800 hover:underline"
            >
              {t("Código-fonte", "Source code")}
            </button>
            <button
              type="button"
              onClick={() => open("https://www.gnu.org/licenses/gpl-3.0.html")}
              className="text-[11px] font-semibold text-amber-800 hover:underline"
            >
              {t("Texto da GPL-3.0", "GPL-3.0 text")}
            </button>
          </div>
        </div>
      </section>

      <section className="space-y-2.5">
        <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
          <FileText className="w-4 h-4 text-amber-700" />
          {t("Licenças de terceiros", "Third-party licenses")}
        </h3>
        <div className="p-3 rounded-lg bg-white border border-[#e5dfd3] text-xs text-[#44403c] space-y-2 leading-relaxed">
          <p>
            {t(
              "O A Note inclui bibliotecas de terceiros, cada uma sob a sua licença, com os avisos de copyright que elas exigem.",
              "A Note includes third-party libraries, each under its own license, with the copyright notices they require."
            )}
          </p>
          <button
            type="button"
            aria-expanded={listOpen}
            onClick={() => setListOpen((v) => !v)}
            className="inline-flex items-center gap-1 text-[11px] font-semibold text-amber-800 hover:underline"
          >
            {listOpen ? (
              <ChevronDown className="w-3.5 h-3.5" />
            ) : (
              <ChevronRight className="w-3.5 h-3.5" />
            )}
            {listOpen
              ? t("Ocultar a lista", "Hide the list")
              : t("Ver bibliotecas e licenças", "See libraries and licenses")}
          </button>
        </div>

        {listOpen && loadError && (
          <p className="text-xs text-rose-700">
            {t(
              "Não foi possível carregar a lista de licenças.",
              "The license list could not be loaded."
            )}
          </p>
        )}
        {listOpen && !notices && !loadError && (
          <p className="text-xs text-[#78716c]">{t("Carregando...", "Loading...")}</p>
        )}

        {listOpen && notices && (
          <div data-license-list className="space-y-2">
            <p className="text-[11px] text-[#78716c]">
              {t(
                `${notices.packages.length} bibliotecas: ${counts.rust} Rust, ${counts.npm} npm, ${counts.android} Java/Kotlin. Toque numa para ver o texto da licença.`,
                `${notices.packages.length} libraries: ${counts.rust} Rust, ${counts.npm} npm, ${counts.android} Java/Kotlin. Select one to see its license text.`
              )}
            </p>
            <label className="flex items-center gap-2 px-2.5 py-1.5 rounded-lg bg-white border border-[#d6cfc2] focus-within:ring-1 focus-within:ring-amber-400">
              <Search className="w-3.5 h-3.5 shrink-0 text-[#78716c]" />
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t("Buscar por nome ou licença", "Search by name or license")}
                className="flex-1 min-w-0 bg-transparent text-xs outline-none"
              />
              <span className="text-[10px] text-[#78716c] whitespace-nowrap">
                {shown.length} / {notices.packages.length}
              </span>
            </label>

            {/* Scrolls inside its own box instead of stretching the whole screen */}
            <ul className="max-h-[45vh] overflow-y-auto overscroll-contain rounded-lg border border-[#e5dfd3] bg-white divide-y divide-[#eee8dd]">
              {shown.map((p) => {
                const key = `${p.ecosystem}:${p.name}:${p.version}`;
                const isOpen = expanded === key;
                return (
                  <li key={key}>
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      onClick={() => setExpanded(isOpen ? null : key)}
                      className="w-full text-left px-2.5 py-1 flex items-center gap-1.5 hover:bg-amber-50"
                    >
                      {isOpen ? (
                        <ChevronDown className="w-3 h-3 shrink-0 text-[#78716c]" />
                      ) : (
                        <ChevronRight className="w-3 h-3 shrink-0 text-[#78716c]" />
                      )}
                      <span className="min-w-0 flex-1 truncate text-[11px] text-[#292524]">
                        <span className="font-semibold">{p.name}</span>{" "}
                        <span className="text-[#78716c]">{p.version}</span>
                      </span>
                      <span className="max-w-[45%] shrink-0 truncate text-[10px] text-[#78716c]">
                        {p.license}
                      </span>
                    </button>
                    {isOpen && (
                      <div className="px-2.5 pb-2.5 space-y-2">
                        <p className="text-[10px] text-[#78716c] break-words">
                          {p.license} · {ECOSYSTEM_LABEL[p.ecosystem]} ·{" "}
                          {p.platforms.map((x) => (x === "windows" ? "Windows" : "Android")).join(", ")}
                        </p>
                        <button
                          type="button"
                          onClick={() => open(p.url)}
                          className="text-[11px] font-semibold text-amber-800 hover:underline break-all text-left"
                        >
                          {p.url}
                        </button>
                        {p.texts.map((id) => (
                          <pre
                            key={id}
                            className="max-h-60 overflow-y-auto p-2 rounded-md bg-[#faf7f2] border border-[#eee8dd] text-[10px] leading-snug text-[#44403c] whitespace-pre-wrap break-words font-mono"
                          >
                            {notices.texts[id]}
                          </pre>
                        ))}
                      </div>
                    )}
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </section>
    </>
  );
};
