import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import { PROVIDER_LABELS } from "./cloud";
import type {
  CloudAccountStatus,
  CloudFolderInfo,
  CloudProvider,
  VaultSummary,
} from "./types";

type T = (pt: string, en: string) => string;

/** The cloud accounts of this device. `null` until the first answer: not knowing is different
 *  from being disconnected. */
export function useCloudAccounts() {
  const [accounts, setAccounts] = useState<CloudAccountStatus[] | null>(null);
  const refresh = useCallback(async () => {
    try {
      setAccounts(await api.cloudGetAccountStatuses());
    } catch {
      // ignore in non-tauri preview
    }
  }, []);
  useEffect(() => {
    void refresh();
  }, [refresh]);
  const accountOf = (provider: CloudProvider) => accounts?.find((a) => a.provider === provider);
  return { accounts, refresh, accountOf };
}

/** Whether this vault of the device syncs with this very cloud folder. */
export const syncsWith = (vault: VaultSummary, folder: CloudFolderInfo) =>
  vault.cloudSync?.provider === folder.provider && vault.cloudSync.remoteFolderId === folder.id;

/** The vault of this device kept in this cloud folder, if any: the one that syncs with it, or
 *  the same vault (by its id) linked to another folder or to none. */
export const localVaultIn = (folder: CloudFolderInfo, vaults: VaultSummary[]) =>
  vaults.find((v) => syncsWith(v, folder)) ??
  (folder.vaultId ? vaults.find((v) => v.id === folder.vaultId) : undefined) ??
  null;

/** Says that the vault of this folder is already on this device, and how to make it use this
 *  folder when it syncs with another one (or with none). */
export const alreadyHereText = (t: T, local: VaultSummary, folder: CloudFolderInfo) =>
  syncsWith(local, folder)
    ? t(`Já está aqui: "${local.name}"`, `Already here: "${local.name}"`)
    : t(
        `Já está aqui: "${local.name}", guardado em outra pasta. Para usar esta, abra o cofre e use Trocar de nuvem.`,
        `Already here: "${local.name}", kept in another folder. To use this one, open the vault and use Switch cloud.`
      );

/** Folders of the account that hold a vault not on this device. */
export const vaultsNotHere = (folders: CloudFolderInfo[], vaults: VaultSummary[]) =>
  folders.filter((f) => f.hasVaultFile && !localVaultIn(f, vaults));

export const connectedMessage = (t: T, provider: CloudProvider, status: CloudAccountStatus) => {
  const who = status.accountEmail ?? status.accountName;
  return t(
    `${PROVIDER_LABELS[provider]} conectado${who ? ` como ${who}` : ""}. Isso não muda onde os seus cofres são guardados.`,
    `${PROVIDER_LABELS[provider]} connected${who ? ` as ${who}` : ""}. This does not change where your vaults are kept.`
  );
};

/** Where to go when the provider still has no Client ID, said from outside Contas e aparelhos. */
export const missingClientIdElsewhere = (t: T, provider: CloudProvider) =>
  t(
    `Falta o Client ID do ${PROVIDER_LABELS[provider]}. Configure-o em Configurações > Contas e aparelhos e conecte de novo.`,
    `The ${PROVIDER_LABELS[provider]} Client ID is missing. Set it up in Settings > Accounts & devices and connect again.`
  );

export const importedMessage = (t: T, summary: VaultSummary, provider: CloudProvider) =>
  t(
    `Cofre "${summary.name}" trazido do ${PROVIDER_LABELS[provider]}. Ele continua sincronizando com essa nuvem.`,
    `Vault "${summary.name}" brought from ${PROVIDER_LABELS[provider]}. It keeps syncing with that cloud.`
  );

export const importFromCloud = (folder: CloudFolderInfo) =>
  api.cloudImportVault({
    provider: folder.provider,
    folderId: folder.id,
    folderName: folder.name,
  });
