import React, { useEffect, useState } from "react";
import {
  Archive,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Cloud,
  CloudDownload,
  CloudOff,
  FolderPlus,
  HardDriveDownload,
  HardDriveUpload,
  HelpCircle,
  Link2,
  RefreshCw,
  Unlink,
} from "lucide-react";
import { api, formatBytes, pickOpenFileDialog, pickSaveFileDialog } from "../api";
import { useI18n } from "../i18n";
import { openExternalLink } from "../links";
import type {
  AppSettings,
  CloudAccountStatus,
  CloudFolderInfo,
  CloudProvider,
  SaveSettingsResponse,
  VaultSummary,
} from "../types";

interface CloudBackupTabProps {
  draft: AppSettings;
  setDraft: React.Dispatch<React.SetStateAction<AppSettings>>;
  activeVault: VaultSummary | null;
  isMobile?: boolean;
  onSaveSettings: (next: AppSettings) => Promise<SaveSettingsResponse>;
  onVaultsChanged: (preferredVaultId?: string) => void;
  onOpenImportBackupModal: () => void;
}

const PROVIDER_LABELS: Record<CloudProvider, string> = {
  googleDrive: "Google Drive",
  oneDrive: "OneDrive",
};

export const CloudBackupTab: React.FC<CloudBackupTabProps> = ({
  draft,
  setDraft,
  activeVault,
  isMobile = false,
  onSaveSettings,
  onVaultsChanged,
  onOpenImportBackupModal,
}) => {
  const { t, locale } = useI18n();
  const [accounts, setAccounts] = useState<CloudAccountStatus[]>([]);
  const [selectedProvider, setSelectedProvider] = useState<CloudProvider>("googleDrive");
  const [folders, setFolders] = useState<CloudFolderInfo[]>([]);
  const [newFolderName, setNewFolderName] = useState("");
  const [showGuide, setShowGuide] = useState(false);

  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  // Configurable cloud sync interval (seconds or minutes) + sync on save
  const currentIntervalSecs = activeVault?.cloudSync?.syncIntervalSeconds ?? 300;
  const currentSyncOnSave = activeVault?.cloudSync?.syncOnSave ?? true;
  const [intervalUnit, setIntervalUnit] = useState<"seconds" | "minutes">(
    currentIntervalSecs > 0 && currentIntervalSecs % 60 === 0 ? "minutes" : "seconds"
  );
  const [intervalValue, setIntervalValue] = useState<number>(
    currentIntervalSecs === 0
      ? 0
      : currentIntervalSecs % 60 === 0
      ? currentIntervalSecs / 60
      : currentIntervalSecs
  );

  useEffect(() => {
    const secs = activeVault?.cloudSync?.syncIntervalSeconds ?? 300;
    if (secs === 0) {
      setIntervalValue(0);
    } else if (secs % 60 === 0) {
      setIntervalUnit("minutes");
      setIntervalValue(secs / 60);
    } else {
      setIntervalUnit("seconds");
      setIntervalValue(secs);
    }
  }, [activeVault?.id, activeVault?.cloudSync?.syncIntervalSeconds]);

  const applySyncOptions = async (nextSeconds: number, nextSyncOnSave: boolean) => {
    if (!activeVault) return;
    setFeedback(null);
    setBusyAction("sync-options");
    try {
      const clamped = nextSeconds === 0 ? 0 : Math.max(10, Math.min(86400, Math.round(nextSeconds)));
      await api.cloudUpdateSyncOptions({
        vaultId: activeVault.id,
        syncIntervalSeconds: clamped,
        syncOnSave: nextSyncOnSave,
      });
      onVaultsChanged(activeVault.id);
      const label =
        clamped === 0
          ? t("Manual (somente ao clicar ou ao salvar)", "Manual (only on click or save)")
          : clamped % 60 === 0
          ? t(`a cada ${clamped / 60} minuto(s)`, `every ${clamped / 60} minute(s)`)
          : t(`a cada ${clamped} segundo(s)`, `every ${clamped} second(s)`);
      setFeedback({
        kind: "ok",
        text: t(
          `Frequência atualizada: ${label}${nextSyncOnSave ? " + sincronização ao salvar notas" : ""}.`,
          `Sync frequency updated: ${label}${nextSyncOnSave ? " + sync on note save" : ""}.`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const refreshAccounts = async () => {
    try {
      const list = await api.cloudGetAccountStatuses();
      setAccounts(list);
    } catch {
      // ignore in non-tauri preview
    }
  };

  useEffect(() => {
    void refreshAccounts();
  }, []);

  const currentAccount = accounts.find((a) => a.provider === selectedProvider);

  useEffect(() => {
    if (currentAccount?.connected) {
      setFolders([]);
      api
        .cloudListFolders(selectedProvider)
        .then(setFolders)
        .catch(() => setFolders([]));
    } else {
      setFolders([]);
    }
  }, [selectedProvider, currentAccount?.connected]);

  // ---- Backup (.sbackup) ----
  const handleExportBackup = async () => {
    if (!activeVault) return;
    setFeedback(null);
    const slug = activeVault.name.replace(/[^a-zA-Z0-9_-]/g, "_") || t("cofre", "vault");
    const dateStamp = new Date().toISOString().slice(0, 10);
    const dest = await pickSaveFileDialog(
      t(
        `Exportar backup único de "${activeVault.name}"`,
        `Export single-file backup of "${activeVault.name}"`
      ),
      `${slug}_${dateStamp}.sbackup`,
      [{ name: t("Backup A Note (.sbackup)", "A Note Backup (.sbackup)"), extensions: ["sbackup"] }]
    );
    if (!dest) return;
    setBusyAction("export-backup");
    try {
      const rep = await api.exportVaultBackup(activeVault.id, dest);
      setFeedback({
        kind: "ok",
        text: t(
          `Backup exportado com sucesso (${formatBytes(rep.totalBytes)}, ${rep.blobCount} anexo(s) cifrado(s)) em: ${rep.backupPath}`,
          `Backup exported successfully (${formatBytes(rep.totalBytes)}, ${rep.blobCount} encrypted attachment(s)) to: ${rep.backupPath}`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  // ---- Folder Watcher Auto-Merge Check ----
  const handleCheckFolderMergeNow = async () => {
    if (!activeVault) return;
    setFeedback(null);
    setBusyAction("folder-merge");
    try {
      const rep = await api.syncVaultFolderNow(activeVault.id);
      if (rep) {
        setFeedback({
          kind: "ok",
          text: t(
            `Merge concluído na pasta local: +${rep.notesAdded} nova(s), ${rep.notesUpdated} atualizada(s), ${rep.conflictsCreated} conflito(s) preservado(s).`,
            `Local folder merge completed: +${rep.notesAdded} new, ${rep.notesUpdated} updated, ${rep.conflictsCreated} conflict(s) preserved.`
          ),
        });
        onVaultsChanged(activeVault.id);
      } else {
        setFeedback({
          kind: "ok",
          text: t(
            "Nenhuma alteração externa pendente detectada na pasta deste cofre.",
            "No pending external changes detected in this vault's folder."
          ),
        });
      }
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  // ---- OAuth Client IDs Save & Connect ----
  const handleSaveOAuthIds = async () => {
    setFeedback(null);
    setBusyAction("save-oauth");
    try {
      await onSaveSettings(draft);
      await refreshAccounts();
      setFeedback({
        kind: "ok",
        text: t("Códigos Client ID salvos com sucesso.", "Client IDs saved successfully."),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleConnect = async (provider: CloudProvider) => {
    setFeedback(null);
    setBusyAction(`connect-${provider}`);
    try {
      // Persist any typed Client IDs first so backend reads the latest values
      await onSaveSettings(draft);
      const status = await api.cloudConnectAccount(provider);
      await refreshAccounts();
      setSelectedProvider(provider);
      setFeedback({
        kind: "ok",
        text: t(
          `${PROVIDER_LABELS[provider]} conectado como ${status.accountEmail ?? status.accountName ?? "sua conta"}!`,
          `${PROVIDER_LABELS[provider]} connected as ${status.accountEmail ?? status.accountName ?? "your account"}!`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleDisconnect = async (provider: CloudProvider) => {
    setFeedback(null);
    setBusyAction(`disconnect-${provider}`);
    try {
      await api.cloudDisconnectAccount(provider);
      await refreshAccounts();
      setFolders([]);
      setFeedback({
        kind: "ok",
        text: t(
          `${PROVIDER_LABELS[provider]} desconectado.`,
          `${PROVIDER_LABELS[provider]} disconnected.`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleRefreshFolders = async () => {
    setFeedback(null);
    setBusyAction("list-folders");
    try {
      const list = await api.cloudListFolders(selectedProvider);
      setFolders(list);
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleCreateCloudFolder = async () => {
    const name = newFolderName.trim() || activeVault?.name || t("Meu Cofre", "My Vault");
    setFeedback(null);
    setBusyAction("create-folder");
    try {
      const created = await api.cloudCreateFolder(selectedProvider, name);
      setNewFolderName("");
      const list = await api.cloudListFolders(selectedProvider);
      setFolders(list);
      setFeedback({
        kind: "ok",
        text: t(
          `Pasta "A Note/${created.name}" criada no ${PROVIDER_LABELS[selectedProvider]}.`,
          `Folder "A Note/${created.name}" created in ${PROVIDER_LABELS[selectedProvider]}.`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleLinkActiveVault = async (folder: CloudFolderInfo) => {
    if (!activeVault) return;
    setFeedback(null);
    setBusyAction(`link-${folder.id}`);
    try {
      await api.cloudLinkVault({
        vaultId: activeVault.id,
        provider: selectedProvider,
        folderId: folder.id,
        folderName: folder.name,
        autoSync: true,
      });
      onVaultsChanged(activeVault.id);
      setFeedback({
        kind: "ok",
        text: t(
          `Cofre "${activeVault.name}" vinculado à pasta "${folder.name}" (${PROVIDER_LABELS[selectedProvider]}). Clique em "Sincronizar Agora" para fazer a primeira sincronização.`,
          `Vault "${activeVault.name}" linked to folder "${folder.name}" (${PROVIDER_LABELS[selectedProvider]}). Click "Sync Now" to run the first sync.`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleUnlinkActiveVault = async () => {
    if (!activeVault) return;
    setFeedback(null);
    setBusyAction("unlink");
    try {
      await api.cloudUnlinkVault(activeVault.id);
      onVaultsChanged(activeVault.id);
      setFeedback({
        kind: "ok",
        text: t(
          "Vínculo com a nuvem removido deste cofre.",
          "Cloud link removed from this vault."
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleSyncActiveVaultNow = async () => {
    if (!activeVault) return;
    setFeedback(null);
    setBusyAction("sync-now");
    try {
      const rep = await api.cloudSyncVault(activeVault.id);
      onVaultsChanged(activeVault.id);
      setFeedback({ kind: "ok", text: rep.message });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleImportFromCloud = async (folder: CloudFolderInfo) => {
    setFeedback(null);
    setBusyAction(`import-${folder.id}`);
    try {
      const summary = await api.cloudImportVault({
        provider: selectedProvider,
        folderId: folder.id,
        folderName: folder.name,
      });
      onVaultsChanged(summary.id);
      setFeedback({
        kind: "ok",
        text: t(
          `Cofre "${summary.name}" importado do ${PROVIDER_LABELS[selectedProvider]} e vinculado automaticamente!`,
          `Vault "${summary.name}" imported from ${PROVIDER_LABELS[selectedProvider]} and linked automatically!`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  const handleQuickRestoreFromFile = async () => {
    // Allow launching dedicated restore modal with preview
    const picked = await pickOpenFileDialog(
      t("Selecionar backup (.sbackup)", "Select backup (.sbackup)"),
      [{ name: t("Backup A Note", "A Note Backup"), extensions: ["sbackup"] }]
    );
    if (!picked) return;
    setBusyAction("import-backup");
    setFeedback(null);
    try {
      const rep = await api.importVaultBackup({ backupPath: picked });
      onVaultsChanged(rep.summary.id);
      setFeedback({
        kind: "ok",
        text: t(
          `Backup restaurado! Cofre "${rep.summary.name}" (${rep.blobCount} anexo(s)) adicionado em ${rep.restoredPath}.`,
          `Backup restored! Vault "${rep.summary.name}" (${rep.blobCount} attachment(s)) added at ${rep.restoredPath}.`
        ),
      });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div className="space-y-5">
      {feedback && (
        <div
          className={`p-3 rounded-lg text-xs border ${
            feedback.kind === "ok"
              ? "bg-emerald-50 border-emerald-200 text-emerald-900"
              : "bg-rose-50 border-rose-200 text-rose-800"
          }`}
        >
          {feedback.text}
        </div>
      )}

      {/* 1. Single-file Backup (.sbackup) */}
      <section className="space-y-2.5">
        <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
          <Archive className="w-4 h-4 text-amber-700" />
          {t("Backup Único Criptografado (.sbackup)", "Encrypted Single-File Backup (.sbackup)")}
        </h3>
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3">
          <p className="text-xs text-[#57534e]">
            {t("Empacota ", "Packages ")}
            <code>vault.snote</code>
            {t(" + todos os anexos ", " + all attachments ")}
            <code>blobs/*.sblob</code>
            {t(
              " em um único arquivo portátil com verificação SHA-256, mantendo 100% da criptografia ",
              " into a single portable file with SHA-256 verification, keeping 100% "
            )}
            <em>Zero-Knowledge</em>
            {t(".", " encryption.")}
          </p>
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              disabled={!activeVault || busyAction !== null}
              onClick={() => void handleExportBackup()}
              className="px-3 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold inline-flex items-center gap-1.5 disabled:opacity-45"
            >
              <HardDriveUpload className="w-3.5 h-3.5" />
              {busyAction === "export-backup"
                ? t("Exportando...", "Exporting...")
                : t(
                    `Exportar "${activeVault?.name ?? "Cofre"}" (.sbackup)`,
                    `Export "${activeVault?.name ?? "Vault"}" (.sbackup)`
                  )}
            </button>

            <button
              type="button"
              disabled={busyAction !== null}
              onClick={onOpenImportBackupModal}
              className="px-3 py-1.5 rounded-lg bg-stone-100 hover:bg-stone-200 text-[#292524] border border-[#d6cfc2] text-xs font-semibold inline-flex items-center gap-1.5"
            >
              <HardDriveDownload className="w-3.5 h-3.5" />
              {t("Restaurar Backup (.sbackup)", "Restore Backup (.sbackup)")}
            </button>

            <button
              type="button"
              disabled={busyAction !== null}
              onClick={() => void handleQuickRestoreFromFile()}
              className="px-2.5 py-1.5 rounded-lg text-[11px] font-medium text-[#57534e] hover:bg-black/5"
            >
              {t("Restauração rápida", "Quick restore")}
            </button>
          </div>
        </div>
      </section>

      {/* 2. Synced Folders Auto-Merge (Desktop only) */}
      {!isMobile && (
        <section className="space-y-2.5 pt-1 border-t border-[#e5dfd3]">
          <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
            <RefreshCw className="w-4 h-4 text-amber-700" />
            {t("Merge Automático em Pastas Sincronizadas", "Auto-Merge in Synced Folders")}
          </h3>
          <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] flex flex-wrap items-center justify-between gap-3">
            <div className="space-y-0.5 max-w-md">
              <div className="text-xs font-semibold flex items-center gap-1.5 text-emerald-800">
                <CheckCircle2 className="w-3.5 h-3.5" />
                {t("Monitoramento ativo em segundo plano", "Active background monitoring")}
              </div>
              <p className="text-[11px] text-[#57534e]">
                {t(
                  "Se o Google Drive Desktop, OneDrive ou outro PC alterar ",
                  "If Google Drive Desktop, OneDrive, or another PC modifies "
                )}
                <code>vault.snote</code>
                {t(
                  " (ou criar cópias de conflito), o app mescla automaticamente nota por nota sem sobrescrever suas edições.",
                  " (or creates conflict copies), the app automatically merges note by note without overwriting your edits."
                )}
              </p>
            </div>
            {activeVault && activeVault.unlocked && (
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => void handleCheckFolderMergeNow()}
                className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] hover:bg-amber-50 text-xs font-semibold inline-flex items-center gap-1.5 shrink-0"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${busyAction === "folder-merge" ? "animate-spin" : ""}`}
                />
                {t("Verificar Agora", "Check Now")}
              </button>
            )}
          </div>
        </section>
      )}

      {/* 3. Direct OAuth Cloud Connector (Google Drive & OneDrive) */}
      <section className="space-y-3 pt-1 border-t border-[#e5dfd3]">
        <div className="flex items-center justify-between">
          <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
            <Cloud className="w-4 h-4 text-amber-700" />
            {t(
              "Conexão Direta na Nuvem (Google Drive & OneDrive)",
              "Direct Cloud Connection (Google Drive & OneDrive)"
            )}
          </h3>
          <button
            type="button"
            onClick={() => setShowGuide((v) => !v)}
            className="inline-flex items-center gap-1 text-[11px] font-semibold text-amber-800 hover:underline"
          >
            <HelpCircle className="w-3.5 h-3.5" />
            {t("Configurar Client ID", "Configure Client ID")}
            {showGuide ? <ChevronUp className="w-3 h-3" /> : <ChevronDown className="w-3 h-3" />}
          </button>
        </div>

        {/* Step-by-step Client ID setup accordion */}
        {showGuide && (
          <div className="p-3.5 rounded-lg bg-amber-50/70 border border-amber-300/70 space-y-3 text-xs">
            <p className="text-[#422006] leading-relaxed">
              {t(
                "Para conectar direto à sua nuvem sem depender de servidores de terceiros, cole abaixo o ",
                "To connect directly to your cloud without relying on third-party servers, paste below the free "
              )}
              <strong>Client ID</strong>
              {t(
                " gratuito da sua conta Google ou Microsoft:",
                " from your Google or Microsoft account:"
              )}
            </p>
            <button
              type="button"
              onClick={() =>
                void openExternalLink(
                  t(
                    "https://github.com/jusgador/a-note/blob/main/docs/cloud-client-id.pt-BR.md",
                    "https://github.com/jusgador/a-note/blob/main/docs/cloud-client-id.md"
                  ),
                  t
                ).catch(() => {})
              }
              className="text-[11px] font-semibold text-amber-800 hover:underline"
            >
              {t("Abrir o guia completo no navegador", "Open the full guide in your browser")}
            </button>

            <div className="grid grid-cols-1 gap-2.5">
              <div className="p-2.5 rounded-md bg-white border border-amber-200 space-y-2">
                <div className="font-bold text-[#422006]">Google Drive (Google Cloud Console)</div>
                <ol className="list-decimal list-inside text-[11px] text-[#57534e] space-y-0.5">
                  <li>
                    {t("Acesse ", "Go to ")}
                    <code>console.cloud.google.com</code>
                    {t(" → crie um projeto → ative a ", " → create a project → enable the ")}
                    <strong>Google Drive API</strong>.
                  </li>
                  <li>
                    {t("Configure a tela de permissão OAuth (tipo ", "Set up the OAuth consent screen (type ")}
                    <strong>{t("Externo", "External")}</strong>
                    {t(") e, em ", ") and, under ")}
                    <strong>{t("Público-alvo", "Audience")}</strong>
                    {t(", clique em ", ", click ")}
                    <strong>{t("Publicar app", "Publish app")}</strong>.
                  </li>
                  <li>
                    {t("Em ", "In ")}
                    <strong>{t("Credenciais", "Credentials")}</strong>
                    {t(" → Criar credencial → ", " → Create credentials → ")}
                    <strong>{t("ID do cliente OAuth", "OAuth client ID")}</strong>
                    {t(" → tipo ", " → type ")}
                    <strong>{t("App para computador (Desktop)", "Desktop app")}</strong>.
                  </li>
                  <li>
                    {t(
                      "Copie o Client ID (e o Client Secret gerado) e cole abaixo:",
                      "Copy the Client ID (and generated Client Secret) and paste below:"
                    )}
                  </li>
                </ol>
                <p className="p-2 rounded bg-amber-100 border border-amber-300 text-[11px] text-[#422006] leading-relaxed">
                  {t(
                    "Enquanto o projeto do Google estiver “Em teste”, a autorização expira a cada 7 dias e a sincronização para até você reconectar (as notas continuam no dispositivo). Se você conectou antes de publicar, desconecte e conecte de novo em cada dispositivo.",
                    "While the Google project is in “Testing”, the authorization expires every 7 days and sync stops until you reconnect (your notes stay on the device). If you connected before publishing, disconnect and connect again on each device."
                  )}
                </p>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  <input
                    type="text"
                    value={draft.oauth.googleClientId}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        oauth: { ...draft.oauth, googleClientId: e.target.value },
                      })
                    }
                    placeholder="Google Client ID (...apps.googleusercontent.com)"
                    className="px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
                  />
                  <input
                    type="password"
                    value={draft.oauth.googleClientSecret}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        oauth: { ...draft.oauth, googleClientSecret: e.target.value },
                      })
                    }
                    placeholder={t(
                      "Google Client Secret (se fornecido)",
                      "Google Client Secret (if provided)"
                    )}
                    className="px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
                  />
                </div>
              </div>

              <div className="p-2.5 rounded-md bg-white border border-amber-200 space-y-2">
                <div className="font-bold text-[#422006]">OneDrive (Microsoft Entra / Azure)</div>
                <ol className="list-decimal list-inside text-[11px] text-[#57534e] space-y-0.5">
                  <li>
                    {t("Acesse ", "Go to ")}
                    <code>portal.azure.com</code> →{" "}
                    <strong>{t("Registros de Aplicativo", "App registrations")}</strong>
                    {t(
                      " → Novo registro (contas pessoais + corporativas).",
                      " → New registration (personal + work accounts)."
                    )}
                  </li>
                  <li>
                    {t(
                      "Deixe o URI de redirecionamento em branco. Depois de registrar, abra ",
                      "Leave the redirect URI empty. After registering, open "
                    )}
                    <strong>{t("Manifesto", "Manifest")}</strong>
                    {t(", preencha ", ", fill in ")}
                    <code>replyUrlsWithType</code>
                    {t(" assim e salve:", " like this and save:")}
                    <code className="block mt-1 p-1.5 rounded bg-stone-100 break-all select-all">
                      {'"replyUrlsWithType": [{ "url": "http://127.0.0.1/callback", "type": "InstalledClient" }]'}
                    </code>
                  </li>
                  <li>
                    {t("Copie o ", "Copy the ")}
                    <strong>Application (client) ID</strong>
                    {t(" e cole abaixo:", " and paste below:")}
                  </li>
                </ol>
                <input
                  type="text"
                  value={draft.oauth.onedriveClientId}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      oauth: { ...draft.oauth, onedriveClientId: e.target.value },
                    })
                  }
                  placeholder="OneDrive Application (Client) ID (UUID)"
                  className="w-full px-2.5 py-1.5 rounded border border-[#d6cfc2] font-mono text-[11px]"
                />
              </div>
            </div>

            <div className="flex justify-end">
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => void handleSaveOAuthIds()}
                className="px-3 py-1.5 rounded-md bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold"
              >
                {busyAction === "save-oauth"
                  ? t("Salvando...", "Saving...")
                  : t("Salvar Client IDs", "Save Client IDs")}
              </button>
            </div>
          </div>
        )}

        {/* Provider connection cards */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          {(["googleDrive", "oneDrive"] as CloudProvider[]).map((prov) => {
            const acc = accounts.find((a) => a.provider === prov);
            const connected = Boolean(acc?.connected);
            const isSelected = selectedProvider === prov;
            return (
              <div
                key={prov}
                onClick={() => setSelectedProvider(prov)}
                className={`p-3 rounded-lg border cursor-pointer transition space-y-2 ${
                  isSelected
                    ? "bg-amber-50/70 border-amber-500"
                    : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="font-bold text-xs flex items-center gap-1.5">
                    <Cloud className="w-4 h-4 text-amber-700" />
                    {PROVIDER_LABELS[prov]}
                  </div>
                  <span
                    className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                      connected
                        ? "bg-emerald-100 text-emerald-800"
                        : "bg-stone-100 text-stone-600"
                    }`}
                  >
                    {connected ? t("Conectado", "Connected") : t("Desconectado", "Disconnected")}
                  </span>
                </div>

                <div className="text-[11px] text-[#57534e] truncate">
                  {connected
                    ? acc?.accountEmail ||
                      acc?.accountName ||
                      t("Conta autenticada (DPAPI)", "Authenticated account (DPAPI)")
                    : acc?.hasClientId
                    ? t(
                        "Client ID pronto — clique para conectar no navegador",
                        "Client ID ready — click to connect in browser"
                      )
                    : t(
                        "Configure o Client ID acima para conectar",
                        "Configure the Client ID above to connect"
                      )}
                </div>

                <div className="flex gap-1.5">
                  {!connected ? (
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (!acc?.hasClientId && !(prov === "googleDrive" ? draft.oauth.googleClientId.trim() : draft.oauth.onedriveClientId.trim())) {
                          setShowGuide(true);
                          setFeedback({
                            kind: "err",
                            text: t(
                              `Cole o Client ID do ${PROVIDER_LABELS[prov]} no painel "Configurar Client ID" acima antes de conectar.`,
                              `Paste the ${PROVIDER_LABELS[prov]} Client ID in the "Configure Client ID" panel above before connecting.`
                            ),
                          });
                          return;
                        }
                        void handleConnect(prov);
                      }}
                      className="flex-1 py-1.5 px-2.5 rounded-md bg-[#422006] hover:bg-[#291403] text-[#fef08a] text-[11px] font-bold disabled:opacity-45"
                    >
                      {busyAction === `connect-${prov}`
                        ? t("Aguardando login...", "Waiting for login...")
                        : t(`Conectar ${PROVIDER_LABELS[prov]}`, `Connect ${PROVIDER_LABELS[prov]}`)}
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={busyAction !== null}
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleDisconnect(prov);
                      }}
                      className="py-1 px-2.5 rounded-md border border-rose-200 text-rose-700 hover:bg-rose-50 text-[11px] font-semibold inline-flex items-center gap-1"
                    >
                      <CloudOff className="w-3 h-3" />
                      {t("Desconectar", "Disconnect")}
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>

        {/* Active vault cloud link status */}
        {activeVault?.cloudSync && (
          <div className="p-3.5 rounded-lg bg-emerald-50/70 border border-emerald-300 space-y-2">
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <div className="text-xs font-bold text-emerald-950 flex items-center gap-1.5">
                <Link2 className="w-4 h-4 text-emerald-700" />
                {t(
                  `Cofre "${activeVault.name}" vinculado ao `,
                  `Vault "${activeVault.name}" linked to `
                )}
                {PROVIDER_LABELS[activeVault.cloudSync.provider]} →{" "}
                <code className="px-1.5 py-0.5 rounded bg-white border border-emerald-200">
                  A Note/{activeVault.cloudSync.remoteFolderName}
                </code>
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  disabled={busyAction !== null || !activeVault.unlocked}
                  onClick={() => void handleSyncActiveVaultNow()}
                  className="px-3 py-1 rounded-md bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-bold inline-flex items-center gap-1 disabled:opacity-45"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === "sync-now" ? "animate-spin" : ""}`}
                  />
                  {t("Sincronizar Agora", "Sync Now")}
                </button>
                <button
                  type="button"
                  disabled={busyAction !== null}
                  onClick={() => void handleUnlinkActiveVault()}
                  className="px-2.5 py-1 rounded-md border border-rose-200 bg-white text-rose-700 hover:bg-rose-50 text-xs font-semibold inline-flex items-center gap-1"
                >
                  <Unlink className="w-3 h-3" />
                  {t("Desvincular", "Unlink")}
                </button>
              </div>
            </div>
            {activeVault.cloudSync.lastSyncStatus && (
              <div className="text-[11px] text-emerald-900/85">
                {activeVault.cloudSync.lastSyncStatus}
                {activeVault.cloudSync.lastSyncedAt &&
                  ` · ${new Date(activeVault.cloudSync.lastSyncedAt).toLocaleString(locale)}`}
              </div>
            )}

            {/* Configurable Sync Interval (seconds / minutes) & Sync on Save */}
            <div className="pt-2 border-t border-emerald-200/80 space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                <span className="font-semibold text-emerald-950">
                  {t("Tempo de sincronização automática:", "Automatic sync interval:")}
                </span>
                <div className="flex items-center gap-1.5 flex-wrap">
                  <input
                    type="number"
                    min={0}
                    max={intervalUnit === "minutes" ? 1440 : 86400}
                    value={intervalValue}
                    onChange={(e) => setIntervalValue(Math.max(0, Number(e.target.value) || 0))}
                    className="w-16 px-2 py-1 rounded border border-emerald-300 bg-white text-xs font-mono text-center"
                    title={t(
                      "0 para somente manual; mínimo de 10 segundos quando ativo",
                      "0 for manual only; minimum 10 seconds when enabled"
                    )}
                  />
                  <select
                    value={intervalUnit}
                    onChange={(e) => setIntervalUnit(e.target.value as "seconds" | "minutes")}
                    className="px-2 py-1 rounded border border-emerald-300 bg-white text-xs"
                  >
                    <option value="seconds">{t("Segundos", "Seconds")}</option>
                    <option value="minutes">{t("Minutos", "Minutes")}</option>
                  </select>
                  <button
                    type="button"
                    disabled={busyAction !== null}
                    onClick={() => {
                      const secs =
                        intervalValue <= 0
                          ? 0
                          : intervalUnit === "minutes"
                          ? intervalValue * 60
                          : intervalValue;
                      void applySyncOptions(secs, currentSyncOnSave);
                    }}
                    className="px-2.5 py-1 rounded bg-emerald-700 hover:bg-emerald-800 text-white text-[11px] font-bold disabled:opacity-45"
                  >
                    {t("Aplicar", "Apply")}
                  </button>
                </div>
              </div>

              {/* Quick presets */}
              <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                <span className="text-emerald-900/75 mr-0.5">{t("Atalhos:", "Presets:")}</span>
                {[
                  { label: "30s", secs: 30 },
                  { label: "1 min", secs: 60 },
                  { label: "5 min", secs: 300 },
                  { label: "15 min", secs: 900 },
                  { label: t("Manual", "Manual"), secs: 0 },
                ].map((preset) => {
                  const active = currentIntervalSecs === preset.secs;
                  return (
                    <button
                      key={preset.label}
                      type="button"
                      disabled={busyAction !== null}
                      onClick={() => void applySyncOptions(preset.secs, currentSyncOnSave)}
                      className={`px-2 py-0.5 rounded-full border transition font-semibold ${
                        active
                          ? "bg-emerald-700 text-white border-emerald-700"
                          : "bg-white hover:bg-emerald-100 text-emerald-900 border-emerald-300"
                      }`}
                    >
                      {preset.label}
                    </button>
                  );
                })}
                <span className="text-[10px] text-emerald-900/65 ml-1">
                  {t("(mín. 10s)", "(min. 10s)")}
                </span>
              </div>

              <label className="flex items-center gap-2 text-[11px] text-emerald-950 cursor-pointer pt-0.5">
                <input
                  type="checkbox"
                  checked={currentSyncOnSave}
                  disabled={busyAction !== null}
                  onChange={(e) => void applySyncOptions(currentIntervalSecs, e.target.checked)}
                  className="accent-emerald-700"
                />
                <span>
                  {t(
                    "Sincronizar automaticamente após salvar ou apagar notas (~3s)",
                    "Automatically sync after saving or deleting notes (~3s)"
                  )}
                </span>
              </label>
            </div>
          </div>
        )}

        {/* Cloud folders picker / creator when selected provider is connected */}
        {currentAccount?.connected && (
          <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div className="text-xs font-bold text-[#292524]">
                {t("Pastas em ", "Folders in ")}
                <code>A Note/</code> ({PROVIDER_LABELS[selectedProvider]})
              </div>
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => void handleRefreshFolders()}
                className="text-[11px] font-semibold text-[#57534e] hover:text-[#292524] inline-flex items-center gap-1"
              >
                <RefreshCw
                  className={`w-3 h-3 ${busyAction === "list-folders" ? "animate-spin" : ""}`}
                />
                {t("Atualizar", "Refresh")}
              </button>
            </div>

            {/* Create new folder */}
            <div className="flex gap-2">
              <input
                type="text"
                value={newFolderName}
                onChange={(e) => setNewFolderName(e.target.value)}
                placeholder={t(
                  `Nome da nova pasta (ex: ${activeVault?.name ?? "Pessoal"})`,
                  `New folder name (e.g. ${activeVault?.name ?? "Personal"})`
                )}
                className="flex-1 px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs"
              />
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={() => void handleCreateCloudFolder()}
                className="px-3 py-1.5 rounded-md bg-amber-200 hover:bg-amber-300 text-[#422006] text-xs font-bold inline-flex items-center gap-1 shrink-0"
              >
                <FolderPlus className="w-3.5 h-3.5" />
                {t("Criar Pasta", "Create Folder")}
              </button>
            </div>

            {/* Existing cloud folders */}
            {folders.length === 0 ? (
              <p className="text-[11px] text-[#78716c]">
                {t(
                  "Nenhuma pasta de cofre encontrada ainda na nuvem. Crie uma acima para vincular seu cofre!",
                  "No vault folders found in the cloud yet. Create one above to link your vault!"
                )}
              </p>
            ) : (
              <div className="space-y-1.5 max-h-44 overflow-y-auto">
                {folders.map((folder) => (
                  <div
                    key={folder.id}
                    className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-md bg-[#faf7f2] border border-[#e5dfd3] text-xs"
                  >
                    <div className="min-w-0 flex items-center gap-2">
                      <span className="font-semibold truncate">{folder.name}</span>
                      {folder.hasVaultFile && (
                        <span className="px-1.5 py-0.5 rounded bg-emerald-100 text-emerald-800 text-[10px] font-semibold">
                          {t("vault.snote encontrado", "vault.snote found")}
                        </span>
                      )}
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      {activeVault && (
                        <button
                          type="button"
                          disabled={busyAction !== null}
                          onClick={() => void handleLinkActiveVault(folder)}
                          className="px-2.5 py-1 rounded bg-amber-200 hover:bg-amber-300 text-[#422006] text-[11px] font-bold inline-flex items-center gap-1"
                        >
                          <Link2 className="w-3 h-3" />
                          {t(`Vincular "${activeVault.name}"`, `Link "${activeVault.name}"`)}
                        </button>
                      )}
                      {folder.hasVaultFile && (
                        <button
                          type="button"
                          disabled={busyAction !== null}
                          onClick={() => void handleImportFromCloud(folder)}
                          className="px-2.5 py-1 rounded bg-sky-100 hover:bg-sky-200 text-sky-900 text-[11px] font-bold inline-flex items-center gap-1"
                        >
                          <CloudDownload className="w-3 h-3" />
                          {t("Importar", "Import")}
                        </button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
      </section>
    </div>
  );
};
