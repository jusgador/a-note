import React, { useCallback, useEffect, useRef, useState } from "react";
import { FolderPlus, RefreshCw } from "lucide-react";
import { api } from "../api";
import { CLOUD_PROVIDERS, PROVIDER_LABELS } from "../cloud";
import { localVaultIn } from "../cloudAccounts";
import { useI18n } from "../i18n";
import type {
  CloudAccountStatus,
  CloudFolderInfo,
  CloudProvider,
  CloudSyncConfig,
  VaultSummary,
} from "../types";
import { MessageText } from "./CloudMessages";

type FolderList =
  | { state: "loading" }
  | { state: "ready"; folders: CloudFolderInfo[] }
  | { state: "error"; error: string };

interface CloudFolderPickerProps {
  /** "link": where the open vault is kept. "import": a vault to bring to this device. */
  mode: "link" | "import";
  accounts: CloudAccountStatus[];
  initialProvider: CloudProvider;
  currentLink: CloudSyncConfig | null;
  /** The vaults of this device: on import, the ones already here are not offered again. */
  vaults?: VaultSummary[];
  suggestedName: string;
  /** Something is running: nothing here can be changed until it ends. */
  busy: boolean;
  connecting: CloudProvider | null;
  onConnect: (provider: CloudProvider) => void;
  /** `confirmed`: the folder was just created after `confirmCreate` said yes. */
  onPick: (folder: CloudFolderInfo, confirmed?: boolean) => void;
  /** Asked before a new folder is created; nothing is created in the cloud unless it says yes. */
  confirmCreate?: (provider: CloudProvider, name: string) => Promise<boolean>;
  onCancel: () => void;
}

