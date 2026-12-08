import React, { useEffect, useState } from "react";
import {
  FileKey2,
  Fingerprint,
  KeyRound,
  Lock,
  Pencil,
  Plus,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Timer,
  Trash2,
  Usb,
} from "lucide-react";
import { api, pickOpenFileDialog, pickSaveFileDialog } from "../api";
import { useI18n } from "../i18n";
import { confirmDialog } from "../dialogs";
import { isContentUri, pickedFileLabel, usePickedFileLabel } from "../pickedFile";
import { PasswordStrengthMeter } from "./PasswordStrengthMeter";
import { DETAILS, DETAILS_SUMMARY, SECTION_TITLE } from "./settingsUi";
import type { AuthCapabilities, KeySlotInfo, KeySlotKind, VaultSummary } from "../types";

interface ProtectionTabProps {
  /** The open vault; `null` when there is none. A locked one shows only what is for all vaults. */
  vault: VaultSummary | null;
  isMobile?: boolean;
  autoLockMinutes: number;
  /** Applied at once, like everything else on this tab. */
  onAutoLockChange: (minutes: number) => void;
  /** The vault was encrypted: its Recovery Key must be shown, and with no password the user
   *  goes on to add the method used day to day. */
  onEncryptionEnabled: (vault: VaultSummary, recoveryKey: string, passwordless: boolean) => void;
  /** A new Recovery Key was made: it must be shown once. */
  onRecoveryKeyRegenerated: (vault: VaultSummary, recoveryKey: string) => void;
  /** The vault's key was replaced: `newVault` took its place and its Recovery Key must be
   *  shown once. With no password, the user goes on to add the method used day to day. */
  onVaultKeyReplaced: (
    newVault: VaultSummary,
    recoveryKey: string,
    info: { passwordless: boolean; oldVaultName: string }
  ) => void;
  onVaultsChanged: () => void;
}

const SLOT_BADGE: Record<KeySlotKind, { pt: string; en: string; color: string }> = {
  password: { pt: "Senha", en: "Password", color: "bg-amber-100 text-amber-900 border-amber-300" },
  recoveryKey: {
    pt: "Chave de recuperação",
    en: "Recovery key",
    color: "bg-stone-100 text-stone-700 border-stone-300",
  },
  keyfile: { pt: "Arquivo-chave", en: "Keyfile", color: "bg-sky-100 text-sky-900 border-sky-300" },
  windowsHello: {
    pt: "Windows Hello",
    en: "Windows Hello",
    color: "bg-emerald-100 text-emerald-900 border-emerald-300",
  },
  fido2Hmac: {
    pt: "Chave física",
    en: "Security key",
    color: "bg-violet-100 text-violet-900 border-violet-300",
  },
};

const CARD = "p-3.5 rounded-lg bg-white border border-[#d6cfc2]";

