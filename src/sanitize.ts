import DOMPurify from "dompurify";

// Exactly what the TipTap extensions enabled in the editors can produce. Images are attachments,
// rendered separately, so `img` is not part of note content.
const ALLOWED_TAGS = [
  "p", "br", "hr", "h1", "h2", "strong", "b", "em", "i", "u", "s", "code", "pre",
  "blockquote", "ul", "ol", "li", "a", "label", "input", "span", "div",
];
const ALLOWED_ATTR = ["href", "target", "rel", "start", "type", "checked", "data-type", "data-checked"];

/**
 * Makes note HTML safe to insert in the DOM. Notes can come from imported backups, shared vaults
 * and synced folders, and any script running in the app window could read every unlocked vault.
 */
export function sanitizeNoteHtml(html: string): string {
  return DOMPurify.sanitize(html, {
    ALLOWED_TAGS,
    ALLOWED_ATTR,
    ALLOW_DATA_ATTR: false,
    ALLOW_ARIA_ATTR: false,
  });
}
