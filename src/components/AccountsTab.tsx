import React, { useEffect, useRef, useState } from "react";
import { CloudDownload, CloudOff, KeyRound, RefreshCw, Users } from "lucide-react";
import { api } from "../api";
import { CLOUD_PROVIDERS, PROVIDER_LABELS } from "../cloud";
import {
  alreadyHereText,
  connectedMessage,
  importedMessage,
  importFromCloud,
  localVaultIn,
  useCloudAccounts,
  vaultsNotHere,
} from "../cloudAccounts";
import { useI18n } from "../i18n";
import type {
  AppSettings,
  CloudFolderInfo,
  CloudProvider,
  SaveSettingsResponse,
  VaultSummary,
  VaultToReattach,
} from "../types";
import { ClientIdGuide } from "./ClientIdGuide";
import { ConfirmBox, MessageText } from "./CloudMessages";
import { LanDevicesSection } from "./LanSyncSection";
import { ReattachNotice } from "./ReattachNotice";
import {
  DANGER_LINK,
  DARK_BUTTON,
  DETAILS,
  DETAILS_SUMMARY,
  FeedbackBox,
  PLAIN_BUTTON,
  SECTION_TITLE,
  useActionRunner,
} from "./settingsUi";

interface AccountsTabProps {
  /** The settings as saved: the Client IDs are saved on their own, without the other tabs. */
  savedSettings: AppSettings;
  draft: AppSettings;
  setDraft: React.Dispatch<React.SetStateAction<AppSettings>>;
  activeVault: VaultSummary | null;
  vaults: VaultSummary[];
  isMobile?: boolean;
  onSaveSettings: (next: AppSettings) => Promise<SaveSettingsResponse>;
  onVaultsChanged: (preferredVaultId?: string) => void;
}

type FolderList =
  | { state: "loading" }
  | { state: "ready"; folders: CloudFolderInfo[] }
  | { state: "error"; error: string };

