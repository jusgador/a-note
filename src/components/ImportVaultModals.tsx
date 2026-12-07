import React, { useEffect, useState } from "react";
import { CloudDownload, Monitor, Users, Wifi, X } from "lucide-react";
import { useAndroidBack } from "../androidBack";
import { api } from "../api";
import {
  connectedMessage,
  importedMessage,
  importFromCloud,
  missingClientIdElsewhere,
  useCloudAccounts,
} from "../cloudAccounts";
import { useI18n } from "../i18n";
import type { CloudFolderInfo, CloudProvider, LanPeerInfo, VaultSummary } from "../types";
import { CloudFolderPicker } from "./CloudFolderPicker";
import { LanPeerVaults } from "./LanSyncSection";
import { FeedbackBox, PLAIN_BUTTON, useActionRunner } from "./settingsUi";

const ModalShell: React.FC<{
  title: string;
  icon: React.ReactNode;
  onClose: () => void;
  children: React.ReactNode;
}> = ({ title, icon, onClose, children }) => {
  const { t } = useI18n();
  useAndroidBack(true, () => onClose());
  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 backdrop-blur-[2px] p-4"
    >
      <div
        role="dialog"
        aria-label={title}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl"
      >
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50 text-[#422006]">
          <div className="flex items-center gap-2 font-bold">
            {icon}
            <span>{title}</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={t("Fechar", "Close")}
            className="p-1.5 rounded-md hover:bg-black/10"
          >
            <X className="w-4 h-4" />
          </button>
        </div>
        <div className="p-5 space-y-3.5 text-xs">{children}</div>
      </div>
    </div>
  );
};

interface CloudImportModalProps {
  vaults: VaultSummary[];
  onClose: () => void;
  /** The vault was brought here: it becomes the open one. */
  onImported: (summary: VaultSummary, message: string) => void;
  /** Settings > Accounts & devices, where a missing Client ID is set up. */
  onOpenAccounts: () => void;
}

/** Brings to this device a vault kept in Google Drive or OneDrive. */
export const CloudImportModal: React.FC<CloudImportModalProps> = ({
  vaults,
  onClose,
  onImported,
  onOpenAccounts,
}) => {
  const { t } = useI18n();
  const { accounts, refresh, accountOf } = useCloudAccounts();
  const { busy, busyAction, feedback, setFeedback, run } = useActionRunner();
  const [missingClientId, setMissingClientId] = useState(false);
  const connecting =
    (["googleDrive", "oneDrive"] as CloudProvider[]).find((p) => busyAction === `connect-${p}`) ??
    null;
  const firstConnected = accounts?.find((a) => a.connected)?.provider ?? "googleDrive";

  const handleConnect = (provider: CloudProvider) => {
    if (!accountOf(provider)?.hasClientId) {
      setMissingClientId(true);
      setFeedback({ kind: "err", text: missingClientIdElsewhere(t, provider) });
      return;
    }
    setMissingClientId(false);
    void run(`connect-${provider}`, async () => {
      const status = await api.cloudConnectAccount(provider);
      await refresh();
      return connectedMessage(t, provider, status);
    });
  };

  const handlePick = (folder: CloudFolderInfo) =>
    void run("import", async () => {
      const summary = await importFromCloud(folder);
      onImported(summary, importedMessage(t, summary, folder.provider));
      return null;
    });

  return (
    <ModalShell
      title={t("Trazer um cofre da nuvem", "Bring a vault from the cloud")}
      icon={<CloudDownload className="w-5 h-5" />}
      onClose={busy ? () => {} : onClose}
    >
      <p className="text-[#57534e] leading-relaxed">
        {t(
          "Mostra os cofres que estão na pasta A Note da sua conta. O cofre trazido fica neste aparelho e continua sincronizando com a nuvem. Se ele for criptografado, abre com a mesma senha ou chave dos outros aparelhos.",
          "Shows the vaults in the A Note folder of your account. The vault brought here stays on this device and keeps syncing with the cloud. If it is encrypted, it opens with the same password or key as on the other devices."
        )}
      </p>
      <FeedbackBox feedback={feedback} />
      {missingClientId && (
        <button type="button" onClick={onOpenAccounts} className={PLAIN_BUTTON}>
          <Users className="w-3.5 h-3.5" />
          {t("Abrir Contas e aparelhos", "Open Accounts & devices")}
        </button>
      )}
      {accounts === null ? (
        <p className="text-[#78716c]">{t("Carregando contas...", "Loading accounts...")}</p>
      ) : (
        <CloudFolderPicker
          mode="import"
          accounts={accounts}
          initialProvider={firstConnected}
          currentLink={null}
          vaults={vaults}
          suggestedName=""
          busy={busy}
          connecting={connecting}
          onConnect={handleConnect}
          onPick={handlePick}
          onCancel={onClose}
        />
      )}
      {busyAction === "import" && (
        <p className="text-[#78716c]">{t("Trazendo o cofre...", "Bringing the vault...")}</p>
      )}
    </ModalShell>
  );
};

interface LanImportModalProps {
  vaults: VaultSummary[];
  activeVaultId: string | null;
  onClose: () => void;
  onVaultsChanged: (preferredVaultId?: string) => void;
  /** Settings > Accounts & devices, where pairing is. */
  onOpenAccounts: () => void;
}

/** Brings to this device a vault from a computer paired over the local network. */
export const LanImportModal: React.FC<LanImportModalProps> = ({
  vaults,
  activeVaultId,
  onClose,
  onVaultsChanged,
  onOpenAccounts,
}) => {
  const { t } = useI18n();
  const [peers, setPeers] = useState<LanPeerInfo[] | null>(null);

  useEffect(() => {
    api
      .lanGetStatus()
      .then((status) => setPeers(status.peers))
      .catch(() => setPeers([]));
  }, []);

  return (
    <ModalShell
      title={t("Trazer de um computador pareado", "Bring from a paired computer")}
      icon={<Wifi className="w-5 h-5" />}
      onClose={onClose}
    >
      <p className="text-[#57534e] leading-relaxed">
        {t(
          "Pela rede local, sem passar pela internet. O computador precisa estar com o A Note aberto, na mesma rede.",
          "Over the local network, without going through the internet. The computer must have A Note open, on the same network."
        )}
      </p>
      {peers === null && <p className="text-[#78716c]">{t("Carregando...", "Loading...")}</p>}
      {peers?.length === 0 && (
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5">
          <p className="text-[#57534e]">
            {t(
              "Este aparelho ainda não foi pareado com nenhum computador. Pareie primeiro em Contas e aparelhos > Rede local.",
              "This device has not been paired with any computer yet. Pair first under Accounts & devices > Local network."
            )}
          </p>
          <button type="button" onClick={onOpenAccounts} className={PLAIN_BUTTON}>
            <Users className="w-3.5 h-3.5" />
            {t("Abrir Contas e aparelhos", "Open Accounts & devices")}
          </button>
        </div>
      )}
      {peers?.map((peer) => (
        <div key={peer.id} className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2">
          <p className="flex items-center gap-2 font-bold text-[#292524]">
            <Monitor className="w-4 h-4 text-[#57534e]" />
            {peer.name}
          </p>
          <LanPeerVaults
            peer={peer}
            vaults={vaults}
            activeVaultId={activeVaultId ?? undefined}
            onVaultsChanged={onVaultsChanged}
            startOpen
          />
        </div>
      ))}
    </ModalShell>
  );
};
