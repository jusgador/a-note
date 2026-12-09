import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Cloud,
  CloudOff,
  FolderOpen,
  HardDrive,
  RefreshCw,
  Wifi,
} from "lucide-react";
import { api } from "../api";
import { PROVIDER_LABELS } from "../cloud";
import { connectedMessage, missingClientIdElsewhere, useCloudAccounts } from "../cloudAccounts";
import { useI18n } from "../i18n";
import type {
  CloudFolderInfo,
  CloudProvider,
  RefusedCopyNotes,
  VaultSummary,
  VaultToReattach,
} from "../types";
import { CloudFolderPicker } from "./CloudFolderPicker";
import { ConfirmBox, MessageText } from "./CloudMessages";
import { LanVaultLink } from "./LanSyncSection";
import { ReattachNotice } from "./ReattachNotice";
import {
  DETAILS,
  DETAILS_SUMMARY,
  FeedbackBox,
  MAIN_BUTTON,
  PLAIN_BUTTON,
  SECTION_TITLE,
  useActionRunner,
} from "./settingsUi";
import { SyncSchedule } from "./SyncSchedule";

interface VaultSyncTabProps {
  vault: VaultSummary;
  vaults: VaultSummary[];
  isMobile?: boolean;
  onVaultsChanged: (preferredVaultId?: string) => void;
  /** Takes the user to Settings > Accounts & devices. */
  onOpenAccounts: () => void;
}

/** A change waiting for the user's yes. */
type PendingConfirm =
  | { kind: "switch"; folder: CloudFolderInfo }
  /** A folder not created yet: the picker creates it only if `answer(true)`. */
  | { kind: "switch-new"; provider: CloudProvider; name: string; answer: (yes: boolean) => void }
  | { kind: "stop" };

const isUnreadableCopy = (file: string) => file.toLowerCase().startsWith("vault.snote.unreadable-");

/** Some titles of the notes a refused copy would bring, and how many more there are. */
const TitleList: React.FC<{ titles: string[] }> = ({ titles }) => {
  const { t } = useI18n();
  const SHOWN = 12;
  const more = titles.length - SHOWN;
  return (
    <ul className="list-disc pl-5">
      {titles.slice(0, SHOWN).map((title, i) => (
        <li key={i} className="break-words">
          {title.trim() || t("(sem título)", "(untitled)")}
        </li>
      ))}
      {more > 0 && <li className="list-none">{t(`e mais ${more}`, `and ${more} more`)}</li>}
    </ul>
  );
};

/**
 * Unencrypted copies of this encrypted vault that the app refused and left in its folder. Their
 * edits did not reach the vault, so the user is told; the app neither deletes them nor brings
 * their notes in by itself, since nothing proves who wrote them. The user may bring them in,
 * after seeing which notes they are: nothing the vault has is replaced.
 */
