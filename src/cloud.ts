import type { CloudProvider } from "./types";

export const PROVIDER_LABELS: Record<CloudProvider, string> = {
  googleDrive: "Google Drive",
  oneDrive: "OneDrive",
};

export const CLOUD_PROVIDERS: CloudProvider[] = ["googleDrive", "oneDrive"];

/**
 * Cloud errors come from the backend with what happened and what to do in the first line, and the
 * technical detail, if any, in the following ones (`src-tauri/src/cloud_errors.rs`).
 */
export function splitError(err: unknown): { message: string; detail: string | null } {
  const text = String(err).trim();
  const end = text.indexOf("\n");
  if (end === -1) return { message: text, detail: null };
  return { message: text.slice(0, end).trim(), detail: text.slice(end + 1).trim() || null };
}
