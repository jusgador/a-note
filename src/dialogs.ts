import { ask } from "@tauri-apps/plugin-dialog";

type Translate = (pt: string, en: string) => string;

/**
 * Asks the user to confirm an action, with the buttons in the app's language. Without labels the
 * native dialog shows the system's own words, which on Android are always in English ("No/Yes").
 */
export function confirmDialog(t: Translate, text: string, okLabel: string): Promise<boolean> {
  return ask(text, {
    title: "A Note",
    kind: "warning",
    okLabel,
    cancelLabel: t("Cancelar", "Cancel"),
  });
}
