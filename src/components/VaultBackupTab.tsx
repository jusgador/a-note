import React from "react";
import { Archive, HardDriveDownload, HardDriveUpload } from "lucide-react";
import { api, formatBytes, pickSaveFileDialog } from "../api";
import { useI18n } from "../i18n";
import type { VaultSummary } from "../types";
import { FeedbackBox, MAIN_BUTTON, PLAIN_BUTTON, SECTION_TITLE, useActionRunner } from "./settingsUi";

interface VaultBackupTabProps {
  vault: VaultSummary;
  /** Opens the restore window, which shows what is in the file before restoring it. */
  onOpenImportBackupModal: () => void;
}

/** Settings > Vault > Backup: the open vault in a single .sbackup file. */
export const VaultBackupTab: React.FC<VaultBackupTabProps> = ({ vault, onOpenImportBackupModal }) => {
  const { t } = useI18n();
  const { busy, busyAction, feedback, run } = useActionRunner();

  const handleExport = async () => {
    const slug = vault.name.replace(/[^a-zA-Z0-9_-]/g, "_") || t("cofre", "vault");
    const dateStamp = new Date().toISOString().slice(0, 10);
    const dest = await pickSaveFileDialog(
      t(`Exportar backup de "${vault.name}"`, `Export backup of "${vault.name}"`),
      `${slug}_${dateStamp}.sbackup`,
      [{ name: t("Backup A Note (.sbackup)", "A Note Backup (.sbackup)"), extensions: ["sbackup"] }]
    );
    if (!dest) return;
    await run("export", async () => {
      const rep = await api.exportVaultBackup(vault.id, dest);
      return t(
        `Backup exportado (${formatBytes(rep.totalBytes)}, ${rep.blobCount} anexo(s)) em: ${rep.backupPath}`,
        `Backup exported (${formatBytes(rep.totalBytes)}, ${rep.blobCount} attachment(s)) to: ${rep.backupPath}`
      );
    });
  };

  return (
    <div className="space-y-5">
      <FeedbackBox feedback={feedback} />

      <section className="space-y-2.5">
        <h3 className={SECTION_TITLE}>
          <Archive className="w-4 h-4 text-amber-700" />
          {t("Backup em arquivo", "Backup file")}
        </h3>
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3 text-xs">
          <p className="text-[#57534e]">
            {t(
              "Guarda o cofre inteiro, com os anexos, num único arquivo .sbackup. Um cofre criptografado continua criptografado. A sincronização não substitui o backup: o que você apaga aqui também some da nuvem.",
              "Saves the whole vault, with its attachments, in a single .sbackup file. An encrypted vault stays encrypted. Sync does not replace a backup: what you delete here also disappears from the cloud."
            )}
          </p>
          <button type="button" disabled={busy} onClick={() => void handleExport()} className={MAIN_BUTTON}>
            <HardDriveUpload className="w-3.5 h-3.5" />
            {busyAction === "export"
              ? t("Exportando...", "Exporting...")
              : t(`Exportar "${vault.name}" (.sbackup)`, `Export "${vault.name}" (.sbackup)`)}
          </button>
        </div>
      </section>

      <section className="space-y-2.5 pt-3 border-t border-[#e5dfd3]">
        <h3 className={SECTION_TITLE}>
          <HardDriveDownload className="w-4 h-4 text-amber-700" />
          {t("Restaurar", "Restore")}
        </h3>
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3 text-xs">
          <p className="text-[#57534e]">
            {t(
              "Restaurar um backup cria um cofre novo neste aparelho, ao lado dos que já existem. Não mexe no cofre aberto. Antes de restaurar, você vê o que há no arquivo.",
              "Restoring a backup creates a new vault on this device, next to the existing ones. It does not touch the open vault. Before restoring, you see what is in the file."
            )}
          </p>
          <button type="button" disabled={busy} onClick={onOpenImportBackupModal} className={PLAIN_BUTTON}>
            <HardDriveDownload className="w-3.5 h-3.5" />
            {t("Restaurar um backup (cria um cofre novo)", "Restore a backup (creates a new vault)")}
          </button>
        </div>
      </section>
    </div>
  );
};
