import React, { useEffect, useState } from "react";
import {
  FileKey2,
  Fingerprint,
  KeyRound,
  Lock,
  Plus,
  ShieldCheck,
  Trash2,
  Usb,
} from "lucide-react";
import { api, pickOpenFileDialog, pickSaveFileDialog } from "../api";
import type {
  AppSettings,
  AuthCapabilities,
  KeySlotInfo,
  KeySlotKind,
  VaultSummary,
} from "../types";

interface SecurityKeysTabProps {
  draft: AppSettings;
  setDraft: React.Dispatch<React.SetStateAction<AppSettings>>;
  activeVault: VaultSummary | null;
  onEncryptionEnabled: (vaultName: string, recoveryKey: string) => void;
  onVaultsChanged: () => void;
}

const SLOT_BADGE: Record<KeySlotKind, { label: string; color: string }> = {
  password: { label: "Senha Mestra", color: "bg-amber-100 text-amber-900 border-amber-300" },
  recoveryKey: { label: "Recuperação", color: "bg-stone-100 text-stone-700 border-stone-300" },
  keyfile: { label: "Arquivo-Chave", color: "bg-sky-100 text-sky-900 border-sky-300" },
  windowsHello: {
    label: "Windows Hello",
    color: "bg-emerald-100 text-emerald-900 border-emerald-300",
  },
  fido2Hmac: { label: "FIDO2 / YubiKey", color: "bg-violet-100 text-violet-900 border-violet-300" },
};