/** Settings > App > Accounts & devices: cloud accounts, paired devices and Client IDs. */
export const AccountsTab: React.FC<AccountsTabProps> = ({
  savedSettings,
  draft,
  setDraft,
  activeVault,
  vaults,
  isMobile = false,
  onSaveSettings,
  onVaultsChanged,
}) => {
  const { t } = useI18n();
  const { accounts, refresh, accountOf } = useCloudAccounts();
  const { busy, busyAction, feedback, run } = useActionRunner();
  const [confirmDisconnect, setConfirmDisconnect] = useState<CloudProvider | null>(null);
  /** The vaults found in each account, for the accounts whose list is open. */
  const [lists, setLists] = useState<Partial<Record<CloudProvider, FolderList>>>({});
  /** The account whose Client ID form is open in its card. */
  const [settingUp, setSettingUp] = useState<CloudProvider | null>(null);
  /** Vaults of this device the account cannot reach the folder of, per account. */
  const [reattach, setReattach] = useState<Partial<Record<CloudProvider, VaultToReattach[]>>>({});

  /** Looks for vaults whose folder the account lost (another account, a new Client ID). A
   *  failure only leaves the notice out: the sync panel of the vault says what went wrong. */
  const checkReattach = async (provider: CloudProvider) => {
    try {
      const items = await api.cloudVaultsToReattach(provider);
      setReattach((prev) => ({ ...prev, [provider]: items }));
    } catch {
      setReattach((prev) => ({ ...prev, [provider]: [] }));
    }
  };

  // Once per account, when the tab opens connected: the account may have changed since
  const checkedOnOpen = useRef(false);
  useEffect(() => {
    if (!accounts || checkedOnOpen.current) return;
    checkedOnOpen.current = true;
    for (const p of CLOUD_PROVIDERS) {
      if (accountOf(p)?.connected && vaultsIn(p).length > 0) void checkReattach(p);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accounts]);

  const vaultsIn = (provider: CloudProvider) =>
    vaults.filter((v) => v.cloudSync?.provider === provider);
  const typedClientId = (provider: CloudProvider) =>
    (provider === "googleDrive" ? draft.oauth.googleClientId : draft.oauth.onedriveClientId).trim();
  const hasClientId = (provider: CloudProvider) =>
    Boolean(accountOf(provider)?.hasClientId) || Boolean(typedClientId(provider));

  // A provider with no Client ID opens its form at once: there is nothing else to do in the card
  useEffect(() => {
    if (!accounts || settingUp) return;
    const missing = CLOUD_PROVIDERS.find(
      (p) => !accountOf(p)?.connected && !accountOf(p)?.hasClientId
    );
    if (missing) setSettingUp(missing);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accounts]);

  const loadList = async (provider: CloudProvider): Promise<CloudFolderInfo[] | null> => {
    setLists((prev) => ({ ...prev, [provider]: { state: "loading" } }));
    try {
      const folders = (await api.cloudListFolders(provider)).filter((f) => f.hasVaultFile);
      setLists((prev) => ({ ...prev, [provider]: { state: "ready", folders } }));
      return folders;
    } catch (err) {
      setLists((prev) => ({ ...prev, [provider]: { state: "error", error: String(err) } }));
      return null;
    }
  };

  const closeList = (provider: CloudProvider) =>
    setLists((prev) => {
      const next = { ...prev };
      delete next[provider];
      return next;
    });

  const handleSaveClientIds = () =>
    void run("save-oauth", async () => {
      await onSaveSettings({ ...savedSettings, oauth: draft.oauth });
      await refresh();
      setSettingUp(null);
      return t("Client ID salvo. Agora você pode conectar a conta.", "Client ID saved. You can now connect the account.");
    });

  const handleConnect = (provider: CloudProvider) => {
    if (!hasClientId(provider)) {
      setSettingUp(provider);
      return;
    }
    void run(`connect-${provider}`, async () => {
      // A Client ID typed but not saved yet must reach the backend before connecting
      if (typedClientId(provider) && !accountOf(provider)?.hasClientId) {
        await onSaveSettings({ ...savedSettings, oauth: draft.oauth });
      }
      const status = await api.cloudConnectAccount(provider);
      await refresh();
      setSettingUp(null);
      let text = connectedMessage(t, provider, status);
      // Another account or Client ID: the vaults of this device may have lost their folder
      if (vaultsIn(provider).length > 0) await checkReattach(provider);
      // The second device: the vaults are already in the account, waiting to be brought here
      const folders = await loadList(provider);
      const missing = folders ? vaultsNotHere(folders, vaults).length : 0;
      if (missing > 0) {
        text +=
          " " +
          t(
            `Encontramos ${missing} cofre(s) no ${PROVIDER_LABELS[provider]} que não estão neste aparelho: veja abaixo, no cartão da conta.`,
            `We found ${missing} vault(s) on ${PROVIDER_LABELS[provider]} that are not on this device: see below, in the account's card.`
          );
      } else {
        closeList(provider);
      }
      return text;
    });
  };

  const disconnect = (provider: CloudProvider) =>
    void run(`disconnect-${provider}`, async () => {
      const revoked = await api.cloudDisconnectAccount(provider);
      setConfirmDisconnect(null);
      closeList(provider);
      await refresh();
      if (revoked) {
        return t(
          `${PROVIDER_LABELS[provider]} desconectado deste aparelho, e a autorização do A Note foi cancelada na sua conta.`,
          `${PROVIDER_LABELS[provider]} disconnected from this device, and A Note's authorization was cancelled in your account.`
        );
      }
      // Forgetting the tokens here does not cancel them at the provider
      const where =
        provider === "googleDrive" ? "myaccount.google.com/connections" : "account.live.com/consent/Manage";
      return t(
        `${PROVIDER_LABELS[provider]} desconectado deste aparelho. A autorização do A Note continua válida na sua conta: para cancelá-la, remova o acesso do app em ${where}.`,
        `${PROVIDER_LABELS[provider]} disconnected from this device. A Note's authorization is still valid in your account: to cancel it, remove the app's access at ${where}.`
      );
    });

  const handleDisconnect = (provider: CloudProvider) => {
    if (vaultsIn(provider).length > 0) setConfirmDisconnect(provider);
    else disconnect(provider);
  };

  const handleImport = (folder: CloudFolderInfo) =>
    void run(`import-${folder.provider}:${folder.id}`, async () => {
      const summary = await importFromCloud(folder);
      onVaultsChanged(summary.id);
      return importedMessage(t, summary, folder.provider);
    });

  const renderVaultList = (provider: CloudProvider, list: FolderList) => (
    <div data-cloud-vaults={provider} className="space-y-1.5">
      {list.state === "loading" && (
        <p className="text-[#78716c]">{t("Procurando cofres...", "Looking for vaults...")}</p>
      )}
      {list.state === "error" && (
        <div role="alert" className="p-2.5 rounded-md bg-rose-50 border border-rose-200 text-rose-800">
          <MessageText text={list.error} />
        </div>
      )}
      {list.state === "ready" && list.folders.length === 0 && (
        <p className="text-[#78716c]">
          {t(
            `Nenhum cofre na pasta A Note do ${PROVIDER_LABELS[provider]}.`,
            `No vaults in the A Note folder on ${PROVIDER_LABELS[provider]}.`
          )}
        </p>
      )}
      {list.state === "ready" && list.folders.length > 0 && (
        <ul className="divide-y divide-[#e5dfd3] border border-[#e5dfd3] rounded-md">
          {list.folders.map((folder) => {
            const local = localVaultIn(folder, vaults);
            return (
              <li
                key={folder.id}
                className="p-2 flex items-center justify-between gap-2 flex-wrap"
              >
                <span className="font-semibold">{folder.name}</span>
                {local ? (
                  <span className="text-emerald-700 font-semibold">
                    {alreadyHereText(t, local, folder)}
                  </span>
                ) : (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => handleImport(folder)}
                    className={PLAIN_BUTTON}
                  >
                    <CloudDownload className="w-3.5 h-3.5" />
                    {busyAction === `import-${folder.provider}:${folder.id}`
                      ? t("Trazendo...", "Bringing...")
                      : t("Trazer para este aparelho", "Bring to this device")}
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );

  return (
    <div className="space-y-5">
      {/* 1. Cloud accounts */}
      <section className="space-y-2.5">
        <h3 className={SECTION_TITLE}>
          <Users className="w-4 h-4 text-amber-700" />
          {t("Contas de nuvem", "Cloud accounts")}
        </h3>
        <p className="text-[11px] text-[#57534e]">
          {t(
            "Conectar uma conta só dá acesso a ela. Nenhum cofre muda de lugar por causa disso: cada cofre escolhe a sua nuvem em Sincronização.",
            "Connecting an account only gives access to it. No vault changes place because of that: each vault chooses its cloud under Sync."
          )}
        </p>
        <FeedbackBox feedback={feedback} />
        <div className="grid grid-cols-1 gap-3">
          {CLOUD_PROVIDERS.map((provider) => {
            const account = accountOf(provider);
            const connected = Boolean(account?.connected);
            const used = vaultsIn(provider).map((v) => v.name);
            const list = lists[provider];
            const connecting = busyAction === `connect-${provider}`;
            return (
              <div
                key={provider}
                data-account={provider}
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
                      ? t(
                          `Cofres deste aparelho nesta conta: ${used.join(", ")}`,
                          `This device's vaults in this account: ${used.join(", ")}`
                        )
                      : t(
                          "Nenhum cofre deste aparelho usa esta conta.",
                          "No vault of this device uses this account."
                        )}
                  </p>
                </div>

                {connected && (
                  <ReattachNotice
                    provider={provider}
                    items={reattach[provider] ?? []}
                    vaults={vaults}
                    onVaultsChanged={onVaultsChanged}
                    onDone={(vaultId) =>
                      setReattach((prev) => ({
                        ...prev,
                        [provider]: (prev[provider] ?? []).filter((i) => i.vaultId !== vaultId),
                      }))
                    }
                  />
                )}

                {settingUp === provider && !connected && (
                  <div className="p-3 rounded-lg bg-amber-50/70 border border-amber-300/70 space-y-2">
                    <p className="font-bold text-[#422006] flex items-center gap-1.5">
                      <KeyRound className="w-3.5 h-3.5" />
                      {accountOf(provider)?.hasClientId
                        ? t("Trocar o Client ID", "Change the Client ID")
                        : t(
                            "Antes de conectar, falta o Client ID",
                            "Before connecting, the Client ID is missing"
                          )}
                    </p>
                    <ClientIdGuide
                      draft={draft}
                      setDraft={setDraft}
                      busy={busy}
                      saving={busyAction === "save-oauth"}
                      onSave={handleSaveClientIds}
                      provider={provider}
                    />
                  </div>
                )}

                <div className="flex flex-wrap gap-2">
                  {connected ? (
                    <>
                      <button
                        type="button"
                        disabled={busy || list?.state === "loading"}
                        onClick={() => (list ? closeList(provider) : void loadList(provider))}
                        className={PLAIN_BUTTON}
                      >
                        <CloudDownload className="w-3.5 h-3.5" />
                        {list ? t("Fechar a lista", "Close the list") : t("Ver cofres", "See vaults")}
                      </button>
                      {list && list.state !== "loading" && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void loadList(provider)}
                          className="text-[11px] font-semibold text-[#57534e] hover:text-[#292524] inline-flex items-center gap-1 disabled:opacity-45"
                        >
                          <RefreshCw className="w-3 h-3" />
                          {t("Atualizar", "Refresh")}
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleDisconnect(provider)}
                        className={DANGER_LINK}
                      >
                        <CloudOff className="w-3 h-3" />
                        {t("Desconectar", "Disconnect")}
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => handleConnect(provider)}
                      className={DARK_BUTTON}
                    >
                      {connecting
                        ? t("Aguardando login...", "Waiting for login...")
                        : t(`Conectar ${PROVIDER_LABELS[provider]}`, `Connect ${PROVIDER_LABELS[provider]}`)}
                    </button>
                  )}
                </div>

                {connected && list && renderVaultList(provider, list)}
              </div>
            );
          })}
        </div>
        {confirmDisconnect && (
          <ConfirmBox
            title={t(
              `Desconectar o ${PROVIDER_LABELS[confirmDisconnect]}?`,
              `Disconnect ${PROVIDER_LABELS[confirmDisconnect]}?`
            )}
            confirmLabel={t("Desconectar", "Disconnect")}
            busy={busy}
            onConfirm={() => disconnect(confirmDisconnect)}
            onCancel={() => setConfirmDisconnect(null)}
          >
            <p>
              {t(
                `Estes cofres param de sincronizar neste aparelho até você conectar de novo: ${vaultsIn(confirmDisconnect).map((v) => v.name).join(", ")}. Nada é apagado.`,
                `These vaults stop syncing on this device until you connect again: ${vaultsIn(confirmDisconnect).map((v) => v.name).join(", ")}. Nothing is deleted.`
              )}
            </p>
          </ConfirmBox>
        )}
      </section>

      {/* 2. Local network */}
      <div className="pt-3 border-t border-[#e5dfd3]">
        <LanDevicesSection
          isMobile={isMobile}
          activeVault={activeVault}
          vaults={vaults}
          onVaultsChanged={onVaultsChanged}
        />
      </div>

      {/* 3. Advanced: the Client IDs, once they are set */}
      <details className={`${DETAILS} mt-2`}>
        <summary className={DETAILS_SUMMARY}>{t("Avançado: Client IDs", "Advanced: Client IDs")}</summary>
        <div className="px-3.5 pb-3.5">
          <ClientIdGuide
            draft={draft}
            setDraft={setDraft}
            busy={busy}
            saving={busyAction === "save-oauth"}
            onSave={handleSaveClientIds}
          />
        </div>
      </details>
    </div>
  );
};
