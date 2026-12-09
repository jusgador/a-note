import React, { useState } from "react";
import { AlertTriangle } from "lucide-react";
import { useI18n } from "../i18n";
import type { VaultSummary } from "../types";

/**
 * Tells the user that the vault file in the folder lacked what this device had last saved, and
 * that the app brought it back from the device's own copy. Shown until dismissed or until the
 * vault is locked; another occurrence (another `at`) is shown again.
 */
export const RestoredNotice: React.FC<{ vault: VaultSummary | null | undefined }> = ({ vault }) => {
  const { t } = useI18n();
  const [dismissed, setDismissed] = useState<string | null>(null);
  const restored = vault?.restoredFromOwnCopy;
  if (!vault || !restored) return null;
  const key = `${vault.id}:${restored.at}`;
  if (dismissed === key) return null;

  const n = restored.notes;
  const what =
    n > 0
      ? t(
          `O A Note juntou de volta o que faltava (${n} ${n === 1 ? "nota" : "notas"}).`,
          `A Note brought back what was missing (${n} ${n === 1 ? "note" : "notes"}).`
        )
      : t("O A Note juntou de volta o que faltava.", "A Note brought back what was missing.");

  return (
    <div
      role="status"
      className="px-4 py-2 bg-amber-100 border-b border-amber-300 text-xs text-[#422006] flex items-start gap-2"
    >
      <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-700" />
      <span className="min-w-0 flex-1">
        {t(
          "O arquivo deste cofre na pasta não tinha o que este aparelho gravou por último: foi trocado por uma versão mais antiga, ou pela de um aparelho que ainda não tinha recebido essas alterações.",
          "The file of this vault in its folder did not have what this device last saved: it was replaced by an older version, or by the one of a device that had not received those changes yet."
        )}{" "}
        {what}{" "}
        {t(
          "Se não foi você, confira quem mais tem acesso à pasta do cofre ou à conta da nuvem.",
          "If that was not you, check who else can reach the vault folder or the cloud account."
        )}
      </span>
      <button
        type="button"
        onClick={() => setDismissed(key)}
        className="shrink-0 px-2 py-0.5 rounded border border-amber-400 bg-amber-50 hover:bg-amber-200 font-medium"
      >
        {t("Entendi", "Got it")}
      </button>
    </div>
  );
};