export const RefusedCopiesNotice: React.FC<{ vault: VaultSummary; isMobile?: boolean }> = ({
  vault,
  isMobile = false,
}) => {
  const { t } = useI18n();
  const [error, setError] = useState<string | null>(null);
  const [looking, setLooking] = useState<string | null>(null);
  const [preview, setPreview] = useState<RefusedCopyNotes | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const files = vault.refusedCopies ?? [];
  if (files.length === 0 && !done) return null;
  if (files.length === 0) {
    return (
      <div role="status" className="p-3.5 rounded-lg bg-emerald-50 border border-emerald-300 text-xs text-[#14532d]">
        {done}
      </div>
    );
  }
  const one = files.length === 1;
  // Files the vault's key did not open, kept instead of written over; the others had no encryption
  const unreadable = files.filter(isUnreadableCopy);
  const open = files.length - unreadable.length;
  const canBringIn = vault.unlocked && !vault.retired;

  const look = (file: string) => {
    setError(null);
    setDone(null);
    setPreview(null);
    setLooking(file);
    api
      .previewRefusedCopy(vault.id, file)
      .then(setPreview)
      .catch((e) => setError(String(e)))
      .finally(() => setLooking(null));
  };

  const bringIn = () => {
    if (!preview) return;
    setBusy(true);
    setError(null);
    api
      .importRefusedCopy(vault.id, preview.fileName)
      .then((r) => {
        const n = r.newNotes.length + r.changedNotes.length;
        const brought =
          n === 0
            ? t("Nenhuma nota precisou ser trazida.", "No note needed to be brought in.")
            : n === 1
            ? t("1 nota foi trazida para o cofre.", "1 note was brought into the vault.")
            : t(`${n} notas foram trazidas para o cofre.`, `${n} notes were brought into the vault.`);
        const copy = r.copyDeleted
          ? t("A cópia foi apagada.", "The copy was deleted.")
          : t(
              `A cópia não pôde ser apagada: apague o arquivo ${r.fileName} à mão, porque ele guarda as notas sem criptografia.`,
              `The copy could not be deleted: delete the file ${r.fileName} yourself, since it holds the notes unencrypted.`
            );
        setDone(`${brought} ${copy}`);
        setPreview(null);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };

  const nothingToBring = !!preview && preview.newNotes.length + preview.changedNotes.length === 0;
  return (
    <div role="alert" className="p-3.5 rounded-lg bg-amber-50 border border-amber-300 space-y-2 text-xs text-[#44403c]">
      <div className="flex items-center gap-2 font-bold text-amber-900">
        <AlertTriangle className="w-4 h-4 shrink-0 text-amber-600" />
        {one
          ? t("Um arquivo deste cofre foi recusado", "A file of this vault was refused")
          : t(`${files.length} arquivos deste cofre foram recusados`, `${files.length} files of this vault were refused`)}
      </div>
      {open > 0 && (
        <p>
          {open === 1
            ? t(
                "Ele estava sem criptografia: veio de um aparelho que ainda não sabia que o cofre foi criptografado. As edições feitas nele não entraram no cofre, e as notas dele ficam legíveis na pasta enquanto ele existir.",
                "It was not encrypted: it came from a device that did not know yet that the vault was encrypted. The edits made in it did not reach the vault, and its notes stay readable in the folder while it exists."
              )
            : t(
                "Eles estavam sem criptografia: vieram de um aparelho que ainda não sabia que o cofre foi criptografado. As edições feitas neles não entraram no cofre, e as notas deles ficam legíveis na pasta enquanto eles existirem.",
                "They were not encrypted: they came from a device that did not know yet that the vault was encrypted. The edits made in them did not reach the vault, and their notes stay readable in the folder while they exist."
              )}
        </p>
      )}
      {unreadable.length > 0 && (
        <p>
          {t(
            `O arquivo do cofre na pasta não abriu com a chave deste cofre: foi danificado no caminho, gravado com outra chave ou é de outro cofre. Em vez de gravar por cima, o A Note o guardou com outro nome (${unreadable.join(", ")}) e manteve o que este aparelho tinha. O que só existia nele não entrou no cofre.`,
            `The vault file in the folder did not open with this vault's key: it was damaged on the way, written with another key, or belongs to another vault. Instead of writing over it, A Note kept it under another name (${unreadable.join(", ")}) and went on with what this device had. Whatever was only in it did not reach the vault.`
          )}
        </p>
      )}
      <p>
        {one
          ? t(
              "O A Note não apaga o arquivo nem traz as notas dele sozinho, porque não há como saber se o conteúdo é seu. Confira-o e apague-o quando não precisar mais; este aviso some em seguida.",
              "A Note neither deletes the file nor brings its notes in by itself, since there is no way to know the content is yours. Check it and delete it when you no longer need it; this warning then goes away."
            )
          : t(
              "O A Note não apaga os arquivos nem traz as notas deles sozinho, porque não há como saber se o conteúdo é seu. Confira-os e apague-os quando não precisar mais; este aviso some em seguida.",
              "A Note neither deletes the files nor brings their notes in by itself, since there is no way to know the content is yours. Check them and delete them when you no longer need them; this warning then goes away."
            )}
      </p>
      {open > 0 && canBringIn && (
        <p>
          {t(
            "Para recuperar essas edições, veja quais notas a cópia traria e traga-as para o cofre: nada do que o cofre tem é substituído ou apagado, e a cópia é apagada em seguida.",
            "To get those edits back, see which notes the copy would bring and bring them into the vault: nothing the vault has is replaced or deleted, and the copy is deleted afterwards."
          )}
        </p>
      )}
      <ul className="space-y-1.5">
        {files.map((f) => (
          <li key={f} className="flex flex-wrap items-center gap-2">
            <span className="font-mono text-[11px] text-[#57534e] break-all">{f}</span>
            {canBringIn && !isUnreadableCopy(f) && preview?.fileName !== f && (
              <button
                type="button"
                disabled={busy || looking !== null}
                onClick={() => look(f)}
                aria-label={t(`Ver as notas de ${f}`, `See the notes of ${f}`)}
                className={PLAIN_BUTTON}
              >
                {looking === f ? t("Lendo...", "Reading...") : t("Ver as notas desta cópia", "See the notes of this copy")}
              </button>
            )}
          </li>
        ))}
      </ul>
      {preview && (
        <ConfirmBox
          title={t(`O que a cópia ${preview.fileName} traria`, `What the copy ${preview.fileName} would bring`)}
          confirmLabel={
            nothingToBring
              ? t("Apagar a cópia", "Delete the copy")
              : t("Trazer as notas e apagar a cópia", "Bring the notes in and delete the copy")
          }
          busy={busy}
          onConfirm={bringIn}
          onCancel={() => setPreview(null)}
        >
          {nothingToBring && (
            <p>
              {t(
                "Esta cópia não tem nada que o cofre já não tenha. Ela pode ser apagada.",
                "This copy has nothing the vault does not already have. It can be deleted."
              )}
            </p>
          )}
          {preview.newNotes.length > 0 && (
            <div>
              <p>
                {t(
                  `Notas que o cofre não tem (${preview.newNotes.length}):`,
                  `Notes the vault does not have (${preview.newNotes.length}):`
                )}
              </p>
              <TitleList titles={preview.newNotes} />
            </div>
          )}
          {preview.changedNotes.length > 0 && (
            <div>
              <p>
                {t(
                  `Notas diferentes das do cofre (${preview.changedNotes.length}); entram como cópias "(Conflito)", ao lado das que o cofre tem:`,
                  `Notes that differ from the vault's (${preview.changedNotes.length}); they come in as "(Conflict)" copies, next to the ones the vault has:`
                )}
              </p>
              <TitleList titles={preview.changedNotes} />
            </div>
          )}
          {preview.alreadyThere > 0 && !nothingToBring && (
            <p>
              {t(
                `${preview.alreadyThere} nota(s) o cofre já tem, iguais ou em versão mais nova.`,
                `${preview.alreadyThere} note(s) the vault already has, the same or in a later version.`
              )}
            </p>
          )}
          {preview.attachmentsLeftOut > 0 && (
            <p>
              {t(
                `${preview.attachmentsLeftOut} anexo(s) dessas notas ficam de fora: o arquivo não está na pasta do cofre ou não confere com o nome.`,
                `${preview.attachmentsLeftOut} attachment(s) of those notes are left out: the file is not in the vault folder or is not what its name says.`
              )}
            </p>
          )}
          {!nothingToBring && (
            <p>
              {t(
                "Nada prova quem escreveu esta cópia: traga as notas só se elas forem suas. Nenhuma nota do cofre é substituída ou apagada.",
                "Nothing proves who wrote this copy: bring the notes in only if they are yours. No note of the vault is replaced or deleted."
              )}
            </p>
          )}
        </ConfirmBox>
      )}
      {done && <p className="text-emerald-800 font-medium">{done}</p>}
      {!isMobile && (
        <button
          type="button"
          onClick={() => {
            setError(null);
            api.revealRefusedCopy(vault.id, files[0]).catch((e) => setError(String(e)));
          }}
          className={PLAIN_BUTTON}
        >
          <FolderOpen className="w-3.5 h-3.5" />
          {t("Mostrar na pasta", "Show in folder")}
        </button>
      )}
      {error && <p className="text-rose-700">{error}</p>}
    </div>
  );
};

/** Settings > Vault > Sync: where the open vault is kept and who it syncs with. */
export const VaultSyncTab: React.FC<VaultSyncTabProps> = ({
  vault,
  vaults,
  isMobile = false,
  onVaultsChanged,
  onOpenAccounts,
}) => {
  const { t, locale } = useI18n();
  const { accounts, refresh, accountOf } = useCloudAccounts();
  const { busy, busyAction, feedback, setFeedback, run } = useActionRunner();
  const [picking, setPicking] = useState(false);
  const [confirm, setConfirm] = useState<PendingConfirm | null>(null);

  const link = vault.cloudSync ?? null;
  const linkLabel = link ? PROVIDER_LABELS[link.provider] : "";
  const linkDisconnected = Boolean(link && accounts && !accountOf(link.provider)?.connected);
  const connecting =
    (["googleDrive", "oneDrive"] as CloudProvider[]).find(
      (p) => busyAction === `connect-${p}`
    ) ?? null;
  const firstConnected = accounts?.find((a) => a.connected)?.provider ?? "googleDrive";

  // A choice started for one vault must not be finished on another
  useEffect(() => {
    setPicking(false);
    setConfirm(null);
  }, [vault.id]);

  /** The account cannot reach this vault's folder (another account, a new Client ID). */
  const [lost, setLost] = useState<VaultToReattach | null>(null);
  const accountConnected = Boolean(link && accountOf(link.provider)?.connected);
  useEffect(() => {
    setLost(null);
    if (!link || !accountConnected || !link.lastSyncFailed) return;
    let current = true;
    api
      .cloudVaultsToReattach(link.provider, vault.id)
      .then((items) => current && setLost(items[0] ?? null))
      .catch(() => {});
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vault.id, link?.provider, link?.remoteFolderId, link?.lastSyncFailed, accountConnected]);

  const handleConnect = (provider: CloudProvider) => {
    if (!accountOf(provider)?.hasClientId) {
      void run(`connect-${provider}`, async () => {
        throw missingClientIdElsewhere(t, provider);
      });
      return;
    }
    void run(`connect-${provider}`, async () => {
      const status = await api.cloudConnectAccount(provider);
      await refresh();
      return connectedMessage(t, provider, status);
    });
  };

  // The provider always comes from the folder itself, never from what is selected on screen
  const linkTo = (folder: CloudFolderInfo, replace: boolean) =>
    void run("link", async () => {
      try {
        await api.cloudLinkVault({
          vaultId: vault.id,
          provider: folder.provider,
          folderId: folder.id,
          replace,
        });
      } finally {
        // Also when the folder is refused: asking again would only offer the same folder. The
        // folder list stays open to pick another one, as the error message asks.
        setConfirm(null);
      }
      setPicking(false);
      onVaultsChanged(vault.id);
      return t(
        `"${vault.name}" agora é guardado no ${PROVIDER_LABELS[folder.provider]}. Clique em "Sincronizar agora" para enviar e receber as notas.`,
        `"${vault.name}" is now kept on ${PROVIDER_LABELS[folder.provider]}. Click "Sync now" to send and receive the notes.`
      );
    });

  const handlePickFolder = (folder: CloudFolderInfo, confirmed = false) => {
    if (link && !confirmed) setConfirm({ kind: "switch", folder });
    else linkTo(folder, Boolean(link));
  };

  // Leaving the current place is asked before a new folder exists: cancelling creates nothing
  const askBeforeCreating = (provider: CloudProvider, name: string) =>
    new Promise<boolean>((resolve) =>
      setConfirm({
        kind: "switch-new",
        provider,
        name,
        answer: (yes) => {
          setConfirm(null);
          resolve(yes);
        },
      })
    );

  const handleStopSyncing = () =>
    void run("unlink", async () => {
      await api.cloudUnlinkVault(vault.id);
      setConfirm(null);
      onVaultsChanged(vault.id);
      return t(`"${vault.name}" agora fica só neste aparelho.`, `"${vault.name}" is now only on this device.`);
    });

  const handleSyncNow = () =>
    void run("sync-now", async () => {
      try {
        return (await api.cloudSyncVault(vault.id)).message;
      } finally {
        // Also after a failure: the reason is recorded in the vault's link
        onVaultsChanged(vault.id);
      }
    });

  const handleSchedule = (intervalSeconds: number, syncOnSave: boolean) => {
    const seconds =
      intervalSeconds === 0 ? 0 : Math.max(10, Math.min(86400, Math.round(intervalSeconds)));
    void run("sync-options", async () => {
      await api.cloudUpdateSyncOptions({ vaultId: vault.id, syncIntervalSeconds: seconds, syncOnSave });
      onVaultsChanged(vault.id);
      return null;
    });
  };

  const handleCheckFolderNow = () =>
    void run("folder-merge", async () => {
      const rep = await api.syncVaultFolderNow(vault.id);
      // The check may also have set a copy aside, or found one gone
      onVaultsChanged(vault.id);
      if (!rep) {
        return t(
          "Nenhuma alteração externa pendente detectada na pasta deste cofre.",
          "No pending external changes detected in this vault's folder."
        );
      }
      return t(
        `Merge concluído na pasta local: +${rep.notesAdded} nova(s), ${rep.notesUpdated} atualizada(s), ${rep.conflictsCreated} conflito(s) preservado(s).`,
        `Local folder merge completed: +${rep.notesAdded} new, ${rep.notesUpdated} updated, ${rep.conflictsCreated} conflict(s) preserved.`
      );
    });

  // A sync that failed already shows its reason in the vault's own panel
  const alreadyInPanel =
    feedback?.kind === "err" && link?.lastSyncFailed && link.lastSyncStatus === feedback.text;

  const formatDate = (iso: string) => new Date(iso).toLocaleString(locale);

  /** `isNew`: the folder is created only when this is confirmed. */
  const renderSwitchConfirm = (
    provider: CloudProvider,
    name: string,
    isNew: boolean,
    onConfirm: () => void,
    onCancel: () => void
  ) => {
    const to = PROVIDER_LABELS[provider];
    const sameCloud = link?.provider === provider;
    return (
      <ConfirmBox
        title={
          sameCloud
            ? t(`Trocar a pasta deste cofre no ${to}?`, `Change this vault's folder on ${to}?`)
            : t(
                `Este cofre está no ${linkLabel}. Passar para o ${to}?`,
                `This vault is on ${linkLabel}. Move it to ${to}?`
              )
        }
        confirmLabel={
          !sameCloud
            ? t(`Passar para o ${to}`, `Move to ${to}`)
            : isNew
            ? t(`Criar e usar a pasta "${name}"`, `Create and use folder "${name}"`)
            : t(`Usar a pasta "${name}"`, `Use folder "${name}"`)
        }
        busy={busy}
        onConfirm={onConfirm}
        onCancel={onCancel}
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

  const renderCloudHome = () => {
    if (!link && vault.retired) {
      // A vault replaced by a new one is not offered a cloud: that would send out the old key's copy
      return (
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5 text-xs">
          <div className="flex items-center gap-2 font-bold text-[#292524]">
            <HardDrive className="w-4 h-4 text-[#57534e]" />
            {t("Só neste aparelho", "Only on this device")}
          </div>
          <p className="text-[#57534e]">
            {t(
              "Este cofre foi substituído por outro com chave nova e fica só para conferência. Para guardar as notas numa nuvem, ligue a sincronização no cofre novo.",
              "This vault was replaced by a new one with a new key and stays only to be checked. To keep the notes in a cloud, turn sync on in the new vault."
            )}
          </p>
        </div>
      );
    }
    if (!link) {
      return (
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5 text-xs">
          <div className="flex items-center gap-2 font-bold text-[#292524]">
            <HardDrive className="w-4 h-4 text-[#57534e]" />
            {t("Só neste aparelho", "Only on this device")}
          </div>
          <p className="text-[#57534e]">
            {t("Este cofre não é enviado para nenhuma nuvem.", "This vault is not sent to any cloud.")}
          </p>
          <button
            type="button"
            disabled={busy || picking}
            onClick={() => setPicking(true)}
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
        ) : lost ? null : failed ? (
          <>
            <p className="font-bold">{t("A última sincronização falhou.", "The last sync failed.")}</p>
            {link.lastSyncStatus && <MessageText text={link.lastSyncStatus} />}
          </>
        ) : synced ? (
          link.lastSyncStatus && <p>{link.lastSyncStatus}</p>
        ) : (
          <p>{t("Ainda não sincronizou com esta pasta.", "It has not synced with this folder yet.")}</p>
        )}
        <ReattachNotice
          provider={link.provider}
          items={lost ? [lost] : []}
          vaults={vaults}
          onVaultsChanged={onVaultsChanged}
          onDone={() => {
            setLost(null);
            // The error of the failed sync above no longer applies
            setFeedback(null);
          }}
        />
        {link.lastSyncedAt && (
          <p className="text-[11px] opacity-80">
            {failed
              ? t("Última vez que deu certo: ", "Last time it worked: ")
              : t("Última sincronização: ", "Last sync: ")}
            {formatDate(link.lastSyncedAt)}
          </p>
        )}
        {vault.retired && (
          <p>
            {t(
              "Este cofre foi substituído por outro com chave nova. A sincronização dele continua para que os outros aparelhos saibam da troca; para guardar as notas numa nuvem, ligue a sincronização no cofre novo.",
              "This vault was replaced by a new one with a new key. Its sync goes on so that the other devices learn of the replacement; to keep the notes in a cloud, turn sync on in the new vault."
            )}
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
              <RefreshCw className={`w-3.5 h-3.5 ${busyAction === "sync-now" ? "animate-spin" : ""}`} />
              {busyAction === "sync-now" ? t("Sincronizando...", "Syncing...") : t("Sincronizar agora", "Sync now")}
            </button>
          )}
          {!vault.retired && (
            <button
              type="button"
              disabled={busy || picking}
              onClick={() => setPicking(true)}
              className={PLAIN_BUTTON}
            >
              <Cloud className="w-3.5 h-3.5" />
              {t("Trocar de nuvem", "Switch cloud")}
            </button>
          )}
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
        <SyncSchedule link={link} busy={busy} onApply={handleSchedule} />
      </div>
    );
  };

  return (
    <div className="space-y-5">
      {!alreadyInPanel && <FeedbackBox feedback={feedback} />}
      <RefusedCopiesNotice vault={vault} isMobile={isMobile} />

      {/* 1. Cloud */}
      <section className="space-y-2.5">
        <h3 className={SECTION_TITLE}>
          <Cloud className="w-4 h-4 text-amber-700" />
          {t("Nuvem", "Cloud")}
        </h3>
        <p className="text-[11px] text-[#57534e]">
          {t(
            "Cada cofre usa uma nuvem por vez. Uma cópia completa fica sempre neste aparelho.",
            "Each vault uses one cloud at a time. A full copy is always on this device."
          )}
        </p>
        {renderCloudHome()}
        {confirm?.kind === "stop" && (
          <ConfirmBox
            title={t(
              `Parar de sincronizar "${vault.name}" neste aparelho?`,
              `Stop syncing "${vault.name}" on this device?`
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
        {confirm?.kind === "switch" &&
          renderSwitchConfirm(
            confirm.folder.provider,
            confirm.folder.name,
            false,
            () => linkTo(confirm.folder, true),
            () => setConfirm(null)
          )}
        {confirm?.kind === "switch-new" &&
          renderSwitchConfirm(
            confirm.provider,
            confirm.name,
            true,
            () => confirm.answer(true),
            () => confirm.answer(false)
          )}
        {picking && (
          <CloudFolderPicker
            key={`link:${vault.id}`}
            mode="link"
            accounts={accounts ?? []}
            initialProvider={link?.provider ?? firstConnected}
            currentLink={link}
            suggestedName={vault.name}
            busy={busy || confirm !== null}
            connecting={connecting}
            onConnect={handleConnect}
            onPick={handlePickFolder}
            confirmCreate={link ? askBeforeCreating : undefined}
            onCancel={() => setPicking(false)}
          />
        )}
      </section>

      {/* 2. Local network */}
      <section className="space-y-2.5 pt-3 border-t border-[#e5dfd3]">
        <h3 className={SECTION_TITLE}>
          <Wifi className="w-4 h-4 text-amber-700" />
          {t("Rede local (sem nuvem)", "Local network (no cloud)")}
        </h3>
        <LanVaultLink vault={vault} onVaultsChanged={onVaultsChanged} onOpenAccounts={onOpenAccounts} />
      </section>

      {/* 3. Folder kept in sync by another program */}
      {!isMobile && (
        <details className={DETAILS}>
          <summary className={DETAILS_SUMMARY}>
            {t("Pasta sincronizada por outro programa", "Folder synced by another program")}
          </summary>
          <div className="px-3.5 pb-3.5 space-y-2">
            <p className="text-[11px] text-[#57534e]">
              {t(
                "Se a pasta do cofre fica dentro do Google Drive para computador, do OneDrive, do Syncthing ou parecido, o A Note percebe as mudanças vindas de outro computador e junta nota por nota, sem sobrescrever as suas edições. Isso já funciona sozinho.",
                "If the vault's folder is inside Google Drive for desktop, OneDrive, Syncthing or similar, A Note notices changes coming from another computer and merges them note by note, without overwriting your edits. This already works by itself."
              )}
            </p>
            {vault.unlocked && (
              <button type="button" disabled={busy} onClick={handleCheckFolderNow} className={PLAIN_BUTTON}>
                <RefreshCw className={`w-3.5 h-3.5 ${busyAction === "folder-merge" ? "animate-spin" : ""}`} />
                {t("Verificar a pasta agora", "Check the folder now")}
              </button>
            )}
          </div>
        </details>
      )}
    </div>
  );
};
