import React, { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  Cloud,
  CloudDownload,
  CloudOff,
  HardDrive,
  HardDriveDownload,
  HardDriveUpload,
  RefreshCw,
  Users,
} from "lucide-react";
import { api, formatBytes, pickOpenFileDialog, pickSaveFileDialog } from "../api";
import { CLOUD_PROVIDERS, PROVIDER_LABELS } from "../cloud";
import { useI18n } from "../i18n";
import type {
  AppSettings,
  CloudAccountStatus,
  CloudFolderInfo,
  CloudProvider,
  SaveSettingsResponse,
  VaultSummary,
} from "../types";
import { ClientIdGuide } from "./ClientIdGuide";
import { CloudFolderPicker } from "./CloudFolderPicker";
import { ConfirmBox, MessageText } from "./CloudMessages";
import { LanSyncSection } from "./LanSyncSection";
import { SyncSchedule } from "./SyncSchedule";

interface CloudBackupTabProps {
  draft: AppSettings;
  setDraft: React.Dispatch<React.SetStateAction<AppSettings>>;
  activeVault: VaultSummary | null;
  vaults: VaultSummary[];
  isMobile?: boolean;
  onSaveSettings: (next: AppSettings) => Promise<SaveSettingsResponse>;
  onVaultsChanged: (preferredVaultId?: string) => void;
  onOpenImportBackupModal: () => void;
}

/** A change waiting for the user's yes. */
type PendingConfirm =
  | { kind: "switch"; folder: CloudFolderInfo }
  | { kind: "stop" }
  | { kind: "disconnect"; provider: CloudProvider };

const SECTION_TITLE =
  "flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]";
const PLAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-white hover:bg-stone-50 text-[#292524] border border-[#d6cfc2] text-xs font-semibold inline-flex items-center gap-1.5 disabled:opacity-45";
const MAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold inline-flex items-center gap-1.5 disabled:opacity-45";

export const CloudBackupTab: React.FC<CloudBackupTabProps> = ({
  draft,
  setDraft,
  activeVault,
  vaults,
  isMobile = false,
  onSaveSettings,
  onVaultsChanged,
  onOpenImportBackupModal,
}) => {
  const { t, locale } = useI18n();
  /** `null` until the first answer: not knowing is different from being disconnected. */
  const [accounts, setAccounts] = useState<CloudAccountStatus[] | null>(null);
  const [picker, setPicker] = useState<"link" | "import" | null>(null);
  const [confirm, setConfirm] = useState<PendingConfirm | null>(null);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const feedbackRef = useRef<HTMLDivElement>(null);

  const busy = busyAction !== null;
  const link = activeVault?.cloudSync ?? null;
  const linkLabel = link ? PROVIDER_LABELS[link.provider] : "";
  const accountOf = (provider: CloudProvider) => accounts?.find((a) => a.provider === provider);
  const connecting = CLOUD_PROVIDERS.find((p) => busyAction === `connect-${p}`) ?? null;
  const linkDisconnected = Boolean(link && accounts && !accountOf(link.provider)?.connected);
  const vaultsIn = (provider: CloudProvider) =>
    vaults.filter((v) => v.cloudSync?.provider === provider);
  const firstConnected = accounts?.find((a) => a.connected)?.provider ?? "googleDrive";

  const refreshAccounts = async () => {
    try {
      setAccounts(await api.cloudGetAccountStatuses());
    } catch {
      // ignore in non-tauri preview
    }
  };

  useEffect(() => {
    void refreshAccounts();
  }, []);

  // A choice started for one vault must not be finished on another
  useEffect(() => {
    setPicker(null);
    setConfirm(null);
  }, [activeVault?.id]);

  useEffect(() => {
    if (feedback) feedbackRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [feedback]);

  /** Runs one action at a time; `task` returns the message to show when it works. */
  const run = async (name: string, task: () => Promise<string | null>) => {
    setFeedback(null);
    setBusyAction(name);
    try {
      const text = await task();
      if (text) setFeedback({ kind: "ok", text });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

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

  // ---- Accounts ----
  const handleSaveOAuthIds = () =>
    run("save-oauth", async () => {
      await onSaveSettings(draft);
      await refreshAccounts();
      return t("Client IDs salvos.", "Client IDs saved.");
    });

  const handleConnect = (provider: CloudProvider) => {
    const typedId =
      provider === "googleDrive" ? draft.oauth.googleClientId : draft.oauth.onedriveClientId;
    if (!accountOf(provider)?.hasClientId && !typedId.trim()) {
      setShowAdvanced(true);
      setFeedback({
        kind: "err",
        text: t(
          `Falta o Client ID do ${PROVIDER_LABELS[provider]}. Cole-o em Avançado, no fim desta tela, e conecte de novo.`,
          `The ${PROVIDER_LABELS[provider]} Client ID is missing. Paste it under Advanced, at the end of this screen, and connect again.`
        ),
      });
      return;
    }
    void run(`connect-${provider}`, async () => {
      // Persist any typed Client IDs first so backend reads the latest values
      await onSaveSettings(draft);
      const status = await api.cloudConnectAccount(provider);
      await refreshAccounts();
      const who = status.accountEmail ?? status.accountName;
      return t(
        `${PROVIDER_LABELS[provider]} conectado${who ? ` como ${who}` : ""}. Isso não muda onde os seus cofres são guardados.`,
        `${PROVIDER_LABELS[provider]} connected${who ? ` as ${who}` : ""}. This does not change where your vaults are kept.`
      );
    });
  };

  const disconnect = (provider: CloudProvider) =>
    run(`disconnect-${provider}`, async () => {
      const revoked = await api.cloudDisconnectAccount(provider);
      setConfirm(null);
      await refreshAccounts();
      if (revoked) {
        return t(
          `${PROVIDER_LABELS[provider]} desconectado deste aparelho, e a autorização do A Note foi cancelada na sua conta.`,
          `${PROVIDER_LABELS[provider]} disconnected from this device, and A Note's authorization was cancelled in your account.`
        );
      }
      // Forgetting the tokens here does not cancel them at the provider
      const where =
        provider === "googleDrive"
          ? "myaccount.google.com/connections"
          : "account.live.com/consent/Manage";
      return t(
        `${PROVIDER_LABELS[provider]} desconectado deste aparelho. A autorização do A Note continua válida na sua conta: para cancelá-la, remova o acesso do app em ${where}.`,
        `${PROVIDER_LABELS[provider]} disconnected from this device. A Note's authorization is still valid in your account: to cancel it, remove the app's access at ${where}.`
      );
    });

  const handleDisconnect = (provider: CloudProvider) => {
    if (vaultsIn(provider).length > 0) setConfirm({ kind: "disconnect", provider });
    else void disconnect(provider);
  };

  // ---- Where this vault is kept ----
  // The provider always comes from the folder itself, never from what is selected on screen
  const linkTo = (folder: CloudFolderInfo, replace: boolean) => {
    if (!activeVault) return;
    const vault = activeVault;
    void run("link", async () => {
      await api.cloudLinkVault({
        vaultId: vault.id,
        provider: folder.provider,
        folderId: folder.id,
        replace,
      });
      setConfirm(null);
      setPicker(null);
      onVaultsChanged(vault.id);
      return t(
        `"${vault.name}" agora é guardado no ${PROVIDER_LABELS[folder.provider]}. Clique em "Sincronizar agora" para enviar e receber as notas.`,
        `"${vault.name}" is now kept on ${PROVIDER_LABELS[folder.provider]}. Click "Sync now" to send and receive the notes.`
      );
    });
  };

  const handlePickFolder = (folder: CloudFolderInfo) => {
    if (link) setConfirm({ kind: "switch", folder });
    else linkTo(folder, false);
  };

  const handleStopSyncing = () => {
    if (!activeVault) return;
    const vault = activeVault;
    void run("unlink", async () => {
      await api.cloudUnlinkVault(vault.id);
      setConfirm(null);
      onVaultsChanged(vault.id);
      return t(
        `"${vault.name}" agora fica só neste aparelho.`,
        `"${vault.name}" is now only on this device.`
      );
    });
  };

  const handleSyncNow = () => {
    if (!activeVault) return;
    const vault = activeVault;
    void run("sync-now", async () => {
      try {
        return (await api.cloudSyncVault(vault.id)).message;
      } finally {
        // Also after a failure: the reason is recorded in the vault's link
        onVaultsChanged(vault.id);
      }
    });
  };

  const handleSchedule = (intervalSeconds: number, syncOnSave: boolean) => {
    if (!activeVault) return;
    const vault = activeVault;
    const seconds =
      intervalSeconds === 0 ? 0 : Math.max(10, Math.min(86400, Math.round(intervalSeconds)));
    void run("sync-options", async () => {
      await api.cloudUpdateSyncOptions({
        vaultId: vault.id,
        syncIntervalSeconds: seconds,
        syncOnSave,
      });
      onVaultsChanged(vault.id);
      return null;
    });
  };

  const handleImportFromCloud = (folder: CloudFolderInfo) => {
    void run("import", async () => {
      const summary = await api.cloudImportVault({
        provider: folder.provider,
        folderId: folder.id,
        folderName: folder.name,
      });
      setPicker(null);
      onVaultsChanged(summary.id);
      return t(
        `Cofre "${summary.name}" trazido do ${PROVIDER_LABELS[folder.provider]}. Ele continua sincronizando com essa nuvem.`,
        `Vault "${summary.name}" brought from ${PROVIDER_LABELS[folder.provider]}. It keeps syncing with that cloud.`
      );
    });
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

  // A sync that failed already shows its reason in the vault's own panel
  const alreadyInPanel =
    feedback?.kind === "err" && link?.lastSyncFailed && link.lastSyncStatus === feedback.text;

  const formatDate = (iso: string) => new Date(iso).toLocaleString(locale);

  const renderPicker = (mode: "link" | "import") => (
    <CloudFolderPicker
      key={`${mode}:${activeVault?.id ?? ""}`}
      mode={mode}
      accounts={accounts ?? []}
      initialProvider={(mode === "link" ? link?.provider : undefined) ?? firstConnected}
      currentLink={link}
      suggestedName={activeVault?.name ?? t("Meu Cofre", "My Vault")}
      busy={busy || confirm !== null}
      connecting={connecting}
      onConnect={handleConnect}
      onPick={mode === "link" ? handlePickFolder : handleImportFromCloud}
      onCancel={() => setPicker(null)}
    />
  );

  const renderSwitchConfirm = (folder: CloudFolderInfo) => {
    const to = PROVIDER_LABELS[folder.provider];
    const sameCloud = link?.provider === folder.provider;
    return (
      <ConfirmBox
        title={
          sameCloud
            ? t(
                `Trocar a pasta deste cofre no ${to}?`,
                `Change this vault's folder on ${to}?`
              )
            : t(
                `Este cofre está no ${linkLabel}. Passar para o ${to}?`,
                `This vault is on ${linkLabel}. Move it to ${to}?`
              )
        }
        confirmLabel={
          sameCloud
            ? t(`Usar a pasta "${folder.name}"`, `Use folder "${folder.name}"`)
            : t(`Passar para o ${to}`, `Move to ${to}`)
        }
        busy={busy}
        onConfirm={() => linkTo(folder, true)}
        onCancel={() => setConfirm(null)}
      >
        <p>
          {sameCloud
            ? t(
                "A cópia na pasta de hoje fica parada: não é apagada, mas deixa de receber as mudanças.",
                "The copy in today's folder stops where it is: it is not deleted, but no longer receives changes."
              )
            : t(
                `A cópia no ${linkLabel} fica parada: não é apagada, mas deixa de receber as mudanças.`,
                `The copy on ${linkLabel} stops where it is: it is not deleted, but no longer receives changes.`
              )}
        </p>
        <p>
          {t(
            "Seus outros aparelhos continuam usando o lugar antigo até você fazer a mesma troca em cada um.",
            "Your other devices keep using the old place until you make the same switch on each of them."
          )}
        </p>
      </ConfirmBox>
    );
  };

  const renderVaultHome = (vault: VaultSummary) => {
    if (!link) {
      return (
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5 text-xs">
          <div className="flex items-center gap-2 font-bold text-[#292524]">
            <HardDrive className="w-4 h-4 text-[#57534e]" />
            {t("Só neste aparelho", "Only on this device")}
          </div>
          <p className="text-[#57534e]">
            {t(
              "Este cofre não é enviado para nenhuma nuvem.",
              "This vault is not sent to any cloud."
            )}
          </p>
          <button
            type="button"
            disabled={busy || picker === "link"}
            onClick={() => setPicker("link")}
            className={MAIN_BUTTON}
          >
            <Cloud className="w-3.5 h-3.5" />
            {t("Guardar também numa nuvem", "Also keep it in a cloud")}
          </button>
        </div>
      );
    }

    const failed = linkDisconnected || Boolean(link.lastSyncFailed);
    const synced = !failed && Boolean(link.lastSyncedAt);
    const tone = failed
      ? "bg-rose-50 border-rose-300 text-rose-900"
      : synced
      ? "bg-emerald-50/70 border-emerald-300 text-emerald-950"
      : "bg-white border-[#d6cfc2] text-[#292524]";
    return (
      <div
        data-sync-state={failed ? "failed" : synced ? "ok" : "never"}
        className={`p-3.5 rounded-lg border space-y-2.5 text-xs ${tone}`}
      >
        <div className="flex items-center gap-2 font-bold flex-wrap">
          {failed ? (
            <AlertTriangle className="w-4 h-4 text-rose-600 shrink-0" />
          ) : synced ? (
            <CheckCircle2 className="w-4 h-4 text-emerald-600 shrink-0" />
          ) : (
            <Cloud className="w-4 h-4 text-amber-700 shrink-0" />
          )}
          {linkLabel}
          <span className="font-normal">
            {t("pasta ", "folder ")}
            <code>A Note/{link.remoteFolderName}</code>
          </span>
        </div>

        {linkDisconnected ? (
          <p>
            {t(
              `A conta do ${linkLabel} está desconectada neste aparelho. Suas notas estão intactas, mas não sincronizam até você conectar de novo.`,
              `The ${linkLabel} account is disconnected on this device. Your notes are intact, but they will not sync until you connect it again.`
            )}
          </p>
        ) : failed ? (
          <>
            <p className="font-bold">
              {t("A última sincronização falhou.", "The last sync failed.")}
            </p>
            {link.lastSyncStatus && <MessageText text={link.lastSyncStatus} />}
          </>
        ) : synced ? (
          link.lastSyncStatus && <p>{link.lastSyncStatus}</p>
        ) : (
          <p>
            {t(
              "Ainda não sincronizou com esta pasta.",
              "It has not synced with this folder yet."
            )}
          </p>
        )}
        {link.lastSyncedAt && (
          <p className="text-[11px] opacity-80">
            {failed
              ? t("Última vez que deu certo: ", "Last time it worked: ")
              : t("Última sincronização: ", "Last sync: ")}
            {formatDate(link.lastSyncedAt)}
          </p>
        )}
        {link.hasUnsentChanges && (
          <p data-unsent-changes className="font-bold text-amber-800">
            {t(
              `Há alterações só neste aparelho, ainda não enviadas ao ${linkLabel}.`,
              `Some changes are only on this device, not yet sent to ${linkLabel}.`
            )}
          </p>
        )}

        <div className="flex flex-wrap gap-2">
          {linkDisconnected ? (
            <button
              type="button"
              disabled={busy}
              onClick={() => handleConnect(link.provider)}
              className={MAIN_BUTTON}
            >
              {connecting === link.provider
                ? t("Aguardando login...", "Waiting for login...")
                : t(`Conectar ${linkLabel}`, `Connect ${linkLabel}`)}
            </button>
          ) : (
            <button
              type="button"
              disabled={busy || !vault.unlocked}
              onClick={handleSyncNow}
              className={MAIN_BUTTON}
            >
              <RefreshCw
                className={`w-3.5 h-3.5 ${busyAction === "sync-now" ? "animate-spin" : ""}`}
              />
              {busyAction === "sync-now"
                ? t("Sincronizando...", "Syncing...")
                : t("Sincronizar agora", "Sync now")}
            </button>
          )}
          <button
            type="button"
            disabled={busy || picker === "link"}
            onClick={() => setPicker("link")}
            className={PLAIN_BUTTON}
          >
            <Cloud className="w-3.5 h-3.5" />
            {t("Trocar de nuvem", "Switch cloud")}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => setConfirm({ kind: "stop" })}
            className={PLAIN_BUTTON}
          >
            <CloudOff className="w-3.5 h-3.5" />
            {t("Parar de sincronizar", "Stop syncing")}
          </button>
        </div>
        {!vault.unlocked && (
          <p className="text-[11px] opacity-80">
            {t("Destrave o cofre para sincronizar.", "Unlock the vault to sync.")}
          </p>
        )}
        <SyncSchedule link={link} busy={busy} onApply={handleSchedule} />
      </div>
    );
  };

  return (
    <div className="space-y-5">
      {feedback && !alreadyInPanel && (
        <div
          ref={feedbackRef}
          role={feedback.kind === "err" ? "alert" : "status"}
          className={`p-3 rounded-lg text-xs border ${
            feedback.kind === "ok"
              ? "bg-emerald-50 border-emerald-200 text-emerald-900"
              : "bg-rose-50 border-rose-200 text-rose-800"
          }`}
        >
          <MessageText text={feedback.text} />
        </div>
      )}

      {/* 1. Where the open vault is kept */}
      <section className="space-y-2.5">
        <h3 className={SECTION_TITLE}>
          <Cloud className="w-4 h-4 text-amber-700" />
          {activeVault
            ? t(
                `Onde "${activeVault.name}" é guardado`,
                `Where "${activeVault.name}" is kept`
              )
            : t("Onde o cofre é guardado", "Where the vault is kept")}
        </h3>
        <p className="text-[11px] text-[#57534e]">
          {t(
            "Cada cofre usa uma nuvem por vez. Uma cópia completa fica sempre neste aparelho.",
            "Each vault uses one cloud at a time. A full copy is always on this device."
          )}
        </p>
        {activeVault ? (
          renderVaultHome(activeVault)
        ) : (
          <p className="text-xs text-[#57534e]">
            {t("Nenhum cofre aberto.", "No vault is open.")}
          </p>
        )}
        {confirm?.kind === "stop" && activeVault && (
          <ConfirmBox
            title={t(
              `Parar de sincronizar "${activeVault.name}" neste aparelho?`,
              `Stop syncing "${activeVault.name}" on this device?`
            )}
            confirmLabel={t("Parar de sincronizar", "Stop syncing")}
            busy={busy}
            onConfirm={handleStopSyncing}
            onCancel={() => setConfirm(null)}
          >
            <p>
              {t(
                `As notas continuam aqui. A cópia no ${linkLabel} fica parada e não é apagada. Seus outros aparelhos continuam sincronizando com ela.`,
                `The notes stay here. The copy on ${linkLabel} stops where it is and is not deleted. Your other devices keep syncing with it.`
              )}
            </p>
          </ConfirmBox>
        )}
        {confirm?.kind === "switch" && renderSwitchConfirm(confirm.folder)}
        {picker === "link" && activeVault && renderPicker("link")}
      </section>

      {/* Sync with a paired computer on the local network, with or without a cloud */}
      <LanSyncSection
        isMobile={isMobile}
        activeVault={activeVault}
        vaults={vaults}
        onVaultsChanged={onVaultsChanged}
      />

      {/* 2. Accounts */}
      <section className="space-y-2.5 pt-3 border-t border-[#e5dfd3]">
        <h3 className={SECTION_TITLE}>
          <Users className="w-4 h-4 text-amber-700" />
          {t("Contas conectadas", "Connected accounts")}
        </h3>
        <p className="text-[11px] text-[#57534e]">
          {t(
            "Conectar uma conta só dá acesso a ela. Nenhum cofre muda de lugar por causa disso.",
            "Connecting an account only gives access to it. No vault changes place because of that."
          )}
        </p>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          {CLOUD_PROVIDERS.map((provider) => {
            const account = accountOf(provider);
            const connected = Boolean(account?.connected);
            const used = vaultsIn(provider).map((v) => v.name);
            return (
              <div
                key={provider}
                className="p-3 rounded-lg border bg-white border-[#d6cfc2] space-y-2 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-bold">{PROVIDER_LABELS[provider]}</span>
                  <span
                    className={`px-2 py-0.5 rounded-full text-[10px] font-bold ${
                      connected ? "bg-emerald-100 text-emerald-800" : "bg-stone-100 text-stone-600"
                    }`}
                  >
                    {connected ? t("Conectada", "Connected") : t("Desconectada", "Disconnected")}
                  </span>
                </div>
                <div className="text-[11px] text-[#57534e] space-y-0.5">
                  {connected && (account?.accountEmail || account?.accountName) && (
                    <p className="truncate">{account.accountEmail || account.accountName}</p>
                  )}
                  <p>
                    {used.length
                      ? t(`Cofres aqui: ${used.join(", ")}`, `Vaults here: ${used.join(", ")}`)
                      : t("Nenhum cofre usa esta conta.", "No vault uses this account.")}
                  </p>
                </div>
                {connected ? (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => handleDisconnect(provider)}
                    className="py-1 px-2.5 rounded-md border border-rose-200 text-rose-700 hover:bg-rose-50 text-[11px] font-semibold inline-flex items-center gap-1 disabled:opacity-45"
                  >
                    <CloudOff className="w-3 h-3" />
                    {t("Desconectar", "Disconnect")}
                  </button>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => handleConnect(provider)}
                    className="py-1.5 px-2.5 rounded-md bg-[#422006] hover:bg-[#291403] text-[#fef08a] text-[11px] font-bold disabled:opacity-45"
                  >
                    {connecting === provider
                      ? t("Aguardando login...", "Waiting for login...")
                      : t(`Conectar ${PROVIDER_LABELS[provider]}`, `Connect ${PROVIDER_LABELS[provider]}`)}
                  </button>
                )}
              </div>
            );
          })}
        </div>
        {confirm?.kind === "disconnect" && (
          <ConfirmBox
            title={t(
              `Desconectar o ${PROVIDER_LABELS[confirm.provider]}?`,
              `Disconnect ${PROVIDER_LABELS[confirm.provider]}?`
            )}
            confirmLabel={t("Desconectar", "Disconnect")}
            busy={busy}
            onConfirm={() => void disconnect(confirm.provider)}
            onCancel={() => setConfirm(null)}
          >
            <p>
              {t(
                `Estes cofres param de sincronizar neste aparelho até você conectar de novo: ${vaultsIn(confirm.provider).map((v) => v.name).join(", ")}. Nada é apagado.`,
                `These vaults stop syncing on this device until you connect again: ${vaultsIn(confirm.provider).map((v) => v.name).join(", ")}. Nothing is deleted.`
              )}
            </p>
          </ConfirmBox>
        )}
        <button
          type="button"
          disabled={busy || picker === "import"}
          onClick={() => setPicker("import")}
          className={PLAIN_BUTTON}
        >
          <CloudDownload className="w-3.5 h-3.5" />
          {t(
            "Trazer para este aparelho um cofre que está na nuvem",
            "Bring to this device a vault that is in the cloud"
          )}
        </button>
        {picker === "import" && renderPicker("import")}
      </section>

      {/* 3. Single-file backup (.sbackup) */}
      <section className="space-y-2.5 pt-3 border-t border-[#e5dfd3]">
        <h3 className={SECTION_TITLE}>
          <Archive className="w-4 h-4 text-amber-700" />
          {t("Backup em arquivo", "Backup file")}
        </h3>
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3">
          <p className="text-xs text-[#57534e]">
            {t(
              "Guarda o cofre inteiro, com os anexos, num único arquivo .sbackup. Um cofre criptografado continua criptografado. A sincronização não substitui o backup: o que você apaga aqui também some da nuvem.",
              "Saves the whole vault, with its attachments, in a single .sbackup file. An encrypted vault stays encrypted. Sync does not replace a backup: what you delete here also disappears from the cloud."
            )}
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

      {/* 4. Advanced */}
      <details
        open={showAdvanced}
        onToggle={(e) => setShowAdvanced(e.currentTarget.open)}
        className="pt-3 border-t border-[#e5dfd3]"
      >
        <summary className="cursor-pointer text-xs font-bold uppercase tracking-wide text-[#57534e]">
          {t("Avançado", "Advanced")}
        </summary>
        <div className="mt-3 space-y-4">
          <div className="p-3.5 rounded-lg bg-amber-50/70 border border-amber-300/70 space-y-2">
            <h4 className="text-xs font-bold text-[#422006]">
              {t("Configurar Client ID", "Configure Client ID")}
            </h4>
            <ClientIdGuide
              draft={draft}
              setDraft={setDraft}
              busy={busy}
              saving={busyAction === "save-oauth"}
              onSave={() => void handleSaveOAuthIds()}
            />
          </div>

          {!isMobile && (
            <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2">
              <h4 className="text-xs font-bold text-[#292524]">
                {t(
                  "Pasta sincronizada por outro programa",
                  "Folder synced by another program"
                )}
              </h4>
              <p className="text-[11px] text-[#57534e]">
                {t(
                  "Se a pasta do cofre fica dentro do Google Drive para computador, do OneDrive, do Syncthing ou parecido, o A Note percebe as mudanças vindas de outro computador e junta nota por nota, sem sobrescrever as suas edições. Isso já funciona sozinho.",
                  "If the vault's folder is inside Google Drive for desktop, OneDrive, Syncthing or similar, A Note notices changes coming from another computer and merges them note by note, without overwriting your edits. This already works by itself."
                )}
              </p>
              {activeVault?.unlocked && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleCheckFolderMergeNow()}
                  className={PLAIN_BUTTON}
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${busyAction === "folder-merge" ? "animate-spin" : ""}`}
                  />
                  {t("Verificar a pasta agora", "Check the folder now")}
                </button>
              )}
            </div>
          )}
        </div>
      </details>
    </div>
  );
};
