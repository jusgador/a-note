import React, { useEffect, useState } from "react";
import {
  FileKey2,
  Fingerprint,
  KeyRound,
  Lock,
  Pencil,
  Plus,
  ShieldCheck,
  Trash2,
  Usb,
} from "lucide-react";
import { api, pickOpenFileDialog, pickSaveFileDialog } from "../api";
import { useI18n } from "../i18n";
import { confirmDialog } from "../dialogs";
import { isContentUri, pickedFileLabel, usePickedFileLabel } from "../pickedFile";
import { PasswordStrengthMeter } from "./PasswordStrengthMeter";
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
  isMobile?: boolean;
  onEncryptionEnabled: (vaultName: string, recoveryKey: string) => void;
  onVaultsChanged: () => void;
}

const SLOT_BADGE: Record<KeySlotKind, { pt: string; en: string; color: string }> = {
  password: {
    pt: "Senha Mestra",
    en: "Master Password",
    color: "bg-amber-100 text-amber-900 border-amber-300",
  },
  recoveryKey: {
    pt: "Recuperação",
    en: "Recovery",
    color: "bg-stone-100 text-stone-700 border-stone-300",
  },
  keyfile: {
    pt: "Arquivo-Chave",
    en: "Keyfile",
    color: "bg-sky-100 text-sky-900 border-sky-300",
  },
  windowsHello: {
    pt: "Biometria / Hello",
    en: "Biometrics / Hello",
    color: "bg-emerald-100 text-emerald-900 border-emerald-300",
  },
  fido2Hmac: {
    pt: "FIDO2 / YubiKey",
    en: "FIDO2 / YubiKey",
    color: "bg-violet-100 text-violet-900 border-violet-300",
  },
};

