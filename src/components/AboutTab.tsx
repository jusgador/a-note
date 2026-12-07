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

/** Copied from public/ into the app by Vite; about 1 MB, so it is only read when asked for. */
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

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  useEffect(() => {
    let active = true;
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
  }, []);

  const shown = useMemo(
    () => (notices ? filterPackages(notices.packages, query) : []),
    [notices, query]
  );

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
        <p className="text-xs text-[#57534e] leading-relaxed">
          {t(
            "O A Note inclui bibliotecas de terceiros, cada uma sob a sua licença. Toque num item para ver os avisos de copyright e o texto da licença.",
            "A Note includes third-party libraries, each under its own license. Select an item to see its copyright notices and license text."
          )}
        </p>

        {loadError && (
          <p className="text-xs text-rose-700">
            {t(
              "Não foi possível carregar a lista de licenças.",
              "The license list could not be loaded."
            )}
          </p>
        )}
        {!notices && !loadError && (
          <p className="text-xs text-[#78716c]">{t("Carregando...", "Loading...")}</p>
        )}

        {notices && (
          <>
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

            <ul className="rounded-lg border border-[#e5dfd3] bg-white divide-y divide-[#eee8dd]">
              {shown.map((p) => {
                const key = `${p.ecosystem}:${p.name}:${p.version}`;
                const isOpen = expanded === key;
                return (
                  <li key={key}>
                    <button
                      type="button"
                      aria-expanded={isOpen}
                      onClick={() => setExpanded(isOpen ? null : key)}
                      className="w-full text-left px-2.5 py-1.5 flex items-start gap-1.5 hover:bg-amber-50"
                    >
                      {isOpen ? (
                        <ChevronDown className="w-3.5 h-3.5 shrink-0 mt-0.5 text-[#78716c]" />
                      ) : (
                        <ChevronRight className="w-3.5 h-3.5 shrink-0 mt-0.5 text-[#78716c]" />
                      )}
                      <span className="min-w-0 flex-1">
                        <span className="block text-xs font-semibold text-[#292524] break-words">
                          {p.name} <span className="font-normal text-[#78716c]">{p.version}</span>
                        </span>
                        <span className="block text-[10px] text-[#78716c] break-words">
                          {p.license} · {ECOSYSTEM_LABEL[p.ecosystem]} ·{" "}
                          {p.platforms.map((x) => (x === "windows" ? "Windows" : "Android")).join(", ")}
                        </span>
                      </span>
                    </button>
                    {isOpen && (
                      <div className="px-2.5 pb-2.5 space-y-2">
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
                            className="max-h-72 overflow-y-auto p-2 rounded-md bg-[#faf7f2] border border-[#eee8dd] text-[10px] leading-snug text-[#44403c] whitespace-pre-wrap break-words font-mono"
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
          </>
        )}
      </section>
    </>
  );
};
