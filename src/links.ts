import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";

type Translate = (pt: string, en: string) => string;

/**
 * The address a note link may open, or `null`. Only absolute web and e-mail addresses: anything
 * else (relative paths, `file:`, `javascript:`, custom schemes) would act on this app or on the
 * computer instead of opening a page.
 */
export function externalLinkTarget(href: string | null | undefined): string | null {
  const value = (href ?? "").trim();
  if (!/^(https?:|mailto:)/i.test(value)) return null;
  try {
    const url = new URL(value);
    return ["http:", "https:", "mailto:"].includes(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}

/**
 * Opens a note link in the system browser, after showing where it really goes. Notes can come
 * from other people (shared vaults, backups), and the visible text of a link says nothing about
 * its destination.
 */
export async function openExternalLink(href: string | null | undefined, t: Translate): Promise<void> {
  const url = externalLinkTarget(href);
  if (!url) return;
  const confirmed = await ask(
    `${t("Abrir este link no navegador?", "Open this link in your browser?")}\n\n${url}`,
    { title: "A Note", kind: "warning" }
  );
  if (confirmed) await invoke("plugin:opener|open_url", { url });
}

/**
 * Click handler for the note editors (TipTap `editorProps.handleDOMEvents`). A link inside a note
 * must never navigate the app window itself: the window would then show a page chosen by whoever
 * wrote the note.
 */
export function linkClickHandler(t: Translate) {
  return (_view: unknown, event: Event): boolean => {
    const target = event.target as Element | null;
    const anchor = target?.closest?.("a[href]");
    if (!anchor) return false;
    event.preventDefault();
    void openExternalLink(anchor.getAttribute("href"), t).catch(() => {});
    return true;
  };
}