export const SecurityKeysTab: React.FC<SecurityKeysTabProps> = ({
  draft,
  setDraft,
  activeVault,
  isMobile = false,
  onEncryptionEnabled,
  onVaultsChanged,
}) => {
  const { t, locale, colorLabel } = useI18n();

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
  const keyfilePathLabel = usePickedFileLabel(keyfilePath);
  const [keyfileLabel, setKeyfileLabel] = useState("");
  const [keyfile2fa, setKeyfile2fa] = useState(false);
  const [fidoRequirePin, setFidoRequirePin] = useState(true);
  const [keyfilePwd, setKeyfilePwd] = useState("");

  // Hardware labels
  const [fidoLabel, setFidoLabel] = useState("");
  const [helloLabel, setHelloLabel] = useState("");
  /** The unlock method whose name is being edited in the list. */
  const [renaming, setRenaming] = useState<{ id: string; value: string } | null>(null);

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
      setSecErr(
        t(
          "A senha deve ter pelo menos 4 caracteres.",
          "Password must be at least 4 characters long."
        )
      );
      return;
    }
    if (newPassword !== confirmPassword) {
      setSecErr(t("As senhas não conferem.", "Passwords do not match."));
      return;
    }
    setBusy(true);
    try {
      if (activeVault.encrypted) {
        await api.changeVaultPassword(activeVault.id, newPassword);
        setSecMsg(
          t(
            "Senha-mestra atualizada com sucesso (notas e anexos mantidos sem re-cifrar!).",
            "Master password updated successfully (notes and attachments kept without re-encrypting!)."
          )
        );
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
    const defaultName = `${activeVault?.name.replace(/[^a-zA-Z0-9_-]/g, "_") || "anote"}_${t("chave", "key")}.skey`;
    const dest = await pickSaveFileDialog(
      t("Salvar novo Arquivo-Chave (.skey)", "Save new Keyfile (.skey)"),
      defaultName,
      [{ name: t("Arquivo-Chave A Note", "A Note Keyfile"), extensions: ["skey"] }]
    );
    if (!dest) return;
    try {
      const savedPath = await api.generateKeyfile(dest);
      const savedLabel = await pickedFileLabel(savedPath);
      setKeyfilePath(savedPath);
      if (!keyfileLabel.trim()) {
        setKeyfileLabel(t("Chave .skey gerada", "Generated .skey key"));
      }
      setSlotMsg(
        t(
          `Arquivo-chave gerado em: ${savedLabel}. Agora clique em "Vincular Arquivo-Chave" abaixo.`,
          `Keyfile generated at: ${savedLabel}. Now click "Link Keyfile" below.`
        )
      );
    } catch (err) {
      setSlotErr(String(err));
    }
  };

  const handlePickExistingKeyfile = async () => {
    const picked = await pickOpenFileDialog(
      t(
        "Escolher Arquivo-Chave (.skey ou qualquer arquivo)",
        "Choose Keyfile (.skey or any file)"
      )
    );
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
      setSlotErr(
        t(
          "Gere um novo .skey ou selecione um arquivo-chave primeiro.",
          "Generate a new .skey or select a keyfile first."
        )
      );
      return;
    }
    if (keyfile2fa && keyfilePwd.length < 4) {
      setSlotErr(
        t(
          "Para o modo 2FA (Arquivo-Chave + Senha), digite uma senha com pelo menos 4 caracteres.",
          "For 2FA mode (Keyfile + Password), enter a password with at least 4 characters."
        )
      );
      return;
    }
    setSlotBusy("keyfile");
    try {
      const info = await api.addKeyfileSlot({
        vaultId: activeVault.id,
        keyfilePath: keyfilePath.trim(),
        label: keyfileLabel.trim() || t("Arquivo-Chave", "Keyfile"),
        passwordFor2fa: keyfile2fa ? keyfilePwd : null,
      });
      setSlotMsg(
        t(
          `Key Slot "${info.label}" vinculado ao cofre! Guarde seu arquivo-chave em local seguro.`,
          `Key Slot "${info.label}" linked to the vault! Keep your keyfile in a safe place.`
        )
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
      const info = await api.enrollWindowsHelloSlot(activeVault.id, helloLabel.trim() || null);
      setHelloLabel("");
      setSlotMsg(
        isMobile
          ? t(
              `Biometria ativada ("${info.label}")! Da próxima vez você poderá destravar com sua impressão digital.`,
              `Biometrics enabled ("${info.label}")! Next time you can unlock with your fingerprint.`
            )
          : t(
              `Windows Hello ativado ("${info.label}")! Da próxima vez você poderá destravar com PIN ou biometria.`,
              `Windows Hello enabled ("${info.label}")! Next time you can unlock with PIN or biometrics.`
            )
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
      const info = await api.enrollFido2Slot(
        activeVault.id,
        fidoLabel.trim() || null,
        fidoRequirePin
      );
      setFidoLabel("");
      setSlotMsg(
        t(
          `Chave FIDO2 / YubiKey vinculada ("${info.label}") usando hmac-secret 100% offline!`,
          `FIDO2 / YubiKey linked ("${info.label}") using 100% offline hmac-secret!`
        )
      );
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleRenameSlot = async () => {
    if (!activeVault || !renaming) return;
    const { id, value } = renaming;
    setRenaming(null);
    if (!value.trim() || slots.find((s) => s.id === id)?.label === value.trim()) return;
    setSlotErr(null);
    setSlotMsg(null);
    try {
      await api.renameVaultKeySlot(activeVault.id, id, value);
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    }
  };

  const handleRemoveSlot = async (slot: KeySlotInfo) => {
    if (!activeVault) return;
    const confirmed = await confirmDialog(
      t,
      t(
        `Remover "${slot.label}" do cofre "${activeVault.name}"? Esse método deixa de abrir o cofre.`,
        `Remove "${slot.label}" from the vault "${activeVault.name}"? This method will no longer open the vault.`
      ),
      t("Remover", "Remove")
    );
    if (!confirmed) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy(slot.id);
    try {
      await api.removeVaultKeySlot(activeVault.id, slot.id);
      setSlotMsg(
        t(
          `Método de desbloqueio "${slot.label}" removido do cofre.`,
          `Unlock method "${slot.label}" removed from the vault.`
        )
      );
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
          {t("Proteção Automática", "Automatic Protection")}
        </h3>
        <div className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2]">
          <div>
            <div className="text-xs font-semibold">
              {t("Bloqueio automático por inatividade", "Auto-lock on inactivity")}
            </div>
            <div className="text-[11px] text-[#78716c]">
              {t(
                "Tranca cofres cifrados, limpa chaves da RAM e oculta Post-its após minutos sem uso",
                "Locks encrypted vaults, clears keys from RAM, and hides sticky notes after minutes of inactivity"
              )}
            </div>
          </div>
          <select
            value={draft.autoLockMinutes}
            onChange={(e) => setDraft({ ...draft, autoLockMinutes: Number(e.target.value) })}
            className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs bg-[#faf7f2]"
          >
            <option value={0}>{t("Nunca", "Never")}</option>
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
              ? t(
                  `Trocar Senha-Mestra — ${activeVault.name}`,
                  `Change Master Password — ${activeVault.name}`
                )
              : t(
                  `Ativar Criptografia — ${activeVault.name}`,
                  `Enable Encryption — ${activeVault.name}`
                )}
          </h3>
          <form
            onSubmit={handlePasswordAction}
            className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3"
          >
            <p className="text-xs text-[#57534e]">
              {activeVault.encrypted
                ? t(
                    "Atualiza apenas o Key Slot de senha sem precisar re-cifrar notas ou anexos.",
                    "Updates only the password Key Slot without needing to re-encrypt notes or attachments."
                  )
                : t(
                    "Criptografa este cofre com Argon2id + XChaCha20-Poly1305 e gera sua Chave de Recuperação.",
                    "Encrypts this vault with Argon2id + XChaCha20-Poly1305 and generates your Recovery Key."
                  )}
            </p>
            <div className="grid grid-cols-2 gap-2">
              <input
                type="password"
                value={newPassword}
                onChange={(e) => setNewPassword(e.target.value)}
                placeholder={t("Nova senha-mestra", "New master password")}
                className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
              />
              <input
                type="password"
                value={confirmPassword}
                onChange={(e) => setConfirmPassword(e.target.value)}
                placeholder={t("Confirmar senha", "Confirm password")}
                className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
              />
            </div>
            <PasswordStrengthMeter password={newPassword} />
            {secErr && <p className="text-xs text-rose-600">{secErr}</p>}
            {secMsg && <p className="text-xs text-emerald-700 font-medium">{secMsg}</p>}
            <button
              type="submit"
              disabled={busy}
              className="px-3.5 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold disabled:opacity-50"
            >
              {busy
                ? t("Processando...", "Processing...")
                : activeVault.encrypted
                ? t("Atualizar Senha-Mestra", "Update Master Password")
                : t("Ativar Criptografia Agora", "Enable Encryption Now")}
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
              {t("Chaves de Acesso (Key Slots)", "Access Keys (Key Slots)")} — {activeVault.name}
            </h3>
            <span className="text-[11px] text-[#78716c]">
              {t(`${slots.length} ativo(s)`, `${slots.length} active`)}
            </span>
          </div>

          <p className="text-xs text-[#57534e]">
            {t(
              "Cada Key Slot protege a mesma chave interna (DEK) de forma independente — adicionar ou revogar métodos não precisa re-cifrar nenhuma nota ou anexo.",
              "Each Key Slot independently protects the same internal key (DEK) — adding or revoking methods does not require re-encrypting any notes or attachments."
            )}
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
              // Same rule as `remove_key_slot`: the vault must keep a method that works outside
              // this device (Windows Hello and Android biometrics are tied to it)
              const leavesPortable = slots.some(
                (s) => s.id !== slot.id && s.kind !== "windowsHello"
              );
              const canRemove = slots.length > 1 && leavesPortable;
              return (
                <div
                  key={slot.id}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs"
                >
                  <div className="min-w-0 flex items-center gap-2 flex-wrap">
                    <span
                      className={`px-2 py-0.5 rounded-full border text-[10px] font-bold ${badge.color}`}
                    >
                      {t(badge.pt, badge.en)}
                    </span>
                    {renaming?.id === slot.id ? (
                      <input
                        type="text"
                        autoFocus
                        maxLength={60}
                        value={renaming.value}
                        onChange={(e) => setRenaming({ id: slot.id, value: e.target.value })}
                        onBlur={() => void handleRenameSlot()}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") void handleRenameSlot();
                          if (e.key === "Escape") setRenaming(null);
                        }}
                        aria-label={t("Nome do método de desbloqueio", "Unlock method name")}
                        className="px-1.5 py-0.5 rounded border border-[#d6cfc2] text-xs font-semibold min-w-0 w-full sm:w-44"
                      />
                    ) : (
                      <span className="font-semibold truncate">{slot.label}</span>
                    )}
                    {renaming?.id !== slot.id && (
                      <button
                        type="button"
                        disabled={slotBusy !== null}
                        onClick={() => setRenaming({ id: slot.id, value: slot.label })}
                        title={t("Renomear", "Rename")}
                        aria-label={t("Renomear", "Rename")}
                        className="p-2 -m-1.5 sm:p-0.5 sm:m-0 rounded text-[#a8a29e] hover:text-[#44403c] hover:bg-stone-100 disabled:opacity-40"
                      >
                        <Pencil className="w-3 h-3" />
                      </button>
                    )}
                    {slot.requiresPassword && (
                      <span className="px-1.5 py-0.5 rounded bg-amber-100 text-amber-900 text-[10px] font-semibold">
                        {t("+ Senha (2FA)", "+ Password (2FA)")}
                      </span>
                    )}
                    {slot.kind === "fido2Hmac" && slot.fido2RequiresPin !== null && (
                      <span className="px-1.5 py-0.5 rounded bg-violet-100 text-violet-900 text-[10px] font-semibold">
                        {slot.fido2RequiresPin
                          ? t("+ PIN", "+ PIN")
                          : t("PIN não exigido", "PIN not required")}
                      </span>
                    )}
                    <span className="text-[10px] text-[#78716c]">
                      {new Date(slot.createdAt).toLocaleDateString(locale)}
                    </span>
                  </div>
                  <button
                    type="button"
                    disabled={!canRemove || slotBusy !== null}
                    onClick={() => void handleRemoveSlot(slot)}
                    title={
                      canRemove
                        ? t("Revogar esta chave de desbloqueio", "Revoke this unlock key")
                        : slots.length <= 1
                        ? t(
                            "Não é possível remover o último método de desbloqueio",
                            "Cannot remove the last unlock method"
                          )
                        : t(
                            "É o último método que funciona fora deste aparelho: cadastre outro antes",
                            "It is the last method that works outside this device: add another first"
                          )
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
                {t("Arquivo-Chave (Keyfile)", "Keyfile")}
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void handleGenerateKeyfile()}
                  className="px-2.5 py-1 rounded-md bg-sky-100 hover:bg-sky-200 text-sky-900 text-[11px] font-bold inline-flex items-center gap-1"
                >
                  <Plus className="w-3 h-3" />
                  {t("Gerar .skey", "Generate .skey")}
                </button>
                <button
                  type="button"
                  onClick={() => void handlePickExistingKeyfile()}
                  className="px-2.5 py-1 rounded-md border border-[#d6cfc2] hover:bg-stone-50 text-[11px] font-medium"
                >
                  {t("Escolher arquivo", "Choose file")}
                </button>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <input
                type="text"
                value={isContentUri(keyfilePath) ? keyfilePathLabel : keyfilePath}
                readOnly={isContentUri(keyfilePath)}
                onChange={(e) => setKeyfilePath(e.target.value)}
                placeholder={t(
                  "Caminho do arquivo-chave (.skey ou qualquer arquivo)",
                  "Keyfile path (.skey or any file)"
                )}
                className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-[11px] font-mono"
              />
              <input
                type="text"
                value={keyfileLabel}
                onChange={(e) => setKeyfileLabel(e.target.value)}
                placeholder={t("Apelido (ex: Pendrive Reserva)", "Label (e.g. Backup USB Drive)")}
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
              <span>
                {t(
                  "Combinar com senha-mestra (exige o arquivo + senha ao destravar — 2FA)",
                  "Combine with master password (requires file + password to unlock — 2FA)"
                )}
              </span>
            </label>

            {keyfile2fa && (
              <input
                type="password"
                value={keyfilePwd}
                onChange={(e) => setKeyfilePwd(e.target.value)}
                placeholder={t(
                  "Senha combinada com este arquivo-chave...",
                  "Password combined with this keyfile..."
                )}
                className="w-full px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs"
              />
            )}

            <button
              type="submit"
              disabled={slotBusy !== null || !keyfilePath.trim()}
              className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-700 text-white text-xs font-bold disabled:opacity-45"
            >
              {slotBusy === "keyfile"
                ? t("Vinculando...", "Linking...")
                : t("Vincular Arquivo-Chave", "Link Keyfile")}
            </button>
          </form>

          {/* 2. Platform Biometrics (Windows Hello / Android Keystore) + 3. FIDO2 / YubiKey */}
          <div className={`grid grid-cols-1 ${isMobile ? "" : "sm:grid-cols-2"} gap-3`}>
            {/* Windows Hello / Android Biometrics */}
            <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] flex flex-col justify-between gap-3">
              <div className="space-y-1">
                <div className="flex items-center gap-1.5 text-xs font-bold text-emerald-900">
                  <Fingerprint className="w-4 h-4 text-emerald-600" />
                  {isMobile
                    ? t("Biometria (Android Keystore)", "Biometrics (Android Keystore)")
                    : t("Windows Hello (PIN / Biometria)", "Windows Hello (PIN / Biometrics)")}
                </div>
                <p className="text-[11px] text-[#57534e]">
                  {isMobile
                    ? t(
                        `Desbloqueio rápido neste aparelho (${caps?.deviceName ?? "Android"}) com chave AES-256-GCM protegida por hardware no Android Keystore.`,
                        `Quick unlock on this device (${caps?.deviceName ?? "Android"}) with hardware-backed AES-256-GCM key in Android Keystore.`
                      )
                    : t(
                        `Desbloqueio rápido neste computador (${caps?.deviceName ?? "Windows"}) com proteção nativa DPAPI + verificação do Windows Hello.`,
                        `Quick unlock on this computer (${caps?.deviceName ?? "Windows"}) with native DPAPI protection + Windows Hello verification.`
                      )}
                </p>
                <input
                  type="text"
                  value={helloLabel}
                  onChange={(e) => setHelloLabel(e.target.value)}
                  maxLength={60}
                  placeholder={
                    isMobile
                      ? t("Nome (ex: Meu celular)", "Name (e.g. My phone)")
                      : t("Nome (ex: PC de casa)", "Name (e.g. Home PC)")
                  }
                  className="w-full px-2.5 py-1 rounded-md border border-[#d6cfc2] text-xs"
                />
                {caps && !caps.windowsHelloAvailable && (
                  <p className="text-[11px] text-amber-700 font-medium">
                    {isMobile
                      ? t(
                          "Biometria forte (impressão digital) não detectada. Configure nas Configurações do Android.",
                          "Strong biometrics (fingerprint) not detected. Enable it in Android Settings."
                        )
                      : t(
                          "Windows Hello não detectado. Ative PIN ou biometria nas Configurações do Windows.",
                          "Windows Hello not detected. Enable PIN or biometrics in Windows Settings."
                        )}
                  </p>
                )}
              </div>
              <button
                type="button"
                disabled={slotBusy !== null || (caps !== null && !caps.windowsHelloAvailable)}
                onClick={() => void handleEnrollWindowsHello()}
                className="w-full py-2 sm:py-1.5 px-3 rounded-lg bg-emerald-600 hover:bg-emerald-700 text-white text-xs font-bold disabled:opacity-45"
              >
                {slotBusy === "hello"
                  ? isMobile
                    ? t("Aguardando Biometria...", "Waiting for Biometrics...")
                    : t("Aguardando Windows Hello...", "Waiting for Windows Hello...")
                  : isMobile
                  ? t("Ativar Biometria neste aparelho", "Enable Biometrics on this device")
                  : t("Ativar Windows Hello neste PC", "Enable Windows Hello on this PC")}
              </button>
            </div>

            {/* FIDO2 / YubiKey: webauthn.dll on Windows, CTAP2 over NFC/USB on Android */}
            {(!isMobile || caps?.fido2Available) && (
              <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] flex flex-col justify-between gap-2.5">
                <div className="space-y-1.5">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-violet-900">
                    <Usb className="w-4 h-4 text-violet-600" />
                    {t("Chave Física FIDO2 / YubiKey", "FIDO2 / YubiKey Hardware Key")}
                  </div>
                  {isMobile ? (
                    <p className="text-[11px] text-[#57534e]">
                      {t(
                        "Por NFC (encoste a chave atrás do celular) ou USB. Usa a extensão ",
                        "Over NFC (hold the key against the back of the phone) or USB. Uses the "
                      )}
                      <code>hmac-secret</code>
                      {t(
                        ", 100% offline. A mesma chave abre o cofre no Windows.",
                        " extension, 100% offline. The same key opens the vault on Windows."
                      )}
                    </p>
                  ) : (
                    <p className="text-[11px] text-[#57534e]">
                      {t("Usa extensão ", "Uses native Windows ")}
                      <code>hmac-secret</code>
                      {t(
                        " nativa do Windows (100% offline, sem precisar de administrador).",
                        " extension (100% offline, no administrator privileges required)."
                      )}
                    </p>
                  )}
                  <input
                    type="text"
                    value={fidoLabel}
                    onChange={(e) => setFidoLabel(e.target.value)}
                    maxLength={60}
                    placeholder={t("Nome da chave (ex: YubiKey 5C azul)", "Key name (e.g. blue YubiKey 5C)")}
                    className="w-full px-2.5 py-1 rounded-md border border-[#d6cfc2] text-xs"
                  />
                  <label className="flex items-start gap-2 text-[11px] text-[#44403c] cursor-pointer">
                    <input
                      type="checkbox"
                      className="mt-0.5"
                      checked={fidoRequirePin}
                      onChange={(e) => setFidoRequirePin(e.target.checked)}
                    />
                    <span>{t("Exigir o PIN da chave ao destravar", "Require the key's PIN to unlock")}</span>
                  </label>
                  <p className="text-[11px] text-[#78716c]">
                    {fidoRequirePin
                      ? isMobile
                        ? t(
                            "Quem pegar a chave ainda precisa do PIN. A chave precisa já ter um PIN (defina-o no Yubico Authenticator ou no Windows).",
                            "Whoever takes the key still needs the PIN. The key must already have a PIN (set it in Yubico Authenticator or on Windows)."
                          )
                        : t(
                            "Quem pegar a chave ainda precisa do PIN. Se ela não tiver um, o Windows pede para criar.",
                            "Whoever takes the key still needs the PIN. If it has none, Windows asks you to create one."
                          )
                      : isMobile
                      ? t(
                          "Só faz diferença em chave sem PIN: basta encostá-la, e quem tiver a chave e uma cópia do cofre consegue abri-lo. Se a chave tem PIN, ele é pedido de qualquer forma, como no Windows. Se você criar um PIN nela depois, este método pode parar de abrir o cofre: cadastre a chave de novo.",
                          "Only matters for a key with no PIN: holding it up is enough, and whoever has the key and a copy of the vault can open it. If the key has a PIN, it is asked anyway, as on Windows. If you set a PIN on it later, this method may stop opening the vault: register the key again."
                        )
                      : t(
                          "Só faz diferença em chave sem PIN: basta tocá-la, e quem tiver a chave e uma cópia do cofre consegue abri-lo. Se a chave tem PIN, o Windows pede o PIN de qualquer forma. Se você criar um PIN nela depois, este método pode parar de abrir o cofre: cadastre a chave de novo.",
                          "Only matters for a key with no PIN: touching it is enough, and whoever has the key and a copy of the vault can open it. If the key has a PIN, Windows asks for it anyway. If you set a PIN on it later, this method may stop opening the vault: register the key again."
                        )}
                  </p>
                  <p className="text-[11px] text-[#78716c]">
                    {isMobile
                      ? t(
                          "O cadastro tem duas etapas: uma cria a credencial e a outra obtém o segredo que abre o cofre. Por NFC, encoste a chave, afaste e encoste de novo; por USB, toque nela cada vez que piscar.",
                          "Registering takes two steps: one creates the credential and the other gets the secret that opens the vault. Over NFC, hold the key up, move it away and hold it up again; over USB, touch it each time it blinks."
                        )
                      : t(
                          "O Windows pede a chave duas vezes no cadastro: uma para criar a credencial e outra para obter o segredo que abre o cofre.",
                          "Windows asks for the key twice when registering: once to create the credential and once to get the secret that opens the vault."
                        )}
                  </p>
                  {caps && !caps.fido2Available && (
                    <p className="text-[11px] text-amber-700 font-medium">
                      {t(
                        "API WebAuthn hmac-secret não detectada nesta versão do Windows.",
                        "WebAuthn hmac-secret API not detected on this version of Windows."
                      )}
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
                    ? isMobile
                      ? t("Siga as instruções na tela...", "Follow the on-screen prompts...")
                      : t("Toque sua chave FIDO2...", "Touch your FIDO2 key...")
                    : t("Cadastrar YubiKey / FIDO2", "Register YubiKey / FIDO2")}
                </button>
              </div>
            )}
          </div>
        </section>
      )}
    </div>
  );
};