export const SecurityKeysTab: React.FC<SecurityKeysTabProps> = ({
  draft,
  setDraft,
  activeVault,
  onEncryptionEnabled,
  onVaultsChanged,
}) => {
  // Password change / enable encryption
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [secMsg, setSecMsg] = useState<string | null>(null);
  const [secErr, setSecErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Key slots state
  const [slots, setSlots] = useState<KeySlotInfo[]>([]);
  const [caps, setCaps] = useState<AuthCapabilities | null>(null);
  const [slotMsg, setSlotMsg] = useState<string | null>(null);
  const [slotErr, setSlotErr] = useState<string | null>(null);
  const [slotBusy, setSlotBusy] = useState<string | null>(null);

  // Keyfile enrollment form
  const [keyfilePath, setKeyfilePath] = useState("");
  const [keyfileLabel, setKeyfileLabel] = useState("");
  const [keyfile2fa, setKeyfile2fa] = useState(false);
  const [keyfilePwd, setKeyfilePwd] = useState("");

  // Hardware labels
  const [fidoLabel, setFidoLabel] = useState("YubiKey / Chave FIDO2");

  const reloadSlots = async () => {
    if (!activeVault || !activeVault.encrypted) {
      setSlots([]);
      return;
    }
    try {
      const list = await api.listVaultKeySlots(activeVault.id);
      setSlots(list);
    } catch {
      setSlots(activeVault.keySlots ?? []);
    }
  };

  useEffect(() => {
    void reloadSlots();
    api
      .getAuthCapabilities()
      .then(setCaps)
      .catch(() => {});
  }, [activeVault?.id, activeVault?.encrypted, activeVault?.unlocked]);

  const handlePasswordAction = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeVault) return;
    setSecErr(null);
    setSecMsg(null);
    if (newPassword.length < 4) {
      setSecErr("A senha deve ter pelo menos 4 caracteres.");
      return;
    }
    if (newPassword !== confirmPassword) {
      setSecErr("As senhas não conferem.");
      return;
    }
    setBusy(true);
    try {
      if (activeVault.encrypted) {
        await api.changeVaultPassword(activeVault.id, newPassword);
        setSecMsg("Senha-mestra atualizada com sucesso (notas e anexos mantidos sem re-cifrar!).");
      } else {
        const recKey = await api.enableVaultEncryption(activeVault.id, newPassword);
        onEncryptionEnabled(activeVault.name, recKey);
      }
      setNewPassword("");
      setConfirmPassword("");
      onVaultsChanged();
      await reloadSlots();
    } catch (err) {
      setSecErr(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleGenerateKeyfile = async () => {
    setSlotErr(null);
    setSlotMsg(null);
    const defaultName = `${activeVault?.name.replace(/[^a-zA-Z0-9_-]/g, "_") || "anote"}_chave.skey`;
    const dest = await pickSaveFileDialog("Salvar novo Arquivo-Chave (.skey)", defaultName, [
      { name: "Arquivo-Chave Anote e Note", extensions: ["skey"] },
    ]);
    if (!dest) return;
    try {
      const savedPath = await api.generateKeyfile(dest);
      setKeyfilePath(savedPath);
      if (!keyfileLabel.trim()) {
        setKeyfileLabel("Chave .skey gerada");
      }
      setSlotMsg(
        `Arquivo-chave gerado em: ${savedPath}. Agora clique em "Vincular Arquivo-Chave" abaixo.`
      );
    } catch (err) {
      setSlotErr(String(err));
    }
  };

  const handlePickExistingKeyfile = async () => {
    const picked = await pickOpenFileDialog("Escolher Arquivo-Chave (.skey ou qualquer arquivo)");
    if (picked) {
      setKeyfilePath(picked);
    }
  };

  const handleAddKeyfileSlot = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeVault) return;
    setSlotErr(null);
    setSlotMsg(null);
    if (!keyfilePath.trim()) {
      setSlotErr("Gere um novo .skey ou selecione um arquivo-chave primeiro.");
      return;
    }
    if (keyfile2fa && keyfilePwd.length < 4) {
      setSlotErr("Para o modo 2FA (Arquivo-Chave + Senha), digite uma senha com pelo menos 4 caracteres.");
      return;
    }
    setSlotBusy("keyfile");
    try {
      const info = await api.addKeyfileSlot({
        vaultId: activeVault.id,
        keyfilePath: keyfilePath.trim(),
        label: keyfileLabel.trim() || "Arquivo-Chave",
        passwordFor2fa: keyfile2fa ? keyfilePwd : null,
      });
      setSlotMsg(
        `Key Slot "${info.label}" vinculado ao cofre! Guarde seu arquivo-chave em local seguro.`
      );
      setKeyfilePath("");
      setKeyfileLabel("");
      setKeyfilePwd("");
      setKeyfile2fa(false);
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleEnrollWindowsHello = async () => {
    if (!activeVault) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy("hello");
    try {
      const info = await api.enrollWindowsHelloSlot(activeVault.id, null);
      setSlotMsg(
        `Windows Hello ativado ("${info.label}")! Da próxima vez você poderá destravar com PIN ou biometria.`
      );
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleEnrollFido2 = async () => {
    if (!activeVault) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy("fido2");
    try {
      const info = await api.enrollFido2Slot(activeVault.id, fidoLabel.trim() || null);
      setSlotMsg(
        `Chave FIDO2 / YubiKey vinculada ("${info.label}") usando hmac-secret 100% offline!`
      );
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleRemoveSlot = async (slot: KeySlotInfo) => {
    if (!activeVault) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy(slot.id);
    try {
      await api.removeVaultKeySlot(activeVault.id, slot.id);
      setSlotMsg(`Método de desbloqueio "${slot.label}" removido do cofre.`);
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  return (
    <div className="space-y-5">
      {/* Auto-lock */}
      <section className="space-y-2.5">
        <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
          <ShieldCheck className="w-4 h-4 text-amber-700" />
          Proteção Automática
        </h3>
        <div className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2]">
          <div>
            <div className="text-xs font-semibold">Bloqueio automático por inatividade</div>
            <div className="text-[11px] text-[#78716c]">
              Tranca cofres cifrados, limpa chaves da RAM e oculta Post-its após minutos sem uso
            </div>
          </div>
          <select
            value={draft.autoLockMinutes}
            onChange={(e) => setDraft({ ...draft, autoLockMinutes: Number(e.target.value) })}
            className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs bg-[#faf7f2]"
          >
            <option value={0}>Nunca</option>
            <option value={5}>5 min</option>
            <option value={15}>15 min</option>
            <option value={30}>30 min</option>
            <option value={60}>60 min</option>
          </select>
        </div>
      </section>

      {/* Master password / enable encryption */}
      {activeVault && activeVault.unlocked && (
        <section className="space-y-3 pt-2 border-t border-[#e5dfd3]">
          <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
            <Lock className="w-4 h-4 text-amber-700" />
            {activeVault.encrypted
              ? `Trocar Senha-Mestra — ${activeVault.name}`
              : `Ativar Criptografia — ${activeVault.name}`}
          </h3>
          <form
            onSubmit={handlePasswordAction}
            className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3"
          >
            <p className="text-xs text-[#57534e]">
              {activeVault.encrypted
                ? "Atualiza apenas o Key Slot de senha sem precisar re-cifrar notas ou anexos."
                : "Criptografa este cofre com Argon2id + XChaCha20-Poly1305 e gera sua Chave de Recuperação."}
            </p>
            <div className="grid grid-cols-2 gap-2">
              <input
                type="password"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                placeholder="Nova senha-mestra"
                className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
              />
              <input
                type="password"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                placeholder="Confirmar senha"
                className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
              />
            </div>
            {secErr && <p className="text-xs text-rose-600">{secErr}</p>}
            {secMsg && <p className="text-xs text-emerald-700 font-medium">{secMsg}</p>}
            <button
              type="submit"
              disabled={busy}
              className="px-3.5 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold disabled:opacity-50"
            >
              {busy
                ? "Processando..."
                : activeVault.encrypted
                ? "Atualizar Senha-Mestra"
                : "Ativar Criptografia Agora"}
            </button>
          </form>
        </section>
      )}

      {/* Advanced Key Slots Manager */}
      {activeVault && activeVault.encrypted && activeVault.unlocked && (
        <section className="space-y-3 pt-2 border-t border-[#e5dfd3]">
          <div className="flex items-center justify-between">
            <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
              <KeyRound className="w-4 h-4 text-amber-700" />
              Chaves de Acesso (Key Slots) — {activeVault.name}
            </h3>
            <span className="text-[11px] text-[#78716c]">{slots.length} ativo(s)</span>
          </div>

          <p className="text-xs text-[#57534e]">
            Cada Key Slot protege a mesma chave interna (DEK) de forma independente — adicionar ou
            revogar métodos não precisa re-cifrar nenhuma nota ou anexo.
          </p>

          {slotErr && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {slotErr}
            </div>
          )}
          {slotMsg && (
            <div className="p-2.5 rounded-lg bg-emerald-50 border border-emerald-200 text-xs text-emerald-800">
              {slotMsg}
            </div>
          )}

          {/* Active Key Slots List */}
          <div className="space-y-1.5">
            {slots.map((slot) => {
              const badge = SLOT_BADGE[slot.kind];
              const canRemove = slots.length > 1;
              return (
                <div
                  key={slot.id}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs"
                >
                  <div className="min-w-0 flex items-center gap-2 flex-wrap">
                    <span
                      className={`px-2 py-0.5 rounded-full border text-[10px] font-bold ${badge.color}`}
                    >
                      {badge.label}
                    </span>
                    <span className="font-semibold truncate">{slot.label}</span>
                    {slot.requiresPassword && (
                      <span className="px-1.5 py-0.5 rounded bg-amber-100 text-amber-900 text-[10px] font-semibold">
                        + Senha (2FA)
                      </span>
                    )}
                    <span className="text-[10px] text-[#78716c]">
                      {new Date(slot.createdAt).toLocaleDateString("pt-BR")}
                    </span>
                  </div>
                  <button
                    type="button"
                    disabled={!canRemove || slotBusy !== null}
                    onClick={() => void handleRemoveSlot(slot)}
                    title={
                      canRemove
                        ? "Revogar esta chave de desbloqueio"
                        : "Não é possível remover o último método de desbloqueio"
                    }
                    className="p-1.5 rounded hover:bg-rose-50 text-rose-600 disabled:opacity-30 shrink-0"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              );
            })}
          </div>

          {/* 1. Keyfile enrollment */}
          <form
            onSubmit={handleAddKeyfileSlot}
            className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 text-xs font-bold text-sky-900">
                <FileKey2 className="w-4 h-4 text-sky-600" />
                Arquivo-Chave (Keyfile)
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void handleGenerateKeyfile()}
                  className="px-2.5 py-1 rounded-md bg-sky-100 hover:bg-sky-200 text-sky-900 text-[11px] font-bold inline-flex items-center gap-1"
                >
                  <Plus className="w-3 h-3" />
                  Gerar .skey
                </button>
                <button
                  type="button"
                  onClick={() => void handlePickExistingKeyfile()}
                  className="px-2.5 py-1 rounded-md border border-[#d6cfc2] hover:bg-stone-50 text-[11px] font-medium"
                >
                  Escolher arquivo
                </button>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <input
                type="text"
                value={keyfilePath}
                onChange={(e) => setKeyfilePath(e.target.value)}
                placeholder="Caminho do arquivo-chave (.skey ou qualquer arquivo)"
                className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-[11px] font-mono"
              />
              <input
                type="text"
                value={keyfileLabel}
                onChange={(e) => setKeyfileLabel(e.target.value)}
                placeholder="Apelido (ex: Pendrive Reserva)"
                className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs"
              />
            </div>

            <label className="flex items-center gap-2 text-xs text-[#44403c] cursor-pointer">
              <input
                type="checkbox"
                checked={keyfile2fa}
                onChange={(e) => setKeyfile2fa(e.target.checked)}
                className="accent-sky-600"
              />
              <span>Combinar com senha-mestra (exige o arquivo + senha ao destravar — 2FA)</span>
            </label>

            {keyfile2fa && (
              <input
                type="password"
                value={keyfilePwd}
                onChange={(e) => setKeyfilePwd(e.target.value)}
                placeholder="Senha combinada com este arquivo-chave..."
                className="w-full px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs"
              />
            )}

            <button
              type="submit"
              disabled={slotBusy !== null || !keyfilePath.trim()}
              className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-700 text-white text-xs font-bold disabled:opacity-45"
            >
              {slotBusy === "keyfile" ? "Vinculando..." : "Vincular Arquivo-Chave"}
            </button>
          </form>

          {/* 2. Windows Hello + 3. FIDO2 / YubiKey */}
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            {/* Windows Hello */}
            <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] flex flex-col justify-between gap-3">
              <div className="space-y-1">
                <div className="flex items-center gap-1.5 text-xs font-bold text-emerald-900">
                  <Fingerprint className="w-4 h-4 text-emerald-600" />
                  Windows Hello (PIN / Biometria)
                </div>
                <p className="text-[11px] text-[#57534e]">
                  Desbloqueio rápido neste computador ({caps?.deviceName ?? "Windows"}) com proteção
                  nativa DPAPI + verificação do Windows Hello.
                </p>
                {caps && !caps.windowsHelloAvailable && (
                  <p className="text-[11px] text-amber-700 font-medium">
                    Windows Hello não detectado. Ative PIN ou biometria nas Configurações do Windows.
                  </p>
                )}
              </div>
              <button
                type="button"
                disabled={slotBusy !== null || (caps !== null && !caps.windowsHelloAvailable)}
                onClick={() => void handleEnrollWindowsHello()}
                className="w-full py-1.5 px-3 rounded-lg bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-bold disabled:opacity-45"
              >
                {slotBusy === "hello"
                  ? "Aguardando Windows Hello..."
                  : "Ativar Windows Hello neste PC"}
              </button>
            </div>

            {/* FIDO2 / YubiKey */}
            <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] flex flex-col justify-between gap-2.5">
              <div className="space-y-1.5">
                <div className="flex items-center gap-1.5 text-xs font-bold text-violet-900">
                  <Usb className="w-4 h-4 text-violet-600" />
                  Chave Física FIDO2 / YubiKey
                </div>
                <p className="text-[11px] text-[#57534e]">
                  Usa extensão <code>hmac-secret</code> nativa do Windows (100% offline, sem precisar
                  de administrador).
                </p>
                <input
                  type="text"
                  value={fidoLabel}
                  onChange={(e) => setFidoLabel(e.target.value)}
                  placeholder="Nome da chave (ex: YubiKey 5C)"
                  className="w-full px-2.5 py-1 rounded-md border border-[#d6cfc2] text-xs"
                />
                {caps && !caps.fido2Available && (
                  <p className="text-[11px] text-amber-700 font-medium">
                    API WebAuthn hmac-secret não detectada nesta versão do Windows.
                  </p>
                )}
              </div>
              <button
                type="button"
                disabled={slotBusy !== null || (caps !== null && !caps.fido2Available)}
                onClick={() => void handleEnrollFido2()}
                className="w-full py-1.5 px-3 rounded-lg bg-violet-600 hover:bg-violet-700 text-white text-xs font-bold disabled:opacity-45"
              >
                {slotBusy === "fido2"
                  ? "Toque sua chave FIDO2..."
                  : "Cadastrar YubiKey / FIDO2"}
              </button>
            </div>
          </div>
        </section>
      )}
    </div>
  );
};