/** Settings > Vault > Protection: encryption and the ways to open the vault. */
export const ProtectionTab: React.FC<ProtectionTabProps> = ({
  vault,
  isMobile = false,
  autoLockMinutes,
  onAutoLockChange,
  onEncryptionEnabled,
  onRecoveryKeyRegenerated,
  onVaultKeyReplaced,
  onVaultsChanged,
}) => {
  const { t, locale } = useI18n();

  // Encryption and password
  const [encryptMode, setEncryptMode] = useState<"password" | "passwordless">("password");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [secMsg, setSecMsg] = useState<string | null>(null);
  const [secErr, setSecErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // Unlock methods
  const [slots, setSlots] = useState<KeySlotInfo[]>([]);
  const [caps, setCaps] = useState<AuthCapabilities | null>(null);
  const [slotMsg, setSlotMsg] = useState<string | null>(null);
  const [slotErr, setSlotErr] = useState<string | null>(null);
  const [slotBusy, setSlotBusy] = useState<string | null>(null);

  // Keyfile form
  const [keyfilePath, setKeyfilePath] = useState("");
  const keyfilePathLabel = usePickedFileLabel(keyfilePath);
  const [keyfileLabel, setKeyfileLabel] = useState("");
  const [keyfile2fa, setKeyfile2fa] = useState(false);
  const [fidoRequirePin, setFidoRequirePin] = useState(true);
  const [keyfilePwd, setKeyfilePwd] = useState("");

  // Names given to the methods
  const [fidoLabel, setFidoLabel] = useState("");
  const [helloLabel, setHelloLabel] = useState("");
  /** The unlock method whose name is being edited in the list. */
  const [renaming, setRenaming] = useState<{ id: string; value: string } | null>(null);

  const open = vault?.unlocked ? vault : null;
  const hasPassword = slots.some((s) => s.kind === "password");
  /** Keyfiles combined with a password of their own, which a new master password does not change. */
  const keyfilesWithPassword = slots.filter((s) => s.kind === "keyfile" && s.requiresPassword);
  const hasRecoveryKey = slots.some((s) => s.kind === "recoveryKey");

  const reloadSlots = async () => {
    if (!vault || !vault.encrypted) {
      setSlots([]);
      return;
    }
    try {
      setSlots(await api.listVaultKeySlots(vault.id));
    } catch {
      setSlots(vault.keySlots ?? []);
    }
  };

  useEffect(() => {
    void reloadSlots();
    setSecErr(null);
    setSecMsg(null);
    setSlotErr(null);
    setSlotMsg(null);
    api
      .getAuthCapabilities()
      .then(setCaps)
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vault?.id, vault?.encrypted, vault?.unlocked]);

  const slotName = (kind: KeySlotKind) =>
    kind === "windowsHello" && isMobile ? t("Biometria", "Biometrics") : t(SLOT_BADGE[kind].pt, SLOT_BADGE[kind].en);

  const checkNewPassword = () => {
    if (newPassword.length < 4) {
      setSecErr(t("A senha deve ter pelo menos 4 caracteres.", "Password must be at least 4 characters long."));
      return false;
    }
    if (newPassword !== confirmPassword) {
      setSecErr(t("As senhas não conferem.", "Passwords do not match."));
      return false;
    }
    return true;
  };

  const handleEncrypt = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!open) return;
    setSecErr(null);
    setSecMsg(null);
    const passwordless = encryptMode === "passwordless";
    if (!passwordless && !checkNewPassword()) return;
    setBusy(true);
    try {
      const recoveryKey = await api.enableVaultEncryption(open.id, passwordless ? null : newPassword);
      setNewPassword("");
      setConfirmPassword("");
      onVaultsChanged();
      onEncryptionEnabled(open, recoveryKey, passwordless);
    } catch (err) {
      setSecErr(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!open) return;
    setSecErr(null);
    setSecMsg(null);
    if (!checkNewPassword()) return;
    setBusy(true);
    try {
      await api.changeVaultPassword(open.id, newPassword);
      setSecMsg(
        hasPassword
          ? t("Senha-mestra trocada.", "Master password changed.")
          : t("Senha adicionada: agora ela também abre o cofre.", "Password added: it now opens the vault too.")
      );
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

  /** Replaces the key that locks the notes, which changing the password alone does not do:
   *  a new vault with a new key takes this one's place. */
  const handleReplaceKey = async (passwordless: boolean) => {
    if (!open) return;
    setSecErr(null);
    setSecMsg(null);
    if (!passwordless && !checkNewPassword()) return;
    const others = slots.some((s) => s.kind !== "password" && s.kind !== "recoveryKey");
    const confirmed = await confirmDialog(
      t,
      [
        passwordless
          ? t(`Trocar a chave do cofre "${open.name}"?`, `Replace the key of the vault "${open.name}"?`)
          : t(
              `Trocar a senha e a chave do cofre "${open.name}"?`,
              `Change the password and replace the key of the vault "${open.name}"?`
            ),
        "",
        passwordless
          ? t(
              "O A Note cria um cofre novo com as mesmas notas e anexos, que só abre com uma nova Chave de Recuperação.",
              "A Note creates a new vault with the same notes and attachments, which only opens with a new Recovery Key."
            )
          : t(
              "O A Note cria um cofre novo com as mesmas notas e anexos, que só abre com a senha nova e com uma nova Chave de Recuperação.",
              "A Note creates a new vault with the same notes and attachments, which only opens with the new password and a new Recovery Key."
            ),
        others
          ? t(
              "As outras formas de abrir (arquivo-chave, chave física, biometria) não passam para o cofre novo: cadastre-as de novo nele.",
              "The other ways to open (keyfile, security key, biometrics) do not go to the new vault: add them to it again."
            )
          : null,
        t(
          "A sincronização precisa ser ligada de novo no cofre novo, e os outros aparelhos precisam trazê-lo.",
          "Sync has to be turned on again in the new vault, and the other devices have to bring it."
        ),
        t(
          "Este cofre fica na lista, só para conferência, e não aceita mais alterações. Nada é apagado.",
          "This vault stays in the list, only to be checked, and takes no more changes. Nothing is deleted."
        ),
        "",
        t(
          "Antes de continuar, sincronize os outros aparelhos: o que estiver só neles não vai para o cofre novo.",
          "Before going on, sync the other devices: what is only on them does not go to the new vault."
        ),
      ]
        .filter((line) => line !== null)
        .join("\n"),
      t("Trocar a chave", "Replace the key")
    );
    if (!confirmed) return;
    setBusy(true);
    try {
      const password = passwordless ? null : newPassword;
      let res = await api.replaceVaultKey(open.id, password);
      if (!res.summary && res.brokenAttachments.length > 0) {
        const shown = res.brokenAttachments
          .slice(0, 8)
          .map((b) => `- ${b.filename} (${b.noteTitle || t("nota sem título", "untitled note")})`);
        if (res.brokenAttachments.length > shown.length) shown.push("- ...");
        const goOn = await confirmDialog(
          t,
          [
            t(
              `${res.brokenAttachments.length} anexo(s) não puderam ser copiados: o arquivo falta neste aparelho ou está danificado.`,
              `${res.brokenAttachments.length} attachment(s) could not be copied: the file is missing on this device or is damaged.`
            ),
            ...shown,
            "",
            t(
              "Nada foi alterado. Se eles estiverem na nuvem ou em outro aparelho, cancele e sincronize primeiro. Continuar sem esses anexos?",
              "Nothing was changed. If they are in the cloud or on another device, cancel and sync first. Go on without these attachments?"
            ),
          ].join("\n"),
          t("Continuar sem eles", "Go on without them")
        );
        if (!goOn) return;
        res = await api.replaceVaultKey(open.id, password, true);
      }
      if (!res.summary || !res.recoveryKey) {
        setSecErr(t("O cofre novo não foi criado.", "The new vault was not created."));
        return;
      }
      setNewPassword("");
      setConfirmPassword("");
      onVaultKeyReplaced(res.summary, res.recoveryKey, {
        passwordless,
        oldVaultName: res.oldVaultName ?? open.name,
      });
    } catch (err) {
      setSecErr(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleNewRecoveryKey = async () => {
    if (!open) return;
    const confirmed = await confirmDialog(
      t,
      hasRecoveryKey
        ? t(
            `Gerar uma nova Chave de Recuperação para "${open.name}"? A atual deixa de abrir o cofre, aqui e nos outros aparelhos assim que sincronizarem. A nova aparece uma vez só.`,
            `Generate a new Recovery Key for "${open.name}"? The current one stops opening the vault, here and on the other devices once they sync. The new one is shown only once.`
          )
        : t(
            `Criar uma Chave de Recuperação para "${open.name}"? Ela aparece uma vez só.`,
            `Create a Recovery Key for "${open.name}"? It is shown only once.`
          ),
      hasRecoveryKey ? t("Gerar nova chave", "Generate new key") : t("Criar chave", "Create key")
    );
    if (!confirmed) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy("recovery");
    try {
      const recoveryKey = await api.regenerateRecoveryKey(open.id);
      await reloadSlots();
      onVaultsChanged();
      onRecoveryKeyRegenerated(open, recoveryKey);
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleGenerateKeyfile = async () => {
    setSlotErr(null);
    setSlotMsg(null);
    const defaultName = `${open?.name.replace(/[^a-zA-Z0-9_-]/g, "_") || "anote"}_${t("chave", "key")}.skey`;
    const dest = await pickSaveFileDialog(
      t("Salvar novo arquivo-chave (.skey)", "Save new keyfile (.skey)"),
      defaultName,
      [{ name: t("Arquivo-chave A Note", "A Note Keyfile"), extensions: ["skey"] }]
    );
    if (!dest) return;
    try {
      const savedPath = await api.generateKeyfile(dest);
      const savedLabel = await pickedFileLabel(savedPath);
      setKeyfilePath(savedPath);
      if (!keyfileLabel.trim()) setKeyfileLabel(t("Chave .skey gerada", "Generated .skey key"));
      setSlotMsg(
        t(
          `Arquivo-chave gerado em: ${savedLabel}. Agora clique em "Cadastrar arquivo-chave" abaixo.`,
          `Keyfile generated at: ${savedLabel}. Now click "Add keyfile" below.`
        )
      );
    } catch (err) {
      setSlotErr(String(err));
    }
  };

  const handlePickExistingKeyfile = async () => {
    const picked = await pickOpenFileDialog(
      t("Escolher arquivo-chave (.skey ou qualquer arquivo)", "Choose keyfile (.skey or any file)")
    );
    if (picked) setKeyfilePath(picked);
  };

  const handleAddKeyfileSlot = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!open) return;
    setSlotErr(null);
    setSlotMsg(null);
    if (!keyfilePath.trim()) {
      setSlotErr(
        t("Gere um novo .skey ou escolha um arquivo primeiro.", "Generate a new .skey or choose a file first.")
      );
      return;
    }
    if (keyfile2fa && keyfilePwd.length < 4) {
      setSlotErr(
        t(
          "Para exigir arquivo e senha juntos, digite uma senha com pelo menos 4 caracteres.",
          "To require file and password together, enter a password with at least 4 characters."
        )
      );
      return;
    }
    setSlotBusy("keyfile");
    try {
      const info = await api.addKeyfileSlot({
        vaultId: open.id,
        keyfilePath: keyfilePath.trim(),
        label: keyfileLabel.trim() || t("Arquivo-chave", "Keyfile"),
        passwordFor2fa: keyfile2fa ? keyfilePwd : null,
      });
      setSlotMsg(
        t(
          `Arquivo-chave "${info.label}" cadastrado. Guarde o arquivo em local seguro.`,
          `Keyfile "${info.label}" added. Keep the file in a safe place.`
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
    if (!open) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy("hello");
    try {
      const info = await api.enrollWindowsHelloSlot(open.id, helloLabel.trim() || null);
      setHelloLabel("");
      setSlotMsg(
        isMobile
          ? t(
              `Biometria ativada ("${info.label}"). Da próxima vez você poderá destravar com a sua digital.`,
              `Biometrics enabled ("${info.label}"). Next time you can unlock with your fingerprint.`
            )
          : t(
              `Windows Hello ativado ("${info.label}"). Da próxima vez você poderá destravar com o PIN ou a biometria.`,
              `Windows Hello enabled ("${info.label}"). Next time you can unlock with PIN or biometrics.`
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
    if (!open) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy("fido2");
    try {
      const info = await api.enrollFido2Slot(open.id, fidoLabel.trim() || null, fidoRequirePin);
      setFidoLabel("");
      setSlotMsg(t(`Chave física "${info.label}" cadastrada.`, `Security key "${info.label}" added.`));
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const handleRenameSlot = async () => {
    if (!open || !renaming) return;
    const { id, value } = renaming;
    setRenaming(null);
    if (!value.trim() || slots.find((s) => s.id === id)?.label === value.trim()) return;
    setSlotErr(null);
    setSlotMsg(null);
    try {
      await api.renameVaultKeySlot(open.id, id, value);
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    }
  };

  const handleRemoveSlot = async (slot: KeySlotInfo) => {
    if (!open) return;
    const confirmed = await confirmDialog(
      t,
      t(
        `Remover "${slot.label}" do cofre "${open.name}"? Essa forma deixa de abrir o cofre.`,
        `Remove "${slot.label}" from the vault "${open.name}"? It will no longer open the vault.`
      ),
      t("Remover", "Remove")
    );
    if (!confirmed) return;
    setSlotErr(null);
    setSlotMsg(null);
    setSlotBusy(slot.id);
    try {
      await api.removeVaultKeySlot(open.id, slot.id);
      setSlotMsg(t(`"${slot.label}" removido do cofre.`, `"${slot.label}" removed from the vault.`));
      await reloadSlots();
      onVaultsChanged();
    } catch (err) {
      setSlotErr(String(err));
    } finally {
      setSlotBusy(null);
    }
  };

  const passwordFields = (
    <>
      <div className="grid grid-cols-2 gap-2">
        <input
          type="password"
          value={newPassword}
          onChange={(e) => {
            setNewPassword(e.target.value);
            // What was wrong with the last attempt no longer describes what is being typed
            setSecErr(null);
          }}
          placeholder={t("Nova senha-mestra", "New master password")}
          className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
        />
        <input
          type="password"
          value={confirmPassword}
          onChange={(e) => {
            setConfirmPassword(e.target.value);
            setSecErr(null);
          }}
          placeholder={t("Confirmar senha", "Confirm password")}
          className="px-3 py-1.5 rounded-lg border border-[#d6cfc2] text-xs"
        />
      </div>
      <PasswordStrengthMeter password={newPassword} />
    </>
  );

  const helloName = isMobile ? t("Biometria", "Biometrics") : "Windows Hello";

  return (
    <div className="space-y-5">
      {/* 1. An open vault: encrypt it */}
      {open && !open.encrypted && (
        <section className="space-y-3">
          <h3 className={SECTION_TITLE}>
            <Lock className="w-4 h-4 text-amber-700" />
            {t("Criptografar este cofre", "Encrypt this vault")}
          </h3>
          <form onSubmit={handleEncrypt} className={`${CARD} space-y-3`}>
            <p className="text-xs text-[#57534e]">
              {t(
                "Hoje as notas deste cofre ficam abertas no disco e na nuvem. Criptografado, ele só abre com uma das formas que você escolher, e você recebe uma Chave de Recuperação para o caso de perder as outras.",
                "Today this vault's notes are open on disk and in the cloud. Encrypted, it only opens with one of the ways you choose, and you get a Recovery Key in case you lose the others."
              )}
            </p>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2" role="radiogroup">
              {(
                [
                  {
                    id: "password",
                    icon: KeyRound,
                    title: t("Senha-mestra", "Master password"),
                    desc: t("Abre com uma senha que você escolhe.", "Opens with a password you choose."),
                  },
                  {
                    id: "passwordless",
                    icon: Usb,
                    title: t("Chave física ou biometria", "Security key or biometrics"),
                    desc: isMobile
                      ? t(
                          "Abre com YubiKey (NFC ou USB) ou com a digital, sem senha para digitar.",
                          "Opens with a YubiKey (NFC or USB) or your fingerprint, no password to type."
                        )
                      : t(
                          "Abre com YubiKey ou Windows Hello, sem senha para digitar.",
                          "Opens with a YubiKey or Windows Hello, no password to type."
                        ),
                  },
                ] as const
              ).map((opt) => {
                const Icon = opt.icon;
                const active = encryptMode === opt.id;
                return (
                  <button
                    key={opt.id}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    onClick={() => setEncryptMode(opt.id)}
                    className={`p-2.5 rounded-lg border text-left ${
                      active ? "bg-amber-50 border-amber-500 ring-1 ring-amber-400" : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                    }`}
                  >
                    <div className="flex items-center gap-1.5 text-xs font-bold text-[#292524]">
                      <Icon className="w-3.5 h-3.5 text-amber-700" />
                      {opt.title}
                    </div>
                    <p className="text-[11px] text-[#57534e] mt-0.5">{opt.desc}</p>
                  </button>
                );
              })}
            </div>
            {encryptMode === "password" ? (
              passwordFields
            ) : (
              <p className="text-[11px] text-[#57534e]">
                {t(
                  "Primeiro você recebe a Chave de Recuperação; em seguida cadastra a chave física ou a biometria.",
                  "First you get the Recovery Key; then you add the security key or biometrics."
                )}
              </p>
            )}
            {secErr && <p className="text-xs text-rose-600">{secErr}</p>}
            <button
              type="submit"
              disabled={busy}
              className="px-3.5 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold disabled:opacity-50"
            >
              {busy ? t("Criptografando...", "Encrypting...") : t("Criptografar agora", "Encrypt now")}
            </button>
          </form>
        </section>
      )}

      {/* A vault replaced by a new one: nothing to change in it */}
      {open && open.encrypted && open.retired && (
        <section className="space-y-3">
          <h3 className={SECTION_TITLE}>
            <ShieldAlert className="w-4 h-4 text-amber-700" />
            {t("Cofre substituído", "Replaced vault")}
          </h3>
          <p className={`${CARD} text-xs text-[#57534e]`}>
            {t(
              "Este cofre foi substituído por outro com chave nova. Ele fica só para conferência: não aceita alterações, e as formas de abri-lo não mudam mais. Depois de conferir o cofre novo, apague este.",
              "This vault was replaced by a new one with a new key. It stays only to be checked: it takes no changes, and its ways to open no longer change. Once you have checked the new vault, delete this one."
            )}
          </p>
        </section>
      )}

      {/* 2. An encrypted vault: the ways to open it */}
      {open && open.encrypted && !open.retired && (
        <section className="space-y-3">
          <div className="flex items-center justify-between">
            <h3 className={SECTION_TITLE}>
              <KeyRound className="w-4 h-4 text-amber-700" />
              {t("Formas de abrir este cofre", "Ways to open this vault")}
            </h3>
            <span className="text-[11px] text-[#78716c]">
              {t(`${slots.length} cadastrada(s)`, `${slots.length} added`)}
            </span>
          </div>
          <p className="text-xs text-[#57534e]">
            {t(
              "Qualquer uma destas abre o cofre. Incluir ou remover uma não mexe nas notas.",
              "Any of these opens the vault. Adding or removing one does not touch the notes."
            )}
          </p>

          {slotErr && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">{slotErr}</div>
          )}
          {slotMsg && (
            <div className="p-2.5 rounded-lg bg-emerald-50 border border-emerald-200 text-xs text-emerald-800">
              {slotMsg}
            </div>
          )}

          <div className="space-y-1.5">
            {slots.map((slot) => {
              const badge = SLOT_BADGE[slot.kind];
              // Same rule as `remove_key_slot`: the vault must keep a method that works outside
              // this device (Windows Hello and Android biometrics are tied to it)
              const leavesPortable = slots.some((s) => s.id !== slot.id && s.kind !== "windowsHello");
              const canRemove = slots.length > 1 && leavesPortable;
              return (
                <div
                  key={slot.id}
                  data-slot-kind={slot.kind}
                  className="flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs"
                >
                  <div className="min-w-0 flex items-center gap-2 flex-wrap">
                    <span className={`px-2 py-0.5 rounded-full border text-[10px] font-bold ${badge.color}`}>
                      {slotName(slot.kind)}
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
                        aria-label={t("Nome da forma de abrir", "Name of the way to open")}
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
                        {t("+ senha", "+ password")}
                      </span>
                    )}
                    {slot.kind === "fido2Hmac" && slot.fido2RequiresPin !== null && (
                      <span className="px-1.5 py-0.5 rounded bg-violet-100 text-violet-900 text-[10px] font-semibold">
                        {slot.fido2RequiresPin ? t("+ PIN", "+ PIN") : t("PIN não exigido", "PIN not required")}
                      </span>
                    )}
                    <span className="text-[10px] text-[#78716c]">
                      {new Date(slot.createdAt).toLocaleDateString(locale)}
                    </span>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    {slot.kind === "recoveryKey" && (
                      <button
                        type="button"
                        disabled={slotBusy !== null}
                        onClick={() => void handleNewRecoveryKey()}
                        className="px-2 py-1 rounded-md border border-[#d6cfc2] hover:bg-stone-50 text-[11px] font-semibold inline-flex items-center gap-1 disabled:opacity-45"
                      >
                        <RotateCcw className="w-3 h-3" />
                        {t("Gerar nova", "Generate new")}
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={!canRemove || slotBusy !== null}
                      onClick={() => void handleRemoveSlot(slot)}
                      aria-label={t("Remover", "Remove")}
                      title={
                        canRemove
                          ? t("Remover esta forma de abrir", "Remove this way to open")
                          : slots.length <= 1
                          ? t("Não é possível remover a última forma de abrir", "Cannot remove the last way to open")
                          : t(
                              "É a última forma que funciona fora deste aparelho: cadastre outra antes",
                              "It is the last way that works outside this device: add another first"
                            )
                      }
                      className="p-1.5 rounded hover:bg-rose-50 text-rose-600 disabled:opacity-30"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>

          {!hasRecoveryKey && slots.length > 0 && (
            <div className="p-2.5 rounded-lg bg-amber-50 border border-amber-300 text-xs text-[#422006] flex items-center justify-between gap-2 flex-wrap">
              <span>
                {t(
                  "Este cofre não tem Chave de Recuperação: se você perder as formas acima, não há como abri-lo.",
                  "This vault has no Recovery Key: if you lose the ways above, there is no way to open it."
                )}
              </span>
              <button
                type="button"
                disabled={slotBusy !== null}
                onClick={() => void handleNewRecoveryKey()}
                className="px-2.5 py-1 rounded-md bg-[#422006] text-[#fef08a] text-[11px] font-bold disabled:opacity-45"
              >
                {t("Criar Chave de Recuperação", "Create Recovery Key")}
              </button>
            </div>
          )}

          {/* Password */}
          <form onSubmit={handlePassword} className={`${CARD} space-y-3`}>
            <div className="flex items-center gap-1.5 text-xs font-bold text-amber-900">
              <KeyRound className="w-4 h-4 text-amber-600" />
              {hasPassword ? t("Trocar a senha-mestra", "Change the master password") : t("Adicionar uma senha", "Add a password")}
            </div>
            <p className="text-[11px] text-[#57534e]">
              {hasPassword
                ? t("A senha antiga deixa de abrir o cofre.", "The old password stops opening the vault.")
                : t(
                    "Este cofre não tem senha. Uma senha passa a abri-lo também, junto com as formas acima.",
                    "This vault has no password. A password will open it too, along with the ways above."
                  )}
            </p>
            {hasPassword && keyfilesWithPassword.length > 0 && (
              <p className="p-2.5 rounded-md bg-amber-50 border border-amber-200 text-[11px] text-amber-900">
                {keyfilesWithPassword.length === 1
                  ? t(
                      `O arquivo-chave "${keyfilesWithPassword[0].label}" tem uma senha própria, combinada com ele no cadastro. Trocar a senha-mestra não a muda: ele continua abrindo o cofre com a mesma senha de antes. Para mudá-la, remova o arquivo-chave abaixo e cadastre-o de novo.`,
                      `The keyfile "${keyfilesWithPassword[0].label}" has a password of its own, combined with it when it was added. Changing the master password does not change it: the keyfile keeps opening the vault with the same password as before. To change it, remove the keyfile below and add it again.`
                    )
                  : t(
                      `Os arquivos-chave ${keyfilesWithPassword.map((s) => `"${s.label}"`).join(", ")} têm senhas próprias, combinadas com eles no cadastro. Trocar a senha-mestra não as muda: eles continuam abrindo o cofre com as mesmas senhas de antes. Para mudá-las, remova os arquivos-chave abaixo e cadastre-os de novo.`,
                      `The keyfiles ${keyfilesWithPassword.map((s) => `"${s.label}"`).join(", ")} have passwords of their own, combined with them when they were added. Changing the master password does not change them: the keyfiles keep opening the vault with the same passwords as before. To change them, remove the keyfiles below and add them again.`
                    )}
              </p>
            )}
            {passwordFields}
            {secErr && <p className="text-xs text-rose-600">{secErr}</p>}
            {secMsg && <p className="text-xs text-emerald-700 font-medium">{secMsg}</p>}
            <button
              type="submit"
              disabled={busy}
              className="px-3.5 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold disabled:opacity-50"
            >
              {busy
                ? t("Salvando...", "Saving...")
                : hasPassword
                ? t("Trocar senha", "Change password")
                : t("Adicionar senha", "Add password")}
            </button>

            {/* The other option: the password alone does not shut out who already had it */}
            <div className="pt-3 border-t border-[#e7e0d3] space-y-2">
              <div className="flex items-center gap-1.5 text-xs font-bold text-rose-900">
                <ShieldAlert className="w-4 h-4 text-rose-600" />
                {hasPassword
                  ? t("Alguém pode ter descoberto a senha?", "Could someone have found out the password?")
                  : t("Alguém pode ter uma das formas de abrir?", "Could someone have one of the ways to open?")}
              </div>
              <p className="text-[11px] text-[#57534e]">
                {hasPassword
                  ? t(
                      "Trocar só a senha não protege contra quem já tinha a senha antiga e uma cópia do cofre. Para isso é preciso trocar também a chave que tranca as notas: o A Note cria um cofre novo com chave nova, copia as notas e os anexos conferindo um a um, e aposenta este. Digite a senha nova acima.",
                      "Changing only the password does not protect against someone who already had the old password and a copy of the vault. That takes replacing the key that locks the notes too: A Note creates a new vault with a new key, copies the notes and attachments checking each one, and retires this one. Type the new password above."
                    )
                  : t(
                      "Remover uma forma de abrir não protege contra quem já a tinha e uma cópia do cofre. Para isso é preciso trocar a chave que tranca as notas: o A Note cria um cofre novo com chave nova, copia as notas e os anexos conferindo um a um, e aposenta este. O cofre novo nasce só com uma nova Chave de Recuperação.",
                      "Removing a way to open does not protect against someone who already had it and a copy of the vault. That takes replacing the key that locks the notes: A Note creates a new vault with a new key, copies the notes and attachments checking each one, and retires this one. The new vault starts with a new Recovery Key alone."
                    )}
              </p>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleReplaceKey(!hasPassword)}
                className="px-3.5 py-1.5 rounded-lg border border-rose-300 bg-rose-50 hover:bg-rose-100 text-rose-900 text-xs font-bold disabled:opacity-50"
              >
                {busy
                  ? t("Aguarde...", "Please wait...")
                  : hasPassword
                  ? t("Trocar a senha e a chave do cofre", "Change the password and the vault key")
                  : t("Trocar a chave do cofre", "Replace the vault key")}
              </button>
            </div>
          </form>

          {/* Keyfile */}
          <form onSubmit={handleAddKeyfileSlot} className={`${CARD} space-y-2.5`}>
            <div className="flex items-center justify-between gap-2 flex-wrap">
              <div className="flex items-center gap-1.5 text-xs font-bold text-sky-900">
                <FileKey2 className="w-4 h-4 text-sky-600" />
                {t("Arquivo-chave", "Keyfile")}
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
            <p className="text-[11px] text-[#57534e]">
              {t(
                "Um arquivo que abre o cofre, por exemplo num pendrive. Pode ser um .skey gerado aqui ou qualquer arquivo que não mude.",
                "A file that opens the vault, for example on a USB drive. It can be a .skey generated here or any file that does not change."
              )}
            </p>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <input
                type="text"
                value={isContentUri(keyfilePath) ? keyfilePathLabel : keyfilePath}
                readOnly={isContentUri(keyfilePath)}
                onChange={(e) => setKeyfilePath(e.target.value)}
                placeholder={t("Caminho do arquivo-chave", "Keyfile path")}
                className="px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-[11px] font-mono"
              />
              <input
                type="text"
                value={keyfileLabel}
                onChange={(e) => setKeyfileLabel(e.target.value)}
                placeholder={t("Nome (ex: Pendrive reserva)", "Name (e.g. Backup USB drive)")}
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
                  "Exigir também uma senha junto com o arquivo",
                  "Also require a password together with the file"
                )}
              </span>
            </label>
            {keyfile2fa && (
              <>
                <input
                  type="password"
                  value={keyfilePwd}
                  onChange={(e) => setKeyfilePwd(e.target.value)}
                  placeholder={t("Senha pedida junto com este arquivo...", "Password asked with this file...")}
                  className="w-full px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs"
                />
                <p className="text-[11px] text-[#57534e]">
                  {t(
                    "Pode ser qualquer senha. Ela é só deste arquivo-chave: trocar a senha-mestra depois não a muda.",
                    "It can be any password. It belongs to this keyfile only: changing the master password later does not change it."
                  )}
                </p>
              </>
            )}
            <button
              type="submit"
              disabled={slotBusy !== null || !keyfilePath.trim()}
              className="px-3 py-1.5 rounded-lg bg-sky-600 hover:bg-sky-700 text-white text-xs font-bold disabled:opacity-45"
            >
              {slotBusy === "keyfile" ? t("Cadastrando...", "Adding...") : t("Cadastrar arquivo-chave", "Add keyfile")}
            </button>
          </form>

          {/* Windows Hello / Android biometrics + security key */}
          <div className={`grid grid-cols-1 ${isMobile ? "" : "sm:grid-cols-2"} gap-3`}>
            <div className={`${CARD} flex flex-col justify-between gap-3`}>
              <div className="space-y-1">
                <div className="flex items-center gap-1.5 text-xs font-bold text-emerald-900">
                  <Fingerprint className="w-4 h-4 text-emerald-600" />
                  {isMobile ? t("Biometria", "Biometrics") : t("Windows Hello (PIN ou biometria)", "Windows Hello (PIN or biometrics)")}
                </div>
                <p className="text-[11px] text-[#57534e]">
                  {isMobile
                    ? t(
                        `Desbloqueio rápido neste aparelho (${caps?.deviceName ?? "Android"}) com a sua digital. Só vale neste aparelho.`,
                        `Quick unlock on this device (${caps?.deviceName ?? "Android"}) with your fingerprint. Works on this device only.`
                      )
                    : t(
                        `Desbloqueio rápido neste computador (${caps?.deviceName ?? "Windows"}) com o PIN ou a biometria do Windows. Só vale neste computador.`,
                        `Quick unlock on this computer (${caps?.deviceName ?? "Windows"}) with Windows PIN or biometrics. Works on this computer only.`
                      )}
                </p>
                <input
                  type="text"
                  value={helloLabel}
                  onChange={(e) => setHelloLabel(e.target.value)}
                  maxLength={60}
                  placeholder={isMobile ? t("Nome (ex: Meu celular)", "Name (e.g. My phone)") : t("Nome (ex: PC de casa)", "Name (e.g. Home PC)")}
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
                  ? t(`Aguardando ${helloName}...`, `Waiting for ${helloName}...`)
                  : isMobile
                  ? t("Ativar biometria neste aparelho", "Enable biometrics on this device")
                  : t("Ativar Windows Hello neste PC", "Enable Windows Hello on this PC")}
              </button>
            </div>

            {(!isMobile || caps?.fido2Available) && (
              <div className={`${CARD} flex flex-col justify-between gap-2.5`}>
                <div className="space-y-1.5">
                  <div className="flex items-center gap-1.5 text-xs font-bold text-violet-900">
                    <Usb className="w-4 h-4 text-violet-600" />
                    {t("Chave física (YubiKey / FIDO2)", "Security key (YubiKey / FIDO2)")}
                  </div>
                  <p className="text-[11px] text-[#57534e]">
                    {isMobile
                      ? t(
                          "Por NFC (encoste a chave atrás do celular) ou USB. Funciona sem internet, e a mesma chave abre o cofre no Windows.",
                          "Over NFC (hold the key against the back of the phone) or USB. Works offline, and the same key opens the vault on Windows."
                        )
                      : t(
                          "Funciona sem internet e sem precisar de administrador. A mesma chave abre o cofre em outros computadores e no celular.",
                          "Works offline and without administrator rights. The same key opens the vault on other computers and on the phone."
                        )}
                  </p>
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
                          "Só faz diferença em chave sem PIN: basta encostá-la, e quem tiver a chave e uma cópia do cofre consegue abri-lo. Se a chave tem PIN, ele é pedido de qualquer forma, como no Windows. Se você criar um PIN nela depois, esta forma pode parar de abrir o cofre: cadastre a chave de novo.",
                          "Only matters for a key with no PIN: holding it up is enough, and whoever has the key and a copy of the vault can open it. If the key has a PIN, it is asked anyway, as on Windows. If you set a PIN on it later, this may stop opening the vault: register the key again."
                        )
                      : t(
                          "Só faz diferença em chave sem PIN: basta tocá-la, e quem tiver a chave e uma cópia do cofre consegue abri-lo. Se a chave tem PIN, o Windows pede o PIN de qualquer forma. Se você criar um PIN nela depois, esta forma pode parar de abrir o cofre: cadastre a chave de novo.",
                          "Only matters for a key with no PIN: touching it is enough, and whoever has the key and a copy of the vault can open it. If the key has a PIN, Windows asks for it anyway. If you set a PIN on it later, this may stop opening the vault: register the key again."
                        )}
                  </p>
                  <p className="text-[11px] text-[#78716c]">
                    {isMobile
                      ? t(
                          "O cadastro tem duas etapas. Por NFC, encoste a chave, afaste e encoste de novo; por USB, toque nela cada vez que piscar.",
                          "Registering takes two steps. Over NFC, hold the key up, move it away and hold it up again; over USB, touch it each time it blinks."
                        )
                      : t(
                          "O Windows pede a chave duas vezes no cadastro.",
                          "Windows asks for the key twice when registering."
                        )}
                  </p>
                  {caps && !caps.fido2Available && (
                    <p className="text-[11px] text-amber-700 font-medium">
                      {t(
                        "Esta versão do Windows não oferece o recurso de chave física de que o A Note precisa.",
                        "This version of Windows does not offer the security key feature A Note needs."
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
                      : t("Toque na sua chave...", "Touch your key...")
                    : t("Cadastrar chave física", "Register security key")}
                </button>
              </div>
            )}
          </div>

          <details className={DETAILS}>
            <summary className={DETAILS_SUMMARY}>{t("Detalhes técnicos", "Technical details")}</summary>
            <ul className="px-3.5 pb-3.5 space-y-1 text-[11px] text-[#57534e] list-disc pl-7">
              <li>
                {t(
                  "Notas e anexos são cifrados com XChaCha20-Poly1305 por uma chave interna do cofre (DEK).",
                  "Notes and attachments are encrypted with XChaCha20-Poly1305 by the vault's internal key (DEK)."
                )}
              </li>
              <li>
                {t(
                  "Cada forma de abrir é um key slot que protege a mesma DEK de forma independente; por isso incluir ou remover uma não re-cifra nada. Senha e Chave de Recuperação passam por Argon2id.",
                  "Each way to open is a key slot that protects the same DEK independently; that is why adding or removing one re-encrypts nothing. Password and Recovery Key go through Argon2id."
                )}
              </li>
              <li>
                {isMobile
                  ? t(
                      "Biometria: chave AES-256-GCM guardada no Android Keystore, protegida por hardware.",
                      "Biometrics: AES-256-GCM key kept in the Android Keystore, hardware-backed."
                    )
                  : t(
                      "Windows Hello: segredo protegido pela DPAPI do Windows e liberado pela verificação do Windows Hello.",
                      "Windows Hello: secret protected by Windows DPAPI and released by Windows Hello verification."
                    )}
              </li>
              <li>
                {t(
                  "Chave física: extensão hmac-secret do FIDO2, sem servidor e sem internet.",
                  "Security key: the FIDO2 hmac-secret extension, with no server and no internet."
                )}
              </li>
            </ul>
          </details>
        </section>
      )}

      {/* 3. For all vaults */}
      <section className={`space-y-2.5 ${open ? "pt-3 border-t border-[#e5dfd3]" : ""}`}>
        <h3 className={SECTION_TITLE}>
          <ShieldCheck className="w-4 h-4 text-amber-700" />
          {t("Para todos os cofres", "For all vaults")}
        </h3>
        <div className="flex items-center justify-between gap-3 p-3 rounded-lg bg-white border border-[#d6cfc2]">
          <div>
            <div className="text-xs font-semibold flex items-center gap-1.5">
              <Timer className="w-3.5 h-3.5 text-[#78716c]" />
              {t("Trancar sozinho por inatividade", "Lock by itself when idle")}
            </div>
            <div className="text-[11px] text-[#78716c]">
              {t(
                "Tranca os cofres criptografados, apaga as chaves da memória e esconde os post-its depois de alguns minutos sem uso. Vale na hora.",
                "Locks encrypted vaults, clears the keys from memory and hides sticky notes after some minutes without use. Applies at once."
              )}
            </div>
          </div>
          <select
            value={autoLockMinutes}
            onChange={(e) => onAutoLockChange(Number(e.target.value))}
            aria-label={t("Trancar sozinho por inatividade", "Lock by itself when idle")}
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
    </div>
  );
};
