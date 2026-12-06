import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * On Android the system file dialog answers with a `content://` address instead of a path. The
 * app keeps that address to read or write the file, and shows the user the file's name.
 */
export function isContentUri(path: string): boolean {
  return path.startsWith("content://");
}

function baseName(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

/** Like `usePickedFileLabel`, outside a component. */
export async function pickedFileLabel(path: string): Promise<string> {
  if (!isContentUri(path)) return path;
  const name = await invoke<string>("picked_file_name", { path }).catch(() => "");
  return name || baseName(decodeURIComponent(path));
}

/** The name to show for a picked file: its name for an Android address, the path otherwise. */
export function usePickedFileLabel(path: string): string {
  const [name, setName] = useState<string | null>(null);
  useEffect(() => {
    setName(null);
    if (!isContentUri(path)) return;
    let current = true;
    invoke<string>("picked_file_name", { path })
      .then((n) => {
        if (current) setName(n || null);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [path]);
  if (!isContentUri(path)) return path;
  return name ?? baseName(decodeURIComponent(path));
}