export const CloudFolderPicker: React.FC<CloudFolderPickerProps> = ({
  mode,
  accounts,
  initialProvider,
  currentLink,
  vaults = [],
  suggestedName,
  busy,
  connecting,
  onConnect,
  onPick,
  confirmCreate,
  onCancel,
}) => {
  const { t } = useI18n();
  const [provider, setProvider] = useState<CloudProvider>(initialProvider);
  const [answer, setAnswer] = useState<{ from: CloudProvider; list: FolderList } | null>(null);
  const [newName, setNewName] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);

  // Answers can arrive out of order. Only the latest request may fill the list: an older one can
  // belong to the other provider.
  const latestRequest = useRef(0);
  const load = useCallback(async (from: CloudProvider) => {
    const request = ++latestRequest.current;
    const show = (next: FolderList) => {
      if (request === latestRequest.current) setAnswer({ from, list: next });
    };
    show({ state: "loading" });
    try {
      show({ state: "ready", folders: await api.cloudListFolders(from) });
    } catch (err) {
      show({ state: "error", error: String(err) });
    }
  }, []);

  const connected = Boolean(accounts.find((a) => a.provider === provider)?.connected);
  useEffect(() => {
    setCreateError(null);
    if (connected) void load(provider);
    return () => {
      latestRequest.current += 1;
    };
  }, [provider, connected, load]);

  const list: FolderList = answer?.from === provider ? answer.list : { state: "loading" };
  const locked = busy || creating;
  const label = PROVIDER_LABELS[provider];

  const handleCreate = async () => {
    const name = newName.trim() || suggestedName;
    setCreateError(null);
    // Asked first, so that saying no leaves no empty folder behind in the cloud
    if (confirmCreate && !(await confirmCreate(provider, name))) return;
    setCreating(true);
    try {
      const created = await api.cloudCreateFolder(provider, name);
      setNewName("");
      void load(provider);
      onPick(created, Boolean(confirmCreate));
    } catch (err) {
      setCreateError(String(err));
    } finally {
      setCreating(false);
    }
  };

  const folders =
    list.state === "ready"
      ? list.folders.filter((f) => mode === "link" || f.hasVaultFile)
      : [];

  return (
    <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3 text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="font-bold text-[#292524]">
          {mode === "link"
            ? t("Em qual nuvem guardar este cofre?", "Which cloud should keep this vault?")
            : t("De qual nuvem trazer um cofre?", "Which cloud should a vault come from?")}
        </span>
        <button
          type="button"
          disabled={locked}
          onClick={onCancel}
          className="text-[11px] font-semibold text-[#57534e] hover:underline disabled:opacity-45"
        >
          {t("Fechar", "Close")}
        </button>
      </div>

      <div className="flex flex-wrap gap-2" role="radiogroup">
        {CLOUD_PROVIDERS.map((p) => (
          <button
            key={p}
            type="button"
            role="radio"
            aria-checked={p === provider}
            disabled={locked}
            onClick={() => setProvider(p)}
            className={`px-3 py-1.5 rounded-lg border font-semibold disabled:opacity-45 ${
              p === provider
                ? "bg-amber-100 border-amber-500 text-[#422006]"
                : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
            }`}
          >
            {PROVIDER_LABELS[p]}
          </button>
        ))}
      </div>

      {!connected ? (
        <div className="space-y-2">
          <p className="text-[#57534e]">
            {t(
              `Primeiro conecte a sua conta do ${label}.`,
              `First connect your ${label} account.`
            )}
          </p>
          <button
            type="button"
            disabled={locked}
            onClick={() => onConnect(provider)}
            className="px-3 py-1.5 rounded-md bg-[#422006] hover:bg-[#291403] text-[#fef08a] font-bold disabled:opacity-45"
          >
            {connecting === provider
              ? t("Aguardando login...", "Waiting for login...")
              : t(`Conectar ${label}`, `Connect ${label}`)}
          </button>
        </div>
      ) : (
        <>
          <div className="flex items-center justify-between gap-2">
            <span className="text-[#57534e]">
              {t(`Pastas no ${label}, dentro de `, `Folders on ${label}, inside `)}
              <code>A Note</code>
            </span>
            <button
              type="button"
              disabled={locked || list.state === "loading"}
              onClick={() => void load(provider)}
              className="text-[11px] font-semibold text-[#57534e] hover:text-[#292524] inline-flex items-center gap-1 disabled:opacity-45"
            >
              <RefreshCw className={`w-3 h-3 ${list.state === "loading" ? "animate-spin" : ""}`} />
              {t("Atualizar", "Refresh")}
            </button>
          </div>

          {list.state === "loading" && (
            <p className="text-[#78716c]">{t("Carregando pastas...", "Loading folders...")}</p>
          )}
          {list.state === "error" && (
            <div role="alert" className="p-2.5 rounded-md bg-rose-50 border border-rose-200 text-rose-800">
              <MessageText text={list.error} />
            </div>
          )}
          {list.state === "ready" && folders.length === 0 && (
            <p className="text-[#78716c]">
              {mode === "link"
                ? t(
                    "Ainda não há nenhuma pasta aqui. Crie uma abaixo.",
                    "There are no folders here yet. Create one below."
                  )
                : t(
                    `Nenhum cofre encontrado no ${label}.`,
                    `No vaults found on ${label}.`
                  )}
            </p>
          )}
          {folders.length > 0 && (
            <ul className="space-y-1.5 max-h-44 overflow-y-auto">
              {folders.map((folder) => {
                const inUse =
                  mode === "link" &&
                  currentLink?.provider === folder.provider &&
                  currentLink.remoteFolderId === folder.id;
                const alreadyHere = mode === "import" ? localVaultIn(folder, vaults) : null;
                return (
                  <li
                    key={`${folder.provider}:${folder.id}`}
                    className="flex items-center justify-between gap-2 px-2.5 py-2 rounded-md bg-[#faf7f2] border border-[#e5dfd3]"
                  >
                    <span className="min-w-0 flex items-center gap-2">
                      <span className="font-semibold truncate">{folder.name}</span>
                      {mode === "link" && (
                        <span
                          className={`px-1.5 py-0.5 rounded text-[10px] font-semibold shrink-0 ${
                            folder.hasVaultFile
                              ? "bg-emerald-100 text-emerald-800"
                              : "bg-stone-100 text-stone-600"
                          }`}
                        >
                          {folder.hasVaultFile
                            ? t("já tem um cofre", "already has a vault")
                            : t("sem cofre", "no vault")}
                        </span>
                      )}
                    </span>
                    {inUse ? (
                      <span className="text-[11px] text-[#57534e] shrink-0">
                        {t("Pasta atual", "Current folder")}
                      </span>
                    ) : alreadyHere ? (
                      <span className="text-[11px] text-emerald-700 font-semibold shrink-0">
                        {t(
                          `Já está aqui: "${alreadyHere.name}"`,
                          `Already here: "${alreadyHere.name}"`
                        )}
                      </span>
                    ) : (
                      <button
                        type="button"
                        disabled={locked}
                        onClick={() => onPick(folder)}
                        className="px-2.5 py-1 rounded bg-amber-200 hover:bg-amber-300 text-[#422006] text-[11px] font-bold shrink-0 disabled:opacity-45"
                      >
                        {mode === "link"
                          ? t("Usar esta pasta", "Use this folder")
                          : t("Trazer este cofre", "Bring this vault")}
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          )}

          {mode === "link" && (
            <div className="space-y-1.5">
              <div className="flex gap-2">
                <input
                  type="text"
                  value={newName}
                  disabled={locked}
                  onChange={(e) => setNewName(e.target.value)}
                  aria-label={t("Nome da nova pasta", "New folder name")}
                  placeholder={t(
                    `Nome da nova pasta (ex.: ${suggestedName})`,
                    `New folder name (e.g. ${suggestedName})`
                  )}
                  className="flex-1 min-w-0 px-2.5 py-1.5 rounded-md border border-[#d6cfc2]"
                />
                <button
                  type="button"
                  disabled={locked}
                  onClick={() => void handleCreate()}
                  className="px-3 py-1.5 rounded-md bg-white border border-[#d6cfc2] hover:bg-amber-50 text-[#422006] font-bold inline-flex items-center gap-1 shrink-0 disabled:opacity-45"
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  {creating ? t("Criando...", "Creating...") : t("Criar e usar", "Create and use")}
                </button>
              </div>
              {createError && (
                <div role="alert" className="p-2.5 rounded-md bg-rose-50 border border-rose-200 text-rose-800">
                  <MessageText text={createError} />
                </div>
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
};
