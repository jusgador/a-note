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

/** The vault of this device kept in this cloud folder, if any. */
export const localVaultIn = (folder: CloudFolderInfo, vaults: VaultSummary[]) =>
  vaults.find(
    (v) => v.cloudSync?.provider === folder.provider && v.cloudSync.remoteFolderId === folder.id
  ) ?? null;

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
