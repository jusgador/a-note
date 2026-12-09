import React, { useState } from "react";
import { CloudUpload, RefreshCw } from "lucide-react";
import { api } from "../api";
import { PROVIDER_LABELS } from "../cloud";
import { useI18n } from "../i18n";
import type { CloudProvider, VaultSummary, VaultToReattach } from "../types";
import { MessageText } from "./CloudMessages";
import { MAIN_BUTTON } from "./settingsUi";

interface ReattachNoticeProps {
  provider: CloudProvider;
  items: VaultToReattach[];
  vaults: VaultSummary[];
  onVaultsChanged: (preferredVaultId?: string) => void;
  /** An item was dealt with: the caller stops showing it. */
  onDone: (vaultId: string) => void;
}

/**
 * Vaults whose cloud folder the connected account cannot reach, after the user switched account
 * or Client ID. Each one gets a single button: sync with the folder another device already sent
 * the vault to, or send it to a new folder of this account.
 */
export const ReattachNotice: React.FC<ReattachNoticeProps> = ({
  provider,
  items,
  vaults,
  onVaultsChanged,
  onDone,
}) => {
  const { t } = useI18n();
  const [working, setWorking] = useState<string | null>(null);
  const [results, setResults] = useState<{ kind: "ok" | "err"; text: string }[]>([]);
  const label = PROVIDER_LABELS[provider];

  const say = (kind: "ok" | "err", text: string) => setResults((prev) => [...prev, { kind, text }]);

  const reattach = async (item: VaultToReattach) => {
    // Only the outcome of this attempt stays on screen
    setResults([]);
    setWorking(item.vaultId);
    try {
      const linked = item.folder
        ? await api.cloudLinkVault({
            vaultId: item.vaultId,
            provider: item.folder.provider,
            folderId: item.folder.id,
            replace: true,
          })
        : await api.cloudSendVaultToNewFolder(item.vaultId, provider);
      const folder = linked.cloudSync?.remoteFolderName ?? item.folder?.name ?? "";
      onDone(item.vaultId);
      const unlocked = vaults.find((v) => v.id === item.vaultId)?.unlocked ?? linked.unlocked;
      let synced = "";
      if (!unlocked) {
        synced = t(
          " Destrave o cofre para as notas sincronizarem.",
          " Unlock the vault for the notes to sync."
        );
      } else {
        try {
          await api.cloudSyncVault(item.vaultId);
        } catch (err) {
          say("err", String(err));
        }
      }
      say(
        "ok",
        item.folder
          ? t(
              `"${item.vaultName}" agora sincroniza com a pasta "${folder}" do ${label}.${synced}`,
              `"${item.vaultName}" now syncs with the folder "${folder}" on ${label}.${synced}`
            )
          : t(
              `"${item.vaultName}" agora é guardado na pasta "${folder}" desta conta do ${label}.${synced} Nos outros aparelhos, conecte esta mesma conta: o A Note vai oferecer sincronizar com esta pasta. Se quiser, apague a pasta antiga pelo site do ${label}.`,
              `"${item.vaultName}" is now kept in the folder "${folder}" of this ${label} account.${synced} On your other devices, connect this same account: A Note will offer to sync with this folder. If you like, delete the old folder on the ${label} website.`
            )
      );
      onVaultsChanged(item.vaultId);
    } catch (err) {
      say("err", String(err));
    } finally {
      setWorking(null);
    }
  };

  if (items.length === 0 && results.length === 0) return null;
  return (
    <div className="space-y-2" data-reattach={provider}>
      {items.map((item) => (
        <div
          key={item.vaultId}
          role="alert"
          className="p-3 rounded-lg bg-amber-50 border border-amber-300 space-y-2 text-xs text-[#44403c]"
        >
          <p className="font-bold text-amber-900">
            {item.folder
              ? t(
                  `"${item.vaultName}" já está nesta conta do ${label}, na pasta "${item.folder.name}", enviado por outro aparelho.`,
                  `"${item.vaultName}" is already in this ${label} account, in the folder "${item.folder.name}", sent by another device.`
                )
              : t(
                  `"${item.vaultName}" ainda não está nesta conta do ${label}.`,
                  `"${item.vaultName}" is not in this ${label} account yet.`
                )}
          </p>
          <p>
            {t(
              "Isso acontece quando você troca de conta ou de Client ID, ou quando a pasta vai para a lixeira: a conta conectada não encontra mais a pasta que o cofre usava. Suas notas estão seguras neste aparelho.",
              "This happens when you switch account or Client ID, or when the folder goes to the trash: the connected account no longer finds the folder the vault used. Your notes are safe on this device."
            )}
          </p>
          <button
            type="button"
            disabled={working !== null}
            onClick={() => void reattach(item)}
            className={MAIN_BUTTON}
          >
            {item.folder ? (
              <RefreshCw className={`w-3.5 h-3.5 ${working === item.vaultId ? "animate-spin" : ""}`} />
            ) : (
              <CloudUpload className="w-3.5 h-3.5" />
            )}
            {working === item.vaultId
              ? t("Um momento...", "One moment...")
              : item.folder
              ? t("Sincronizar com ele", "Sync with it")
              : t("Enviar para esta conta", "Send to this account")}
          </button>
        </div>
      ))}
      {results.map((r, i) => (
        <div
          key={i}
          role={r.kind === "err" ? "alert" : "status"}
          className={`p-2.5 rounded-md text-xs border ${
            r.kind === "err"
              ? "bg-rose-50 border-rose-200 text-rose-800"
              : "bg-emerald-50 border-emerald-300 text-[#14532d]"
          }`}
        >
          <MessageText text={r.text} />
        </div>
      ))}
    </div>
  );
};
