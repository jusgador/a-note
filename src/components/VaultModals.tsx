import React, { useState } from "react";
import {
  AlertTriangle,
  Archive,
  Check,
  Cloud,
  Copy,
  FileKey2,
  Fingerprint,
  FolderOpen,
  HardDrive,
  HardDriveDownload,
  KeyRound,
  Lock,
  LockOpen,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Usb,
  X,
} from "lucide-react";
import { api, pickFolderDialog, pickOpenFileDialog } from "../api";
import type {
  BackupImportReport,
  BackupManifest,
  CreateVaultResponse,
  RemoveVaultReport,
  VaultSummary,
} from "../types";

interface CreateVaultModalProps {
  defaultDir: string;
  onClose: () => void;
  onCreated: (res: CreateVaultResponse) => void;
}

export const CreateVaultModal: React.FC<CreateVaultModalProps> = ({
  defaultDir,
  onClose,
  onCreated,
}) => {
  const [name, setName] = useState("Pessoal");
  const [folderPath, setFolderPath] = useState("");
  const [encrypted, setEncrypted] = useState(true);
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePickFolder = async () => {
    const picked = await pickFolderDialog("Escolher pasta para o novo cofre (Local, Drive ou OneDrive)");
    if (picked) setFolderPath(picked);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!name.trim()) {
      setError("Informe um nome para o cofre.");
      return;
    }
    if (encrypted) {
      if (password.length < 4) {
        setError("A senha-mestra deve ter pelo menos 4 caracteres.");
        return;
      }
      if (password !== confirm) {
        setError("As senhas não conferem.");
        return;
      }
    }

    setBusy(true);
    try {
      const res = await api.createVault({
        name: name.trim(),
        folderPath: folderPath.trim() || null,
        encrypted,
        password: encrypted ? password : null,
      });
      onCreated(res);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-md rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <ShieldCheck className="w-5 h-5" />
            <span>Novo Cofre</span>
          </div>
          <button
            onClick={onClose}
            className="p-1 rounded-md hover:bg-black/10 text-[#422006]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 space-y-4">
          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Nome do Cofre
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Ex.: Pessoal, Trabalho, Projetos..."
              className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
              autoFocus
            />
          </div>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Pasta do Cofre (Local, Google Drive Desktop ou OneDrive)
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={folderPath}
                onChange={(e) => setFolderPath(e.target.value)}
                placeholder={`${defaultDir}\\${name.trim() || "MeuCofre"}`}
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono focus:outline-none focus:ring-2 focus:ring-amber-400"
              />
              <button
                type="button"
                onClick={handlePickFolder}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
              >
                <FolderOpen className="w-4 h-4 text-amber-700" />
                Pasta
              </button>
            </div>
            <p className="text-[11px] text-[#78716c] mt-1">
              Deixe em branco para salvar automaticamente em Documentos\Anote e Note.
            </p>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              onClick={() => setEncrypted(true)}
              className={`p-3 rounded-lg border text-left transition ${
                encrypted
                  ? "bg-amber-100/80 border-amber-500 text-[#422006]"
                  : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
              }`}
            >
              <div className="flex items-center gap-1.5 font-semibold text-xs">
                <Lock className="w-3.5 h-3.5" />
                Criptografado
              </div>
              <p className="text-[11px] opacity-80 mt-0.5">
                XChaCha20 + Argon2id + Recovery Key
              </p>
            </button>
            <button
              type="button"
              onClick={() => setEncrypted(false)}
              className={`p-3 rounded-lg border text-left transition ${
                !encrypted
                  ? "bg-amber-100/80 border-amber-500 text-[#422006]"
                  : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
              }`}
            >
              <div className="flex items-center gap-1.5 font-semibold text-xs">
                <LockOpen className="w-3.5 h-3.5" />
                Aberto (sem senha)
              </div>
              <p className="text-[11px] opacity-80 mt-0.5">
                Abre direto; você pode cifrar depois
              </p>
            </button>
          </div>

          {encrypted && (
            <div className="space-y-3 pt-1">
              <div>
                <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                  Senha-Mestra
                </label>
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Digite uma senha forte..."
                  className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
                />
              </div>
              <div>
                <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                  Confirmar Senha-Mestra
                </label>
                <input
                  type="password"
                  value={confirm}
                  onChange={(e) => setConfirm(e.target.value)}
                  placeholder="Repita a senha..."
                  className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
                />
              </div>
            </div>
          )}

          {error && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {error}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200/70"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={busy}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] shadow-sm disabled:opacity-50"
            >
              {busy ? "Criando cofre..." : "Criar Cofre"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};

interface RecoveryKeyModalProps {
  vaultName: string;
  recoveryKey: string;
  onConfirm: () => void;
}

export const RecoveryKeyModal: React.FC<RecoveryKeyModalProps> = ({
  vaultName,
  recoveryKey,
  onConfirm,
}) => {
  const [copied, setCopied] = useState(false);
  const [savedCheck, setSavedCheck] = useState(false);

  const handleCopy = async () => {
    await navigator.clipboard.writeText(recoveryKey);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-lg rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden">
        <div className="flex items-center gap-2 px-5 py-3.5 bg-amber-200 border-b border-amber-400/50 text-[#422006] font-bold">
          <ShieldAlert className="w-5 h-5" />
          <span>Guarde sua Chave de Recuperação — {vaultName}</span>
        </div>

        <div className="p-5 space-y-4">
          <p className="text-sm text-[#44403c] leading-relaxed">
            Como o <strong>Anote e Note</strong> usa criptografia <em>zero-knowledge</em>, se você
            esquecer sua senha-mestra, <strong>apenas esta chave</strong> pode recuperar suas notas e
            anexos. Ela não será exibida novamente.
          </p>

          <div className="p-4 rounded-lg bg-[#fffbeb] border-2 border-dashed border-amber-400 flex items-center justify-between gap-3">
            <code className="text-sm font-mono font-bold tracking-wider text-[#422006] select-all break-all">
              {recoveryKey}
            </code>
            <button
              onClick={handleCopy}
              className="px-3 py-1.5 rounded-md bg-amber-400 hover:bg-amber-500 text-[#422006] text-xs font-bold flex items-center gap-1.5 shrink-0"
            >
              {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
              {copied ? "Copiado!" : "Copiar"}
            </button>
          </div>

          <label className="flex items-start gap-2.5 text-xs text-[#44403c] cursor-pointer">
            <input
              type="checkbox"
              checked={savedCheck}
              onChange={(e) => setSavedCheck(e.target.checked)}
              className="mt-0.5 accent-amber-600"
            />
            <span>
              Já anotei ou guardei esta chave de recuperação em um local seguro (gerenciador de
              senhas, papel ou pendrive).
            </span>
          </label>

          <div className="flex justify-end pt-1">
            <button
              onClick={onConfirm}
              disabled={!savedCheck}
              className="px-5 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-40"
            >
              Continuar para o Cofre
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};

interface OpenExistingVaultModalProps {
  onClose: () => void;
  onOpened: (summary: VaultSummary) => void;
}

export const OpenExistingVaultModal: React.FC<OpenExistingVaultModalProps> = ({
  onClose,
  onOpened,
}) => {
  const [name, setName] = useState("");
  const [folderPath, setFolderPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePick = async () => {
    const picked = await pickFolderDialog("Selecione a pasta que contém vault.snote");
    if (picked) {
      setFolderPath(picked);
      if (!name.trim()) {
        const parts = picked.split(/[/\\]/).filter(Boolean);
        if (parts.length > 0) setName(parts[parts.length - 1]);
      }
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!folderPath.trim()) {
      setError("Escolha a pasta onde está o arquivo vault.snote.");
      return;
    }
    setBusy(true);
    try {
      const summary = await api.openExistingVault(name.trim(), folderPath.trim());
      onOpened(summary);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/45 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-md rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <FolderOpen className="w-5 h-5" />
            <span>Abrir Cofre Existente</span>
          </div>
          <button
            onClick={onClose}
            className="p-1 rounded-md hover:bg-black/10 text-[#422006]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 space-y-4">
          <p className="text-xs text-[#57534e]">
            Aponte para uma pasta local (ou sincronizada pelo Google Drive / OneDrive) que já
            contenha um arquivo <code>vault.snote</code>.
          </p>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Pasta do Cofre
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={folderPath}
                onChange={(e) => setFolderPath(e.target.value)}
                placeholder="C:\Users\...\OneDrive\MeuCofre"
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono focus:outline-none focus:ring-2 focus:ring-amber-400"
              />
              <button
                type="button"
                onClick={handlePick}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5"
              >
                <FolderOpen className="w-4 h-4 text-amber-700" />
                Procurar
              </button>
            </div>
          </div>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Apelido no App
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Ex.: Cofre OneDrive"
              className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
            />
          </div>

          {error && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {error}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200/70"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={busy}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006]"
            >
              {busy ? "Abrindo..." : "Adicionar Cofre"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};

interface UnlockVaultViewProps {
  vault: VaultSummary;
  isModern: boolean;
  onUnlocked: (summary: VaultSummary) => void;
}

export const UnlockVaultView: React.FC<UnlockVaultViewProps> = ({
  vault,
  isModern,
  onUnlocked,
}) => {
  const [secret, setSecret] = useState("");
  const [keyfilePath, setKeyfilePath] = useState<string | null>(null);
  const [busyMode, setBusyMode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const hasKeyfile = vault.keySlotKinds.includes("keyfile");
  const hasWindowsHello = vault.keySlotKinds.includes("windowsHello");
  const hasFido2 = vault.keySlotKinds.includes("fido2Hmac");
  const has2faKeyfile = (vault.keySlots ?? []).some(
    (s) => s.kind === "keyfile" && s.requiresPassword
  );

  const handleUnlockPasswordOrKeyfile = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusyMode("password");
    try {
      let updated: VaultSummary;
      if (vault.encrypted && keyfilePath) {
        updated = await api.unlockVaultWithKeyfile(
          vault.id,
          keyfilePath,
          secret.trim() ? secret : null
        );
      } else {
        updated = await api.unlockVault(vault.id, vault.encrypted ? secret : null);
      }
      setSecret("");
      setKeyfilePath(null);
      onUnlocked(updated);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyMode(null);
    }
  };

  const handlePickKeyfile = async () => {
    setError(null);
    const picked = await pickOpenFileDialog("Selecionar Arquivo-Chave (.skey ou arquivo vinculado)");
    if (picked) {
      setKeyfilePath(picked);
    }
  };

  const handleUnlockWindowsHello = async () => {
    setError(null);
    setBusyMode("hello");
    try {
      const updated = await api.unlockVaultWithWindowsHello(vault.id);
      onUnlocked(updated);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyMode(null);
    }
  };

  const handleUnlockFido2 = async () => {
    setError(null);
    setBusyMode("fido2");
    try {
      const updated = await api.unlockVaultWithFido2(vault.id, null);
      onUnlocked(updated);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyMode(null);
    }
  };

  const busy = busyMode !== null;
  const keyfileBasename = keyfilePath
    ? keyfilePath.split(/[/\\]/).filter(Boolean).pop() ?? keyfilePath
    : null;

  return (
    <div className="flex-1 flex items-center justify-center p-6">
      <div
        className={`w-full max-w-md rounded-xl p-6 shadow-postit border postit-fold ${
          isModern
            ? "bg-white/10 backdrop-blur-xl border-white/15 text-slate-100"
            : "bg-[#fef08a] border-[#eab308]/70 text-[#422006]"
        }`}
      >
        <div className="flex items-center gap-3 mb-4">
          <div
            className={`w-11 h-11 rounded-lg flex items-center justify-center ${
              isModern ? "bg-cyan-500/20 text-cyan-300" : "bg-[#eab308]/35 text-[#422006]"
            }`}
          >
            <Lock className="w-6 h-6" />
          </div>
          <div className="min-w-0">
            <h2 className="text-lg font-bold truncate">{vault.name}</h2>
            <p className="text-xs opacity-75 truncate font-mono" title={vault.path}>
              {vault.path}
            </p>
          </div>
        </div>

        {!vault.existsOnDisk ? (
          <div className="p-3 rounded-lg bg-rose-500/15 border border-rose-500/30 text-xs">
            Arquivo <code>vault.snote</code> não encontrado nessa pasta. Verifique se o Drive /
            OneDrive terminou de sincronizar.
          </div>
        ) : (
          <form onSubmit={handleUnlockPasswordOrKeyfile} className="space-y-3.5">
            {vault.encrypted ? (
              <>
                <div>
                  <label className="block text-xs font-semibold mb-1 opacity-85">
                    {keyfilePath
                      ? has2faKeyfile
                        ? "Senha-Mestra (obrigatória se o Arquivo-Chave for 2FA)"
                        : "Senha-Mestra (opcional se o Arquivo-Chave for independente)"
                      : "Senha-Mestra ou Chave de Recuperação (ANOTE-...)"}
                  </label>
                  <input
                    type="password"
                    value={secret}
                    onChange={(e) => setSecret(e.target.value)}
                    placeholder={
                      keyfilePath
                        ? "Digite a senha combinada (ou deixe vazio se for chave única)..."
                        : "Digite sua senha para destravar..."
                    }
                    className={`w-full px-3 py-2.5 rounded-lg text-sm focus:outline-none focus:ring-2 ${
                      isModern
                        ? "bg-slate-900/60 border border-white/15 text-white focus:ring-cyan-400"
                        : "bg-white/90 border border-[#ca8a04]/40 text-[#292524] focus:ring-amber-600"
                    }`}
                    autoFocus
                  />
                </div>

                {/* Keyfile picker when vault has a Keyfile slot */}
                {hasKeyfile && (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handlePickKeyfile()}
                      className={`flex-1 px-3 py-2 rounded-lg text-xs font-semibold flex items-center justify-center gap-1.5 border transition ${
                        keyfilePath
                          ? isModern
                            ? "bg-sky-500/25 border-sky-400/50 text-sky-100"
                            : "bg-sky-100 border-sky-400 text-sky-950"
                          : isModern
                          ? "bg-white/5 border-white/15 hover:bg-white/10"
                          : "bg-white/75 border-[#ca8a04]/40 hover:bg-white"
                      }`}
                    >
                      <FileKey2 className="w-3.5 h-3.5 shrink-0" />
                      <span className="truncate">
                        {keyfileBasename ? `Chave: ${keyfileBasename}` : "Usar Arquivo-Chave (.skey)"}
                      </span>
                    </button>
                    {keyfilePath && (
                      <button
                        type="button"
                        onClick={() => setKeyfilePath(null)}
                        title="Remover arquivo-chave selecionado"
                        className="p-2 rounded-lg bg-black/10 hover:bg-black/20"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                )}

                {/* Active Key Slots summary badges */}
                <div className="flex flex-wrap gap-1.5 text-[11px] opacity-85">
                  <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                    <KeyRound className="w-3 h-3" /> Senha + Recovery Key
                  </span>
                  {hasKeyfile && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                      <FileKey2 className="w-3 h-3" /> Keyfile
                    </span>
                  )}
                  {hasWindowsHello && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                      <Fingerprint className="w-3 h-3" /> Windows Hello
                    </span>
                  )}
                  {hasFido2 && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                      <Usb className="w-3 h-3" /> FIDO2 / YubiKey
                    </span>
                  )}
                </div>
              </>
            ) : (
              <p className="text-xs opacity-85">Este cofre está configurado sem senha.</p>
            )}

            {error && (
              <div className="p-2.5 rounded-lg bg-rose-600/15 border border-rose-600/30 text-xs font-medium text-rose-900 dark:text-rose-200">
                {error}
              </div>
            )}

            <button
              type="submit"
              disabled={busy || (vault.encrypted && !secret.trim() && !keyfilePath)}
              className={`w-full py-2.5 rounded-lg text-xs font-bold transition shadow-sm disabled:opacity-50 ${
                isModern
                  ? "bg-gradient-to-r from-cyan-500 to-indigo-500 text-white"
                  : "bg-[#422006] hover:bg-[#291403] text-[#fef08a]"
              }`}
            >
              {busyMode === "password"
                ? "Derivando chave (Argon2id)..."
                : keyfilePath
                ? "Destravar com Arquivo-Chave"
                : "Destravar Cofre"}
            </button>

            {/* Quick 1-click hardware / biometric unlock buttons */}
            {vault.encrypted && (hasWindowsHello || hasFido2) && (
              <div className="pt-2 border-t border-current/15 grid grid-cols-1 gap-2">
                {hasWindowsHello && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleUnlockWindowsHello()}
                    className={`w-full py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 border transition disabled:opacity-50 ${
                      isModern
                        ? "bg-emerald-500/20 hover:bg-emerald-500/30 border-emerald-400/40 text-emerald-100"
                        : "bg-emerald-700 hover:bg-emerald-800 border-emerald-900/20 text-white"
                    }`}
                  >
                    <Fingerprint className="w-4 h-4" />
                    {busyMode === "hello"
                      ? "Aguardando Windows Hello..."
                      : "Desbloquear com Windows Hello"}
                  </button>
                )}

                {hasFido2 && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleUnlockFido2()}
                    className={`w-full py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 border transition disabled:opacity-50 ${
                      isModern
                        ? "bg-violet-500/20 hover:bg-violet-500/30 border-violet-400/40 text-violet-100"
                        : "bg-violet-700 hover:bg-violet-800 border-violet-900/20 text-white"
                    }`}
                  >
                    <Usb className="w-4 h-4" />
                    {busyMode === "fido2"
                      ? "Toque sua chave FIDO2 / YubiKey..."
                      : "Desbloquear com FIDO2 / YubiKey"}
                  </button>
                )}
              </div>
            )}
          </form>
        )}
      </div>
    </div>
  );
};

interface ImportBackupModalProps {
  defaultDir: string;
  onClose: () => void;
  onRestored: (report: BackupImportReport) => void;
}

export const ImportBackupModal: React.FC<ImportBackupModalProps> = ({
  defaultDir,
  onClose,
  onRestored,
}) => {
  const [backupPath, setBackupPath] = useState("");
  const [manifest, setManifest] = useState<BackupManifest | null>(null);
  const [customName, setCustomName] = useState("");
  const [targetFolder, setTargetFolder] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePickBackup = async () => {
    setError(null);
    const picked = await pickOpenFileDialog("Selecionar arquivo de backup (.sbackup)", [
      { name: "Backup Anote e Note (.sbackup)", extensions: ["sbackup"] },
    ]);
    if (!picked) return;
    setBackupPath(picked);
    try {
      const m = await api.inspectVaultBackup(picked);
      setManifest(m);
      setCustomName(m.vaultName);
    } catch (err) {
      setManifest(null);
      setError(String(err));
    }
  };

  const handlePickFolder = async () => {
    const picked = await pickFolderDialog("Escolher pasta vazia de destino para restaurar o cofre");
    if (picked) setTargetFolder(picked);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!backupPath.trim()) {
      setError("Selecione um arquivo .sbackup primeiro.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const report = await api.importVaultBackup({
        backupPath: backupPath.trim(),
        targetFolder: targetFolder.trim() || null,
        customName: customName.trim() || null,
      });
      onRestored(report);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-md rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <Archive className="w-5 h-5" />
            <span>Restaurar Backup (.sbackup)</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md hover:bg-black/10 text-[#422006]">
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 space-y-4">
          <p className="text-xs text-[#57534e]">
            Valida a integridade SHA-256 do backup e restaura <code>vault.snote</code> + todos os
            anexos cifrados em uma pasta local.
          </p>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Arquivo de Backup (.sbackup)
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={backupPath}
                readOnly
                placeholder="Selecione um arquivo .sbackup..."
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono"
              />
              <button
                type="button"
                onClick={() => void handlePickBackup()}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
              >
                <HardDriveDownload className="w-4 h-4 text-amber-700" />
                Escolher
              </button>
            </div>
          </div>

          {manifest && (
            <div className="p-3 rounded-lg bg-emerald-50 border border-emerald-200 text-xs space-y-1 text-emerald-950">
              <div className="font-bold flex items-center justify-between">
                <span>Cofre: {manifest.vaultName}</span>
                <span className="px-2 py-0.5 rounded-full bg-white border border-emerald-300 text-[10px]">
                  {manifest.encrypted ? "Criptografado" : "Aberto"}
                </span>
              </div>
              <div className="text-[11px] opacity-85">
                {manifest.blobHashes.length} anexo(s) · Criado em{" "}
                {new Date(manifest.createdAt).toLocaleString("pt-BR")}
              </div>
            </div>
          )}

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Nome do Cofre Restaurado
            </label>
            <input
              type="text"
              value={customName}
              onChange={(e) => setCustomName(e.target.value)}
              placeholder="Nome exibido no aplicativo..."
              className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm"
            />
          </div>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              Pasta de Destino (opcional)
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={targetFolder}
                onChange={(e) => setTargetFolder(e.target.value)}
                placeholder={`${defaultDir}\\${customName.trim() || "Restaurado"}`}
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono"
              />
              <button
                type="button"
                onClick={() => void handlePickFolder()}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
              >
                <FolderOpen className="w-4 h-4 text-amber-700" />
                Pasta
              </button>
            </div>
          </div>

          {error && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {error}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200/70"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={busy || !backupPath}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-50"
            >
              {busy ? "Restaurando..." : "Restaurar Cofre"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};

interface DeleteVaultModalProps {
  vault: VaultSummary;
  onClose: () => void;
  onDeleted: (report: RemoveVaultReport) => void;
}

export const DeleteVaultModal: React.FC<DeleteVaultModalProps> = ({
  vault,
  onClose,
  onDeleted,
}) => {
  const [deleteLocal, setDeleteLocal] = useState(false);
  const [deleteCloud, setDeleteCloud] = useState(false);
  const [confirmName, setConfirmName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const hasCloud = Boolean(vault.cloudSync);
  const cloudProviderLabel =
    vault.cloudSync?.provider === "googleDrive" ? "Google Drive" : "OneDrive";
  const isDestructive = deleteLocal || deleteCloud;
  const confirmOk = !isDestructive || confirmName.trim() === vault.name.trim();

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!confirmOk || busy) return;
    setError(null);
    setBusy(true);
    try {
      const report = await api.removeVault({
        vaultId: vault.id,
        deleteLocalFiles: deleteLocal && vault.existsOnDisk,
        deleteCloudFiles: deleteCloud && hasCloud,
      });
      onDeleted(report);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-lg rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 bg-rose-100 border-b border-rose-300/70">
          <div className="flex items-center gap-2 font-bold text-rose-950">
            <Trash2 className="w-5 h-5 text-rose-700" />
            <span>Remover / Excluir Cofre</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="p-1 rounded-md hover:bg-black/10 text-rose-950 disabled:opacity-40"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 space-y-4">
          <div className="p-3 rounded-lg bg-white border border-[#d6cfc2] space-y-1">
            <div className="flex items-center gap-2 text-sm font-bold text-[#292524]">
              {vault.encrypted ? (
                <Lock className="w-4 h-4 text-amber-600 shrink-0" />
              ) : (
                <LockOpen className="w-4 h-4 text-emerald-600 shrink-0" />
              )}
              <span className="truncate">{vault.name}</span>
            </div>
            <div className="text-[11px] font-mono text-[#78716c] break-all">
              Pasta local: {vault.path}
            </div>
            {vault.cloudSync && (
              <div className="text-[11px] text-sky-800 flex items-center gap-1.5 pt-0.5">
                <Cloud className="w-3.5 h-3.5 shrink-0" />
                <span>
                  Vinculado ao {cloudProviderLabel} · Pasta:{" "}
                  <strong>Anote e Note/{vault.cloudSync.remoteFolderName}</strong>
                </span>
              </div>
            )}
          </div>

          <p className="text-xs text-[#57534e] leading-relaxed">
            Por padrão, esta ação apenas <strong>remove o cofre da lista</strong> do aplicativo e
            fecha seus Post-its flutuantes. Seus arquivos permanecem intactos e podem ser reabertos
            depois em <em>Abrir Cofre Existente</em>.
          </p>

          <div className="space-y-2.5">
            <div className="text-[11px] font-bold uppercase tracking-wider text-[#57534e]">
              Opções extras de exclusão permanente
            </div>

            {/* Option 1: Local disk files */}
            <label
              className={`flex items-start gap-3 p-3 rounded-lg border transition ${
                !vault.existsOnDisk
                  ? "bg-stone-100/70 border-[#d6cfc2] opacity-60 cursor-not-allowed"
                  : deleteLocal
                  ? "bg-rose-50 border-rose-300 cursor-pointer"
                  : "bg-white border-[#d6cfc2] hover:bg-stone-50 cursor-pointer"
              }`}
            >
              <input
                type="checkbox"
                checked={deleteLocal}
                disabled={!vault.existsOnDisk || busy}
                onChange={(e) => setDeleteLocal(e.target.checked)}
                className="mt-0.5 accent-rose-600"
              />
              <div className="space-y-0.5 text-xs">
                <div className="font-semibold text-[#292524] flex items-center gap-1.5">
                  <HardDrive className="w-3.5 h-3.5 text-rose-600 shrink-0" />
                  Excluir arquivos do cofre em disco
                </div>
                <p className="text-[11px] text-[#78716c] leading-relaxed">
                  {vault.existsOnDisk
                    ? "Apaga permanentemente vault.snote e os anexos (blobs/*.sblob) da pasta local. A pasta só é removida se ficar vazia (outros arquivos pessoais não são tocados)."
                    : "Nenhum arquivo vault.snote encontrado nesta pasta local no momento."}
                </p>
              </div>
            </label>

            {/* Option 2: Cloud files */}
            <label
              className={`flex items-start gap-3 p-3 rounded-lg border transition ${
                !hasCloud
                  ? "bg-stone-100/70 border-[#d6cfc2] opacity-60 cursor-not-allowed"
                  : deleteCloud
                  ? "bg-rose-50 border-rose-300 cursor-pointer"
                  : "bg-white border-[#d6cfc2] hover:bg-stone-50 cursor-pointer"
              }`}
            >
              <input
                type="checkbox"
                checked={deleteCloud}
                disabled={!hasCloud || busy}
                onChange={(e) => setDeleteCloud(e.target.checked)}
                className="mt-0.5 accent-rose-600"
              />
              <div className="space-y-0.5 text-xs">
                <div className="font-semibold text-[#292524] flex items-center gap-1.5">
                  <Cloud className="w-3.5 h-3.5 text-rose-600 shrink-0" />
                  {hasCloud
                    ? `Excluir arquivos do cofre na nuvem (${cloudProviderLabel})`
                    : "Excluir arquivos do cofre na nuvem"}
                </div>
                <p className="text-[11px] text-[#78716c] leading-relaxed">
                  {hasCloud
                    ? `Apaga vault.snote e blobs/*.sblob na pasta "${vault.cloudSync!.remoteFolderName}" do ${cloudProviderLabel} (e remove a pasta remota se ficar vazia). Requer internet e conta conectada.`
                    : "Este cofre não está vinculado ao Google Drive nem ao OneDrive."}
                </p>
              </div>
            </label>
          </div>

          {isDestructive && (
            <div className="p-3 rounded-lg bg-rose-50 border border-rose-300 space-y-2.5">
              <div className="flex items-start gap-2 text-xs text-rose-800">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-600" />
                <span>
                  <strong>Atenção:</strong> a exclusão de arquivos{" "}
                  {deleteLocal && deleteCloud
                    ? "em disco e na nuvem"
                    : deleteLocal
                    ? "em disco"
                    : "na nuvem"}{" "}
                  não pode ser desfeita pelo aplicativo. Digite o nome do cofre{" "}
                  <strong>{vault.name}</strong> para confirmar:
                </span>
              </div>
              <input
                type="text"
                value={confirmName}
                onChange={(e) => setConfirmName(e.target.value)}
                disabled={busy}
                placeholder={`Digite "${vault.name}" para confirmar...`}
                className="w-full px-3 py-2 rounded-lg bg-white border border-rose-300 text-xs focus:outline-none focus:ring-2 focus:ring-rose-400"
                autoFocus
              />
            </div>
          )}

          {error && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {error}
            </div>
          )}

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="px-4 py-2 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200/70 disabled:opacity-40"
            >
              Cancelar
            </button>
            <button
              type="submit"
              disabled={busy || !confirmOk}
              className={`px-4 py-2 rounded-lg text-xs font-bold shadow-sm disabled:opacity-40 flex items-center gap-1.5 ${
                isDestructive
                  ? "bg-rose-600 hover:bg-rose-700 text-white"
                  : "bg-[#eab308] hover:bg-[#ca8a04] text-[#422006]"
              }`}
            >
              <Trash2 className="w-3.5 h-3.5" />
              {busy
                ? deleteCloud
                  ? "Excluindo na nuvem..."
                  : "Excluindo..."
                : isDestructive
                ? "Excluir Permanentemente"
                : "Remover da Lista"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
