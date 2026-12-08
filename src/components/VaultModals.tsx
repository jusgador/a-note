import React, { useEffect, useState } from "react";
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
import { useAndroidBack } from "../androidBack";
import { api, pickFolderDialog, pickOpenFileDialog } from "../api";
import { isContentUri, usePickedFileLabel } from "../pickedFile";
import { useI18n } from "../i18n";
import { PasswordStrengthMeter } from "./PasswordStrengthMeter";
import type {
  AuthCapabilities,
  BackupImportReport,
  BackupManifest,
  CreateVaultResponse,
  RemoveVaultReport,
  VaultSummary,
} from "../types";

interface CreateVaultModalProps {
  defaultDir: string;
  isMobile?: boolean;
  onClose: () => void;
  onCreated: (res: CreateVaultResponse) => void;
}

export const CreateVaultModal: React.FC<CreateVaultModalProps> = ({
  defaultDir,
  isMobile = false,
  onClose,
  onCreated,
}) => {
  const { t, locale } = useI18n();
  // Android's Back closes it, unless it is creating the vault
  useAndroidBack(true, () => (busy ? false : onClose()));
  const [name, setName] = useState(() => t("Pessoal", "Personal"));
  const [folderPath, setFolderPath] = useState("");
  const [mode, setMode] = useState<"password" | "passwordless" | "open">("password");
  const encrypted = mode !== "open";
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePickFolder = async () => {
    const picked = await pickFolderDialog(
      t(
        "Escolher pasta para o novo cofre (Local, Drive ou OneDrive)",
        "Choose folder for the new vault (Local, Drive, or OneDrive)"
      )
    );
    if (picked) setFolderPath(picked);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (!name.trim()) {
      setError(t("Informe um nome para o cofre.", "Please enter a name for the vault."));
      return;
    }
    if (mode === "password") {
      if (password.length < 4) {
        setError(
          t(
            "A senha-mestra deve ter pelo menos 4 caracteres.",
            "The master password must be at least 4 characters long."
          )
        );
        return;
      }
      if (password !== confirm) {
        setError(t("As senhas não conferem.", "Passwords do not match."));
        return;
      }
    }

    setBusy(true);
    try {
      const res = await api.createVault({
        name: name.trim(),
        folderPath: folderPath.trim() || null,
        encrypted,
        password: mode === "password" ? password : null,
        passwordless: mode === "passwordless",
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
      <div className="w-full max-w-md max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <ShieldCheck className="w-5 h-5" />
            <span>{t("Novo Cofre", "New Vault")}</span>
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
              {t("Nome do Cofre", "Vault Name")}
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t(
                "Ex.: Pessoal, Trabalho, Projetos...",
                "e.g.: Personal, Work, Projects..."
              )}
              className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
              autoFocus
            />
          </div>

          {isMobile ? (
            // Android has no folder picker for the app (Tauri's dialog does not offer one, and a
            // folder chosen through the system would come as a content:// address, which the vault
            // code cannot open). The vault stays in the app's internal storage.
            <p className="text-[11px] text-[#78716c]">
              {t(
                "O cofre fica no armazenamento interno do app, neste aparelho. Para tê-lo em outros aparelhos, ligue a sincronização em Configurações > Sincronização.",
                "The vault is kept in the app's internal storage, on this device. To have it on other devices, turn on sync in Settings > Sync."
              )}
            </p>
          ) : (
            <div>
              <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                {t(
                  "Pasta do Cofre (Local, Google Drive Desktop ou OneDrive)",
                  "Vault Folder (Local, Google Drive Desktop, or OneDrive)"
                )}
              </label>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={folderPath}
                  onChange={(e) => setFolderPath(e.target.value)}
                  placeholder={`${defaultDir}\\${name.trim() || t("MeuCofre", "MyVault")}`}
                  className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono focus:outline-none focus:ring-2 focus:ring-amber-400"
                />
                <button
                  type="button"
                  onClick={handlePickFolder}
                  className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
                >
                  <FolderOpen className="w-4 h-4 text-amber-700" />
                  {t("Pasta", "Folder")}
                </button>
              </div>
              <p className="text-[11px] text-[#78716c] mt-1">
                {t(
                  "Deixe em branco para salvar automaticamente em Documentos\\A Note.",
                  "Leave blank to save automatically in Documents\\A Note."
                )}
              </p>
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
            <button
              type="button"
              onClick={() => setMode("password")}
              className={`p-2.5 rounded-lg border text-left transition ${
                mode === "password"
                  ? "bg-amber-100/80 border-amber-500 text-[#422006]"
                  : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
              }`}
            >
              <div className="flex items-center gap-1.5 font-semibold text-xs">
                <Lock className="w-3.5 h-3.5 shrink-0" />
                {t("Senha-mestra", "Master password")}
              </div>
              <p className="text-[11px] opacity-80 mt-0.5">
                {t("Criptografado; abre com uma senha que você escolhe", "Encrypted; opens with a password you choose")}
              </p>
            </button>
            <button
              type="button"
              onClick={() => setMode("passwordless")}
              className={`p-2.5 rounded-lg border text-left transition ${
                mode === "passwordless"
                  ? "bg-amber-100/80 border-amber-500 text-[#422006]"
                  : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
              }`}
            >
              <div className="flex items-center gap-1.5 font-semibold text-xs">
                <KeyRound className="w-3.5 h-3.5 shrink-0" />
                {t("Chave física ou biometria", "Security key or biometrics")}
              </div>
              <p className="text-[11px] opacity-80 mt-0.5">
                {isMobile
                  ? t(
                      "Criptografado; abre com YubiKey / FIDO2 (NFC ou USB) ou biometria, sem senha para digitar",
                      "Encrypted; opens with YubiKey / FIDO2 (NFC or USB) or biometrics, no password to type"
                    )
                  : t(
                      "Criptografado; abre com YubiKey / FIDO2 ou Windows Hello, sem senha para digitar",
                      "Encrypted; opens with YubiKey / FIDO2 or Windows Hello, no password to type"
                    )}
              </p>
            </button>
            <button
              type="button"
              onClick={() => setMode("open")}
              className={`p-2.5 rounded-lg border text-left transition ${
                mode === "open"
                  ? "bg-amber-100/80 border-amber-500 text-[#422006]"
                  : "bg-white border-[#d6cfc2] text-[#57534e] hover:bg-stone-50"
              }`}
            >
              <div className="flex items-center gap-1.5 font-semibold text-xs">
                <LockOpen className="w-3.5 h-3.5 shrink-0" />
                {t("Aberto", "Open")}
              </div>
              <p className="text-[11px] opacity-80 mt-0.5">
                {t(
                  "Sem criptografia; você pode cifrar depois",
                  "Not encrypted; you can encrypt later"
                )}
              </p>
            </button>
          </div>

          {mode === "passwordless" && (
            <div className="p-3 rounded-lg bg-white border border-[#d6cfc2] text-[11px] leading-relaxed text-[#44403c] space-y-1.5">
              <p>
                {isMobile
                  ? t(
                      "O cofre é criptografado e recebe uma Chave de Recuperação. No passo seguinte você cadastra o método do dia a dia: chave física (YubiKey / FIDO2, por NFC ou USB) ou a biometria deste aparelho.",
                      "The vault is encrypted and gets a Recovery Key. In the next step you add the everyday method: security key (YubiKey / FIDO2, over NFC or USB) or this device's biometrics."
                    )
                  : t(
                      "O cofre é criptografado e recebe uma Chave de Recuperação. No passo seguinte você cadastra o método do dia a dia: chave física (YubiKey / FIDO2), Windows Hello ou biometria.",
                      "The vault is encrypted and gets a Recovery Key. In the next step you add the everyday method: security key (YubiKey / FIDO2), Windows Hello or biometrics."
                    )}
              </p>
              <p>
                {isMobile
                  ? t(
                      "Como não existe senha, não há o que adivinhar a partir de uma cópia do arquivo. Em troca, a Chave de Recuperação é a única saída se você perder a chave física, trocar de aparelho, reinstalar o app ou cadastrar uma digital nova.",
                      "As there is no password, there is nothing to guess from a copy of the file. In exchange, the Recovery Key is the only way out if you lose the security key, change devices, reinstall the app or enroll a new fingerprint."
                    )
                  : t(
                      "Como não existe senha, não há o que adivinhar a partir de uma cópia do arquivo. Em troca, a Chave de Recuperação é a única saída se você perder a chave física ou trocar de aparelho.",
                      "As there is no password, there is nothing to guess from a copy of the file. In exchange, the Recovery Key is the only way out if you lose the security key or change devices."
                    )}
              </p>
            </div>
          )}

          {mode === "password" && (
            <div className="space-y-3 pt-1">
              <div>
                <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                  {t("Senha-Mestra", "Master Password")}
                </label>
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder={t("Digite uma senha forte...", "Enter a strong password...")}
                  className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm focus:outline-none focus:ring-2 focus:ring-amber-400"
                />
                <PasswordStrengthMeter password={password} />
              </div>
              <div>
                <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                  {t("Confirmar Senha-Mestra", "Confirm Master Password")}
                </label>
                <input
                  type="password"
                  value={confirm}
                  onChange={(e) => setConfirm(e.target.value)}
                  placeholder={t("Repita a senha...", "Repeat password...")}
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
              {t("Cancelar", "Cancel")}
            </button>
            <button
              type="submit"
              disabled={busy}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] shadow-sm disabled:opacity-50"
            >
              {busy ? t("Criando cofre...", "Creating vault...") : t("Criar Cofre", "Create Vault")}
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
  /** The vault has no password: the key is the only way in besides the methods added next. */
  passwordless?: boolean;
  /** A new key that replaced the one the vault had. */
  replaced?: boolean;
  /** The key belongs to a new vault that has just taken the place of `oldVaultName`. */
  keyReplaced?: { oldVaultName: string };
  isMobile?: boolean;
  onConfirm: () => void;
}

export const RecoveryKeyModal: React.FC<RecoveryKeyModalProps> = ({
  vaultName,
  recoveryKey,
  passwordless = false,
  replaced = false,
  keyReplaced,
  isMobile = false,
  onConfirm,
}) => {
  const { t, locale } = useI18n();
  // The key is shown once and must be confirmed: Android's Back does not dismiss it
  useAndroidBack(true, () => false);
  const [copied, setCopied] = useState(false);
  const [savedCheck, setSavedCheck] = useState(false);

  const handleCopy = async () => {
    await navigator.clipboard.writeText(recoveryKey);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-lg max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center gap-2 px-5 py-3.5 bg-amber-200 border-b border-amber-400/50 text-[#422006] font-bold">
          <ShieldAlert className="w-5 h-5" />
          <span>
            {keyReplaced
              ? t("Guarde a Chave de Recuperação do cofre novo", "Save the new vault's Recovery Key")
              : replaced
              ? t("Guarde sua nova Chave de Recuperação", "Save your new Recovery Key")
              : t("Guarde sua Chave de Recuperação", "Save your Recovery Key")}{" "}
            — {vaultName}
          </span>
        </div>

        <div className="p-5 space-y-4">
          {keyReplaced && (
            <div className="p-2.5 rounded-lg bg-amber-50 border border-amber-300 text-xs text-[#422006] leading-relaxed space-y-1.5">
              <p>
                {t(
                  `O cofre novo já está aberto, com chave nova. O anterior ficou na lista como "${keyReplaced.oldVaultName}", só para conferência: ele não aceita mais alterações.`,
                  `The new vault is already open, with a new key. The previous one stays in the list as "${keyReplaced.oldVaultName}", only to be checked: it takes no more changes.`
                )}
              </p>
              <p className="font-semibold">{t("O que falta fazer:", "What is left to do:")}</p>
              <ul className="list-disc pl-4 space-y-0.5">
                <li>
                  {t(
                    "ligar a sincronização no cofre novo e trazê-lo nos outros aparelhos;",
                    "turn on sync in the new vault and bring it to the other devices;"
                  )}
                </li>
                <li>
                  {t(
                    "cadastrar de novo as outras formas de abrir (arquivo-chave, chave física, biometria);",
                    "add the other ways to open again (keyfile, security key, biometrics);"
                  )}
                </li>
                <li>
                  {t(
                    "depois de conferir o cofre novo, apagar o antigo, as cópias dele na nuvem e os backups antigos;",
                    "once you have checked the new vault, delete the old one, its copies in the cloud and old backups;"
                  )}
                </li>
                <li>
                  {t(
                    "se as notas guardavam senhas ou outros segredos, trocá-los também: o que já foi copiado continua legível.",
                    "if the notes held passwords or other secrets, change those too: what was already copied stays readable."
                  )}
                </li>
              </ul>
            </div>
          )}
          {replaced && (
            <p className="p-2.5 rounded-lg bg-amber-50 border border-amber-300 text-xs text-[#422006] leading-relaxed">
              {t(
                "A chave anterior deixou de abrir o cofre neste aparelho, e deixa de abrir nos outros assim que eles sincronizarem. Descarte as cópias dela.",
                "The previous key no longer opens the vault on this device, and stops opening it on the others once they sync. Discard its copies."
              )}
            </p>
          )}
          <p className={`text-sm text-[#44403c] leading-relaxed ${passwordless ? "hidden" : ""}`}>
            {locale === "pt-BR" ? (
              <>
                Como o <strong>A Note</strong> usa criptografia <em>zero-knowledge</em>, se você
                esquecer sua senha-mestra, <strong>apenas esta chave</strong> pode recuperar suas
                notas e anexos. Ela não será exibida novamente.
              </>
            ) : (
              <>
                Because <strong>A Note</strong> uses <em>zero-knowledge</em> encryption, if you
                forget your master password, <strong>only this key</strong> can recover your notes
                and attachments. It will not be shown again.
              </>
            )}
          </p>

          <div className="p-4 rounded-lg bg-[#fffbeb] border-2 border-dashed border-amber-400 flex items-center justify-between gap-3">
            <code className="text-sm font-mono font-bold tracking-wider text-[#422006] select-all break-words">
              {recoveryKey}
            </code>
            <button
              onClick={handleCopy}
              className="px-3 py-1.5 rounded-md bg-amber-400 hover:bg-amber-500 text-[#422006] text-xs font-bold flex items-center gap-1.5 shrink-0"
            >
              {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
              {copied ? t("Copiado!", "Copied!") : t("Copiar", "Copy")}
            </button>
          </div>

          {passwordless && (
            <p className="text-sm text-[#44403c] leading-relaxed">
              {isMobile
                ? t(
                    "Este cofre não tem senha. Se você perder a chave física, reinstalar o app, cadastrar uma digital nova ou trocar de aparelho, esta chave é a única forma de abrir o cofre. Ela não será exibida de novo: guarde-a fora deste aparelho.",
                    "This vault has no password. If you lose the security key, reinstall the app, enroll a new fingerprint or change devices, this key is the only way to open the vault. It will not be shown again: keep it outside this device."
                  )
                : t(
                    "Este cofre não tem senha. Se você perder a chave física, reinstalar o Windows ou trocar de aparelho, esta chave é a única forma de abrir o cofre. Ela não será exibida de novo: guarde-a fora deste aparelho.",
                    "This vault has no password. If you lose the security key, reinstall Windows or change devices, this key is the only way to open the vault. It will not be shown again: keep it outside this device."
                  )}
            </p>
          )}

          <label className="flex items-start gap-2.5 text-xs text-[#44403c] cursor-pointer">
            <input
              type="checkbox"
              checked={savedCheck}
              onChange={(e) => setSavedCheck(e.target.checked)}
              className="mt-0.5 accent-amber-600"
            />
            <span>
              {t(
                "Já anotei ou guardei esta chave de recuperação em um local seguro (gerenciador de senhas, papel ou pendrive).",
                "I have written down or saved this recovery key in a safe place (password manager, paper, or USB drive)."
              )}
            </span>
          </label>

          <div className="flex justify-end pt-1">
            <button
              onClick={onConfirm}
              disabled={!savedCheck}
              className="px-5 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-40"
            >
              {passwordless && !replaced
                ? t("Continuar", "Continue")
                : t("Continuar para o Cofre", "Continue to Vault")}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};

interface PasswordlessSetupModalProps {
  vaultId: string;
  vaultName: string;
  isMobile: boolean;
  onDone: () => void;
}

/** Second step of a vault created without a password: adding the method used day to day. */
export const PasswordlessSetupModal: React.FC<PasswordlessSetupModalProps> = ({
  vaultId,
  vaultName,
  isMobile,
  onDone,
}) => {
  const { t } = useI18n();
  // The vault needs a way in chosen on purpose: Android's Back does not skip this step
  useAndroidBack(true, () => false);
  const [caps, setCaps] = useState<AuthCapabilities | null>(null);
  const [busy, setBusy] = useState<"hello" | "fido2" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [added, setAdded] = useState<string[]>([]);

  useEffect(() => {
    api.getAuthCapabilities().then(setCaps).catch(() => setCaps(null));
  }, []);

  const enroll = async (kind: "hello" | "fido2") => {
    setError(null);
    setBusy(kind);
    try {
      const info =
        kind === "hello"
          ? await api.enrollWindowsHelloSlot(vaultId, null)
          : await api.enrollFido2Slot(vaultId, null, true);
      setAdded((list) => [...list, info.label]);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(null);
    }
  };

  const helloName = isMobile
    ? t("Biometria deste aparelho", "This device's biometrics")
    : t("Windows Hello deste PC", "Windows Hello on this PC");

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 backdrop-blur-[2px] p-4">
      <div className="w-full max-w-lg max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center gap-2 px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50 text-[#422006] font-bold">
          <KeyRound className="w-5 h-5" />
          <span>
            {t("Como abrir o cofre no dia a dia", "How to open the vault day to day")} — {vaultName}
          </span>
        </div>

        <div className="p-5 space-y-3.5">
          <p className="text-xs text-[#44403c] leading-relaxed">
            {t(
              "Cadastre pelo menos um método. Você pode cadastrar mais de um agora e outros depois (inclusive arquivo-chave ou uma senha) em Configurações > Proteção.",
              "Add at least one method. You can add more than one now and others later (including a keyfile or a password) in Settings > Protection."
            )}
          </p>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            {(!isMobile || caps?.fido2Available) && (
              <button
                type="button"
                disabled={busy !== null || (caps !== null && !caps.fido2Available)}
                onClick={() => void enroll("fido2")}
                className="p-3 rounded-lg bg-white border border-[#d6cfc2] hover:bg-violet-50 text-left disabled:opacity-45"
              >
                <div className="flex items-center gap-1.5 text-xs font-bold text-violet-900">
                  <Usb className="w-4 h-4 text-violet-600" />
                  {busy === "fido2"
                    ? isMobile
                      ? t("Siga as instruções na tela...", "Follow the on-screen prompts...")
                      : t("Siga as janelas do Windows...", "Follow the Windows prompts...")
                    : t("Chave física (YubiKey / FIDO2)", "Security key (YubiKey / FIDO2)")}
                </div>
                <p className="text-[11px] text-[#57534e] mt-1">
                  {isMobile
                    ? t(
                        "Por NFC ou USB. A mesma chave abre o cofre no Windows e em outros celulares.",
                        "Over NFC or USB. The same key opens the vault on Windows and other phones."
                      )
                    : t(
                        "Funciona em qualquer PC com Windows. O Windows pede a chave duas vezes no cadastro.",
                        "Works on any Windows PC. Windows asks for the key twice when registering."
                      )}
                </p>
              </button>
            )}
            <button
              type="button"
              disabled={busy !== null || (caps !== null && !caps.windowsHelloAvailable)}
              onClick={() => void enroll("hello")}
              className="p-3 rounded-lg bg-white border border-[#d6cfc2] hover:bg-emerald-50 text-left disabled:opacity-45"
            >
              <div className="flex items-center gap-1.5 text-xs font-bold text-emerald-900">
                <Fingerprint className="w-4 h-4 text-emerald-600" />
                {busy === "hello" ? t("Aguardando...", "Waiting...") : helloName}
              </div>
              <p className="text-[11px] text-[#57534e] mt-1">
                {t(
                  "Só neste aparelho. Em outro, o primeiro acesso é pela Chave de Recuperação ou pela chave física.",
                  "This device only. On another one, the first access is by Recovery Key or security key."
                )}
              </p>
            </button>
          </div>

          {added.length > 0 && (
            <div className="p-2.5 rounded-lg bg-emerald-50 border border-emerald-200 text-xs text-emerald-800">
              {t("Cadastrado: ", "Added: ")}
              {added.join(", ")}
            </div>
          )}
          {error && (
            <div className="p-2.5 rounded-lg bg-rose-50 border border-rose-200 text-xs text-rose-700">
              {error}
            </div>
          )}
          {added.length === 0 && (
            <p className="text-[11px] text-amber-800">
              {t(
                "Sem nenhum método cadastrado, o cofre só abre digitando a Chave de Recuperação.",
                "With no method added, the vault only opens by typing the Recovery Key."
              )}
            </p>
          )}

          <div className="flex justify-end pt-1">
            <button
              onClick={onDone}
              disabled={busy !== null}
              className={`px-5 py-2 rounded-lg text-xs font-bold disabled:opacity-40 ${
                added.length > 0
                  ? "bg-[#eab308] hover:bg-[#ca8a04] text-[#422006]"
                  : "text-[#57534e] hover:bg-stone-200/70"
              }`}
            >
              {added.length > 0
                ? t("Concluir", "Done")
                : t("Cadastrar depois", "Add later")}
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
  const { t, locale } = useI18n();
  useAndroidBack(true, () => (busy ? false : onClose()));
  const [name, setName] = useState("");
  const [folderPath, setFolderPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePick = async () => {
    const picked = await pickFolderDialog(
      t("Selecione a pasta que contém vault.snote", "Select the folder containing vault.snote")
    );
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
      setError(
        t(
          "Escolha a pasta onde está o arquivo vault.snote.",
          "Choose the folder containing the vault.snote file."
        )
      );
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
      <div className="w-full max-w-md max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <FolderOpen className="w-5 h-5" />
            <span>{t("Abrir pasta de cofre neste computador", "Open a vault folder on this computer")}</span>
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
            {locale === "pt-BR" ? (
              <>
                Aponte para uma pasta local (ou sincronizada pelo Google Drive / OneDrive) que já
                contenha um arquivo <code>vault.snote</code>.
              </>
            ) : (
              <>
                Point to a local folder (or one synced by Google Drive / OneDrive) that already
                contains a <code>vault.snote</code> file.
              </>
            )}
          </p>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              {t("Pasta do Cofre", "Vault Folder")}
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={folderPath}
                onChange={(e) => setFolderPath(e.target.value)}
                placeholder={t(
                  "C:\\Users\\...\\OneDrive\\MeuCofre",
                  "C:\\Users\\...\\OneDrive\\MyVault"
                )}
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono focus:outline-none focus:ring-2 focus:ring-amber-400"
              />
              <button
                type="button"
                onClick={handlePick}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5"
              >
                <FolderOpen className="w-4 h-4 text-amber-700" />
                {t("Procurar", "Browse")}
              </button>
            </div>
          </div>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              {t("Apelido no App", "App Nickname")}
            </label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("Ex.: Cofre OneDrive", "e.g.: OneDrive Vault")}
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
              {t("Cancelar", "Cancel")}
            </button>
            <button
              type="submit"
              disabled={busy}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006]"
            >
              {busy ? t("Abrindo...", "Opening...") : t("Adicionar Cofre", "Add Vault")}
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
  isMobile?: boolean;
  onUnlocked: (summary: VaultSummary) => void;
}

export const UnlockVaultView: React.FC<UnlockVaultViewProps> = ({
  vault,
  isModern,
  isMobile = false,
  onUnlocked,
}) => {
  const { t, locale } = useI18n();
  const [secret, setSecret] = useState("");
  const [keyfilePath, setKeyfilePath] = useState<string | null>(null);
  const [busyMode, setBusyMode] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const hasKeyfile = vault.keySlotKinds.includes("keyfile");
  const hasWindowsHello = Boolean(vault.hasLocalBiometricSlot);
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
    const picked = await pickOpenFileDialog(
      t(
        "Selecionar Arquivo-Chave (.skey ou arquivo vinculado)",
        "Select Keyfile (.skey or linked file)"
      )
    );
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
  const pickedKeyfileLabel = usePickedFileLabel(keyfilePath ?? "");
  const keyfileBasename = keyfilePath
    ? isContentUri(keyfilePath)
      ? pickedKeyfileLabel
      : keyfilePath.split(/[/\\]/).filter(Boolean).pop() ?? keyfilePath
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
              {isMobile
                ? vault.cloudSync
                  ? `${vault.cloudSync.provider === "googleDrive" ? "Google Drive" : "OneDrive"} · ${vault.cloudSync.remoteFolderName}`
                  : t("Armazenamento seguro do aparelho", "Secure device storage")
                : vault.path}
            </p>
          </div>
        </div>

        {!vault.existsOnDisk ? (
          <div className="p-3 rounded-lg bg-rose-500/15 border border-rose-500/30 text-xs">
            {locale === "pt-BR" ? (
              <>
                Arquivo <code>vault.snote</code> não encontrado nessa pasta. Verifique se o Drive /
                OneDrive terminou de sincronizar.
              </>
            ) : (
              <>
                File <code>vault.snote</code> not found in this folder. Check whether Drive /
                OneDrive has finished syncing.
              </>
            )}
          </div>
        ) : (
          <form onSubmit={handleUnlockPasswordOrKeyfile} className="space-y-3.5">
            {vault.encrypted ? (
              <>
                <div>
                  <label className="block text-xs font-semibold mb-1 opacity-85">
                    {keyfilePath
                      ? has2faKeyfile
                        ? t(
                            "Senha do arquivo-chave (a que foi combinada com ele, não a senha-mestra)",
                            "Keyfile password (the one combined with it, not the master password)"
                          )
                        : t(
                            "Senha do arquivo-chave (deixe vazio se ele não tiver senha)",
                            "Keyfile password (leave blank if it has none)"
                          )
                      : vault.keySlotKinds.includes("password")
                      ? t(
                          "Senha-Mestra ou Chave de Recuperação (ANOTE-...)",
                          "Master Password or Recovery Key (ANOTE-...)"
                        )
                      : t("Chave de Recuperação (ANOTE-...)", "Recovery Key (ANOTE-...)")}
                  </label>
                  <input
                    type="password"
                    value={secret}
                    onChange={(e) => setSecret(e.target.value)}
                    placeholder={
                      keyfilePath
                        ? t(
                            "Digite a senha combinada com o arquivo (ou deixe vazio se ele não tiver senha)...",
                            "Enter the password combined with the file (or leave blank if it has none)..."
                          )
                        : vault.keySlotKinds.includes("password")
                        ? t(
                            "Digite a senha ou a Chave de Recuperação...",
                            "Enter the password or the Recovery Key..."
                          )
                        : t("Digite a Chave de Recuperação...", "Enter the Recovery Key...")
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
                        {keyfileBasename
                          ? t(`Chave: ${keyfileBasename}`, `Key: ${keyfileBasename}`)
                          : t("Usar Arquivo-Chave (.skey)", "Use Keyfile (.skey)")}
                      </span>
                    </button>
                    {keyfilePath && (
                      <button
                        type="button"
                        onClick={() => setKeyfilePath(null)}
                        title={t("Remover arquivo-chave selecionado", "Remove selected keyfile")}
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
                    <KeyRound className="w-3 h-3" />{" "}
                    {vault.keySlotKinds.includes("password")
                      ? t("Senha + Chave de Recuperação", "Password + Recovery Key")
                      : t("Chave de Recuperação", "Recovery Key")}
                  </span>
                  {hasKeyfile && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                      <FileKey2 className="w-3 h-3" /> {t("Arquivo-Chave", "Keyfile")}
                    </span>
                  )}
                  {hasWindowsHello && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-black/10">
                      <Fingerprint className="w-3 h-3" />{" "}
                      {isMobile ? t("Biometria", "Biometrics") : "Windows Hello"}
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
              <p className="text-xs opacity-85">
                {t(
                  "Este cofre está configurado sem senha.",
                  "This vault is configured without a password."
                )}
              </p>
            )}

            {error && (
              <div
                className={`p-2.5 rounded-lg border text-xs font-medium ${
                  isModern
                    ? "bg-rose-500/20 border-rose-400/40 text-rose-100"
                    : "bg-rose-50 border-rose-300 text-rose-900"
                }`}
              >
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
                ? t("Derivando chave (Argon2id)...", "Deriving key (Argon2id)...")
                : keyfilePath
                ? t("Destravar com Arquivo-Chave", "Unlock with Keyfile")
                : t("Destravar Cofre", "Unlock Vault")}
            </button>

            {/* Quick 1-click hardware / biometric unlock buttons */}
            {vault.encrypted && (hasWindowsHello || hasFido2) && (
              <div className="pt-2 border-t border-current/15 grid grid-cols-1 gap-2">
                {hasWindowsHello && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleUnlockWindowsHello()}
                    className={`w-full py-2.5 sm:py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 border transition disabled:opacity-50 ${
                      isModern
                        ? "bg-emerald-500/20 hover:bg-emerald-500/30 border-emerald-400/40 text-emerald-100"
                        : "bg-emerald-700 hover:bg-emerald-800 border-emerald-900/20 text-white"
                    }`}
                  >
                    <Fingerprint className="w-4 h-4" />
                    {busyMode === "hello"
                      ? isMobile
                        ? t("Aguardando Biometria...", "Waiting for Biometrics...")
                        : t("Aguardando Windows Hello...", "Waiting for Windows Hello...")
                      : isMobile
                      ? t("Desbloquear com Biometria", "Unlock with Biometrics")
                      : t("Desbloquear com Windows Hello", "Unlock with Windows Hello")}
                  </button>
                )}

                {hasFido2 && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleUnlockFido2()}
                    className={`w-full py-2.5 sm:py-2 px-3 rounded-lg text-xs font-bold flex items-center justify-center gap-2 border transition disabled:opacity-50 ${
                      isModern
                        ? "bg-violet-500/20 hover:bg-violet-500/30 border-violet-400/40 text-violet-100"
                        : "bg-violet-700 hover:bg-violet-800 border-violet-900/20 text-white"
                    }`}
                  >
                    <Usb className="w-4 h-4" />
                    {busyMode === "fido2"
                      ? isMobile
                        ? t("Encoste ou conecte a chave...", "Hold up or plug in the key...")
                        : t("Toque sua chave FIDO2 / YubiKey...", "Touch your FIDO2 / YubiKey...")
                      : t("Desbloquear com FIDO2 / YubiKey", "Unlock with FIDO2 / YubiKey")}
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
  isMobile?: boolean;
  onClose: () => void;
  onRestored: (report: BackupImportReport) => void;
}

export const ImportBackupModal: React.FC<ImportBackupModalProps> = ({
  defaultDir,
  isMobile = false,
  onClose,
  onRestored,
}) => {
  const { t, locale } = useI18n();
  // Android's Back closes it, unless it is restoring
  useAndroidBack(true, () => (busy ? false : onClose()));
  const [backupPath, setBackupPath] = useState("");
  const backupLabel = usePickedFileLabel(backupPath);
  const [manifest, setManifest] = useState<BackupManifest | null>(null);
  const [customName, setCustomName] = useState("");
  const [targetFolder, setTargetFolder] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handlePickBackup = async () => {
    setError(null);
    const picked = await pickOpenFileDialog(
      t("Selecionar arquivo de backup (.sbackup)", "Select backup file (.sbackup)"),
      [{ name: t("Backup A Note (.sbackup)", "A Note Backup (.sbackup)"), extensions: ["sbackup"] }]
    );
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
    const picked = await pickFolderDialog(
      t(
        "Escolher pasta vazia de destino para restaurar o cofre",
        "Choose an empty destination folder to restore the vault"
      )
    );
    if (picked) setTargetFolder(picked);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!backupPath.trim()) {
      setError(t("Selecione um arquivo .sbackup primeiro.", "Please select a .sbackup file first."));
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
      <div className="w-full max-w-md max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50">
          <div className="flex items-center gap-2 font-bold text-[#422006]">
            <Archive className="w-5 h-5" />
            <span>{t("Restaurar Backup (.sbackup)", "Restore Backup (.sbackup)")}</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md hover:bg-black/10 text-[#422006]">
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="p-5 space-y-4">
          <p className="text-xs text-[#57534e]">
            {locale === "pt-BR" ? (
              <>
                Valida a integridade SHA-256 do backup e restaura <code>vault.snote</code> + todos
                os anexos cifrados em uma pasta local.
              </>
            ) : (
              <>
                Validates the backup&apos;s SHA-256 integrity and restores <code>vault.snote</code>{" "}
                + all encrypted attachments into a local folder.
              </>
            )}
          </p>

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              {t("Arquivo de Backup (.sbackup)", "Backup File (.sbackup)")}
            </label>
            <div className="flex gap-2">
              <input
                type="text"
                value={backupLabel}
                readOnly
                placeholder={t("Selecione um arquivo .sbackup...", "Select a .sbackup file...")}
                className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono"
              />
              <button
                type="button"
                onClick={() => void handlePickBackup()}
                className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
              >
                <HardDriveDownload className="w-4 h-4 text-amber-700" />
                {t("Escolher", "Choose")}
              </button>
            </div>
          </div>

          {manifest && (
            <div className="p-3 rounded-lg bg-emerald-50 border border-emerald-200 text-xs space-y-1 text-emerald-950">
              <div className="font-bold flex items-center justify-between">
                <span>
                  {t("Cofre:", "Vault:")} {manifest.vaultName}
                </span>
                <span className="px-2 py-0.5 rounded-full bg-white border border-emerald-300 text-[10px]">
                  {manifest.encrypted ? t("Criptografado", "Encrypted") : t("Aberto", "Open")}
                </span>
              </div>
              <div className="text-[11px] opacity-85">
                {manifest.blobHashes.length} {t("anexo(s)", "attachment(s)")} ·{" "}
                {t("Criado em", "Created on")} {new Date(manifest.createdAt).toLocaleString(locale)}
              </div>
            </div>
          )}

          <div>
            <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
              {t("Nome do Cofre Restaurado", "Restored Vault Name")}
            </label>
            <input
              type="text"
              value={customName}
              onChange={(e) => setCustomName(e.target.value)}
              placeholder={t("Nome exibido no aplicativo...", "Display name in the app...")}
              className="w-full px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-sm"
            />
          </div>

          {/* No folder picker on Android (see CreateVaultModal): the restored vault goes to the
              app's internal storage. */}
          {!isMobile && (
            <div>
              <label className="block text-xs font-semibold uppercase tracking-wide text-[#57534e] mb-1">
                {t("Pasta de Destino (opcional)", "Destination Folder (optional)")}
              </label>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={targetFolder}
                  onChange={(e) => setTargetFolder(e.target.value)}
                  placeholder={`${defaultDir}\\${customName.trim() || t("Restaurado", "Restored")}`}
                  className="flex-1 px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] text-xs font-mono"
                />
                <button
                  type="button"
                  onClick={() => void handlePickFolder()}
                  className="px-3 py-2 rounded-lg bg-white border border-[#d6cfc2] hover:bg-amber-50 text-xs font-medium flex items-center gap-1.5 shrink-0"
                >
                  <FolderOpen className="w-4 h-4 text-amber-700" />
                  {t("Pasta", "Folder")}
                </button>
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
              {t("Cancelar", "Cancel")}
            </button>
            <button
              type="submit"
              disabled={busy || !backupPath}
              className="px-4 py-2 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-50"
            >
              {busy ? t("Restaurando...", "Restoring...") : t("Restaurar Cofre", "Restore Vault")}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};

interface DeleteVaultModalProps {
  vault: VaultSummary;
  /** On a phone there is no "Open a vault folder" and no floating sticky notes. */
  isMobile?: boolean;
  onClose: () => void;
  onDeleted: (report: RemoveVaultReport) => void;
}

export const DeleteVaultModal: React.FC<DeleteVaultModalProps> = ({
  vault,
  isMobile = false,
  onClose,
  onDeleted,
}) => {
  const { t, locale } = useI18n();
  // Android's Back closes it, unless it is deleting
  useAndroidBack(true, () => (busy ? false : onClose()));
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
      <div className="w-full max-w-lg max-h-full overflow-x-hidden overflow-y-auto rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl">
        <div className="flex items-center justify-between px-5 py-3.5 bg-rose-100 border-b border-rose-300/70">
          <div className="flex items-center gap-2 font-bold text-rose-950">
            <Trash2 className="w-5 h-5 text-rose-700" />
            <span>{t("Remover / Excluir Cofre", "Remove / Delete Vault")}</span>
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
              {t("Pasta local:", "Local folder:")} {vault.path}
            </div>
            {vault.cloudSync && (
              <div className="text-[11px] text-sky-800 flex items-center gap-1.5 pt-0.5">
                <Cloud className="w-3.5 h-3.5 shrink-0" />
                <span>
                  {t(
                    `Vinculado ao ${cloudProviderLabel} · Pasta:`,
                    `Linked to ${cloudProviderLabel} · Folder:`
                  )}{" "}
                  <strong>A Note/{vault.cloudSync.remoteFolderName}</strong>
                </span>
              </div>
            )}
          </div>

          <p className="text-xs text-[#57534e] leading-relaxed">
            {isMobile ? (
              locale === "pt-BR" ? (
                <>
                  Por padrão, esta ação apenas <strong>remove o cofre da lista</strong> do aplicativo.
                  Os arquivos continuam no armazenamento do app, mas o celular não reabre uma pasta:
                  para ter o cofre aqui de novo, traga-o da nuvem, de um computador pareado ou de um
                  backup, pelo botão + da lista de cofres.
                </>
              ) : (
                <>
                  By default, this action only <strong>removes the vault from the app list</strong>.
                  Its files stay in the app's storage, but the phone cannot reopen a folder: to have
                  the vault here again, bring it from the cloud, from a paired computer or from a
                  backup, with the + button of the vault list.
                </>
              )
            ) : locale === "pt-BR" ? (
              <>
                Por padrão, esta ação apenas <strong>remove o cofre da lista</strong> do aplicativo
                e fecha seus Post-its flutuantes. Seus arquivos permanecem intactos e podem ser
                reabertos depois em <em>Adicionar cofre &gt; Abrir pasta de cofre neste computador</em>.
              </>
            ) : (
              <>
                By default, this action only <strong>removes the vault from the app list</strong>{" "}
                and closes its floating sticky notes. Your files remain intact and can be reopened
                later via <em>Add vault &gt; Open a vault folder on this computer</em>.
              </>
            )}
          </p>

          <div className="space-y-2.5">
            <div className="text-[11px] font-bold uppercase tracking-wider text-[#57534e]">
              {t("Opções extras de exclusão permanente", "Extra permanent deletion options")}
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
                  {t("Excluir arquivos do cofre em disco", "Delete vault files on disk")}
                </div>
                <p className="text-[11px] text-[#78716c] leading-relaxed">
                  {vault.existsOnDisk
                    ? t(
                        "Apaga permanentemente vault.snote e os anexos (blobs/*.sblob) da pasta local. A pasta só é removida se ficar vazia (outros arquivos pessoais não são tocados).",
                        "Permanently deletes vault.snote and attachments (blobs/*.sblob) from the local folder. The folder is only removed if it becomes empty (other personal files are untouched)."
                      )
                    : t(
                        "Nenhum arquivo vault.snote encontrado nesta pasta local no momento.",
                        "No vault.snote file found in this local folder right now."
                      )}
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
                    ? t(
                        `Excluir arquivos do cofre na nuvem (${cloudProviderLabel})`,
                        `Delete vault files in the cloud (${cloudProviderLabel})`
                      )
                    : t("Excluir arquivos do cofre na nuvem", "Delete vault files in the cloud")}
                </div>
                <p className="text-[11px] text-[#78716c] leading-relaxed">
                  {hasCloud
                    ? t(
                        `Apaga vault.snote e blobs/*.sblob na pasta "${vault.cloudSync!.remoteFolderName}" do ${cloudProviderLabel} (e remove a pasta remota se ficar vazia). Requer internet e conta conectada.`,
                        `Deletes vault.snote and blobs/*.sblob in the "${vault.cloudSync!.remoteFolderName}" folder on ${cloudProviderLabel} (and removes the remote folder if empty). Requires internet and a connected account.`
                      )
                    : t(
                        "Este cofre não está vinculado ao Google Drive nem ao OneDrive.",
                        "This vault is not linked to Google Drive or OneDrive."
                      )}
                </p>
              </div>
            </label>
          </div>

          {isDestructive && (
            <div className="p-3 rounded-lg bg-rose-50 border border-rose-300 space-y-2.5">
              <div className="flex items-start gap-2 text-xs text-rose-800">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-rose-600" />
                <span>
                  {locale === "pt-BR" ? (
                    <>
                      <strong>Atenção:</strong> a exclusão de arquivos{" "}
                      {deleteLocal && deleteCloud
                        ? "em disco e na nuvem"
                        : deleteLocal
                        ? "em disco"
                        : "na nuvem"}{" "}
                      não pode ser desfeita pelo aplicativo. Digite o nome do cofre{" "}
                      <strong>{vault.name}</strong> para confirmar:
                    </>
                  ) : (
                    <>
                      <strong>Warning:</strong> deleting files{" "}
                      {deleteLocal && deleteCloud
                        ? "on disk and in the cloud"
                        : deleteLocal
                        ? "on disk"
                        : "in the cloud"}{" "}
                      cannot be undone by the app. Type the vault name{" "}
                      <strong>{vault.name}</strong> to confirm:
                    </>
                  )}
                </span>
              </div>
              <input
                type="text"
                value={confirmName}
                onChange={(e) => setConfirmName(e.target.value)}
                disabled={busy}
                placeholder={t(
                  `Digite "${vault.name}" para confirmar...`,
                  `Type "${vault.name}" to confirm...`
                )}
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
              {t("Cancelar", "Cancel")}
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
                  ? t("Excluindo na nuvem...", "Deleting in cloud...")
                  : t("Excluindo...", "Deleting...")
                : isDestructive
                ? t("Excluir Permanentemente", "Delete Permanently")
                : t("Remover da Lista", "Remove from List")}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};
