import React, { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Globe,
  Info,
  KeyRound,
  Keyboard,
  Lock,
  Monitor,
  Palette,
  PanelRight,
  Plus,
  RefreshCw,
  RotateCcw,
  Settings,
  ShieldCheck,
  Trash2,
  Type,
  Users,
  X,
} from "lucide-react";
import { api } from "../api";
import { detectSystemLang, useI18n } from "../i18n";
import { AboutTab } from "./AboutTab";
import { AccountsTab } from "./AccountsTab";
import { ProtectionTab } from "./ProtectionTab";
import { VaultBackupTab } from "./VaultBackupTab";
import { VaultSyncTab } from "./VaultSyncTab";
import {
  DEFAULT_SETTINGS,
  NOTE_COLORS,
  type AppLanguage,
  type AppSettings,
  type CustomColor,
  type SaveSettingsResponse,
  type ShortcutActionStatus,
  type ThemePreset,
  type VaultSummary,
} from "../types";

export type SettingsTab =
  // The open vault
  | "sync"
  | "backup"
  | "protection"
  // The app
  | "appearance"
  | "dock"
  | "startup"
  | "shortcuts"
  | "accounts"
  | "about";

/** Tabs about the open vault: everything on them applies at once. */
const VAULT_TABS: SettingsTab[] = ["sync", "backup", "protection"];
/** Tabs with nothing waiting for "Save Settings". */
const NO_SAVE_TABS: SettingsTab[] = [...VAULT_TABS, "accounts", "about"];
/** Tabs about Windows only. */
const DESKTOP_TABS: SettingsTab[] = ["dock", "startup", "shortcuts"];

interface SettingsModalProps {
  settings: AppSettings;
  activeVault: VaultSummary | null;
  vaults: VaultSummary[];
  initialTab?: SettingsTab;
  isMobile?: boolean;
  onSaveSettings: (next: AppSettings) => Promise<SaveSettingsResponse>;
  /** On a phone: opens on the list of sections instead of on `initialTab`. */
  startOnMenu?: boolean;
  /** Remembers the tab, so the next time Settings opens on it. */
  onTabChange?: (tab: SettingsTab) => void;
  /** Makes another vault the open one, as choosing it in the sidebar does. */
  onSelectVault: (vaultId: string) => void;
  onEncryptionEnabled: (vault: VaultSummary, recoveryKey: string, passwordless: boolean) => void;
  onRecoveryKeyRegenerated: (vault: VaultSummary, recoveryKey: string) => void;
  onVaultsChanged: (preferredVaultId?: string) => void;
  onOpenImportBackupModal: () => void;
  onClose: () => void;
}

type ShortcutActionKey = "toggleBoard" | "quickNote" | "lockAll";

function keyEventToAccelerator(e: React.KeyboardEvent): string | null {
  const key = e.key;
  if (["Control", "Alt", "Shift", "Meta", "OS"].includes(key)) {
    return null;
  }

  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");

  let mainKey = "";
  if (/^F([1-9]|1[0-2])$/i.test(key)) {
    mainKey = key.toUpperCase();
  } else if (key === " ") {
    mainKey = "Space";
  } else if (e.code.startsWith("Key") && e.code.length === 4) {
    mainKey = e.code.slice(3).toUpperCase();
  } else if (e.code.startsWith("Digit") && e.code.length === 6) {
    mainKey = e.code.slice(5);
  } else if (
    ["Enter", "Tab", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown"].includes(
      key
    )
  ) {
    mainKey = key;
  } else if (key.startsWith("Arrow")) {
    mainKey = key.replace("Arrow", "");
  } else if (key.length === 1 && /[a-zA-Z0-9]/.test(key)) {
    mainKey = key.toUpperCase();
  } else {
    return null;
  }

  // Require at least one modifier unless it's a function key F1-F12
  if (mods.length === 0 && !/^F([1-9]|1[0-2])$/.test(mainKey)) {
    return null;
  }

  return [...mods, mainKey].join("+");
}

function normalizeHex(raw: string): string | null {
  const clean = raw.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{6}$/.test(clean)) {
    return `#${clean.toLowerCase()}`;
  }
  return null;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  settings,
  activeVault,
  vaults,
  initialTab = "sync",
  isMobile = false,
  onSaveSettings,
  startOnMenu = true,
  onTabChange,
  onSelectVault,
  onEncryptionEnabled,
  onRecoveryKeyRegenerated,
  onVaultsChanged,
  onOpenImportBackupModal,
  onClose,
}) => {
  const { t, colorLabel, setPreviewLanguage } = useI18n();
  const safeInitialTab: SettingsTab =
    isMobile && DESKTOP_TABS.includes(initialTab) ? "appearance" : initialTab;
  const [tab, setTabState] = useState<SettingsTab>(safeInitialTab);
  const bodyRef = useRef<HTMLDivElement>(null);
  /** On a phone the sections are a list, and each one opens on the whole screen. */
  const [phoneMenu, setPhoneMenu] = useState(isMobile && startOnMenu);
  /** A history entry stands for the open section, so Android's Back returns to the list. */
  const sectionInHistory = useRef(false);

  // Each tab starts at its top, not where the previous one was scrolled to
  useEffect(() => {
    if (bodyRef.current) bodyRef.current.scrollTop = 0;
  }, [tab, phoneMenu]);

  useEffect(() => {
    if (!isMobile) return;
    const onPopState = () => {
      if (!sectionInHistory.current) return;
      sectionInHistory.current = false;
      setPhoneMenu(true);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, [isMobile]);

  const setTab = (next: SettingsTab) => {
    setTabState(next);
    onTabChange?.(next);
    if (isMobile) {
      setPhoneMenu(false);
      if (!sectionInHistory.current) {
        window.history.pushState({ anoteSettingsSection: true }, "");
        sectionInHistory.current = true;
      }
    }
  };

  const backToMenu = () => {
    if (sectionInHistory.current) window.history.back();
    else setPhoneMenu(true);
  };

  /** Takes back the history entry of the open section, so Back does not land on nothing. */
  const dropSectionFromHistory = () => {
    if (!sectionInHistory.current) return;
    sectionInHistory.current = false;
    window.history.back();
  };

  // Settings also closes from outside (after encrypting the vault, a new Recovery Key or opening
  // the restore window): the section's history entry goes with it, or Android's Back would be
  // spent on it and seem to do nothing.
  useEffect(() => () => dropSectionFromHistory(), []); // eslint-disable-line react-hooks/exhaustive-deps

  const [draft, setDraft] = useState<AppSettings>({
    ...DEFAULT_SETTINGS,
    ...settings,
    oauth: {
      ...DEFAULT_SETTINGS.oauth,
      ...(settings.oauth ?? {}),
    },
  });

  useEffect(() => {
    return () => {
      setPreviewLanguage(null);
    };
  }, [setPreviewLanguage]);

  const handleClose = () => {
    setPreviewLanguage(null);
    dropSectionFromHistory();
    onClose();
  };

  // Custom color builder
  const [newColorHex, setNewColorHex] = useState("#d9f99d");
  const [newColorLabel, setNewColorLabel] = useState("");
  const [colorErr, setColorErr] = useState<string | null>(null);

  // Shortcuts recorder & conflict statuses
  const [recordingAction, setRecordingAction] = useState<ShortcutActionKey | null>(null);
  const [shortcutStatuses, setShortcutStatuses] = useState<Record<string, ShortcutActionStatus>>(
    {}
  );
  const [saveFeedback, setSaveFeedback] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    api
      .getShortcutStatuses()
      .then((list) => {
        const map: Record<string, ShortcutActionStatus> = {};
        list.forEach((s) => (map[s.action] = s));
        setShortcutStatuses(map);
      })
      .catch(() => {});
  }, []);

  const handleSave = async () => {
    setSaving(true);
    setSaveFeedback(null);
    try {
      const res = await onSaveSettings(draft);
      const map: Record<string, ShortcutActionStatus> = {};
      res.shortcutStatuses.forEach((s) => (map[s.action] = s));
      setShortcutStatuses(map);

      const hasShortcutConflict = res.shortcutStatuses.some((s) => Boolean(s.conflict));
      if (hasShortcutConflict) {
        setTab("shortcuts");
        setSaveFeedback(
          t(
            "Preferências salvas, mas há conflito em um ou mais atalhos globais. Veja o aviso abaixo.",
            "Settings saved, but one or more global shortcuts have a conflict. See details below."
          )
        );
        return;
      }
      if (res.autostartError) {
        setTab("startup");
        setSaveFeedback(res.autostartError);
        return;
      }
      setPreviewLanguage(null);
      dropSectionFromHistory();
      onClose();
    } catch (err) {
      setSaveFeedback(`${t("Erro ao salvar preferências", "Error saving settings")}: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleAutoLockChange = (minutes: number) => {
    setDraft((prev) => ({ ...prev, autoLockMinutes: minutes }));
    void onSaveSettings({ ...settings, autoLockMinutes: minutes }).catch((err) =>
      setSaveFeedback(`${t("Erro ao salvar preferências", "Error saving settings")}: ${String(err)}`)
    );
  };

  const handleAddCustomColor = () => {
    setColorErr(null);
    const hex = normalizeHex(newColorHex);
    if (!hex) {
      setColorErr(
        t("Informe uma cor HEX válida (ex: #d9f99d).", "Enter a valid HEX color (e.g. #d9f99d).")
      );
      return;
    }
    const label = newColorLabel.trim() || hex.toUpperCase();
    const entry: CustomColor = {
      id: `custom-${Date.now().toString(36)}`,
      label,
      hex,
    };
    setDraft((prev) => ({
      ...prev,
      customColors: [...prev.customColors, entry],
    }));
    setNewColorLabel("");
  };

  const handleRemoveCustomColor = (id: string) => {
    setDraft((prev) => ({
      ...prev,
      customColors: prev.customColors.filter((c) => c.id !== id),
    }));
  };

  const handleRecordKeyDown = async (
    action: ShortcutActionKey,
    e: React.KeyboardEvent<HTMLButtonElement>
  ) => {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      setRecordingAction(null);
      return;
    }
    const accel = keyEventToAccelerator(e);
    if (!accel) return;

    const nextShortcuts = {
      ...draft.shortcuts,
      [action]: accel,
      [`${action}Enabled`]: true,
    };
    setDraft((prev) => ({ ...prev, shortcuts: nextShortcuts }));
    setRecordingAction(null);

    try {
      const status = await api.checkShortcutAvailability({
        action,
        accelerator: accel,
        toggleBoard: nextShortcuts.toggleBoardEnabled ? nextShortcuts.toggleBoard : "",
        quickNote: nextShortcuts.quickNoteEnabled ? nextShortcuts.quickNote : "",
        lockAll: nextShortcuts.lockAllEnabled ? nextShortcuts.lockAll : "",
      });
      setShortcutStatuses((prev) => ({ ...prev, [action]: status }));
    } catch {
      // Fallback handled on Save
    }
  };

  const systemLangLabel = detectSystemLang() === "pt" ? "Português (Brasil)" : "English";

  const languages: { id: AppLanguage; label: string; desc: string }[] = [
    {
      id: "auto",
      label: t("Automático (Sistema)", "Automatic (System)"),
      desc: t(`Detectado: ${systemLangLabel}`, `Detected: ${systemLangLabel}`),
    },
    {
      id: "pt-BR",
      label: "Português (Brasil)",
      desc: t("Interface sempre em português", "Always use Portuguese"),
    },
    {
      id: "en",
      label: "English",
      desc: t("Interface sempre em inglês", "Always use English"),
    },
  ];

  const themes: { id: ThemePreset; label: string; desc: string }[] = [
    {
      id: "classic",
      label: t("Post-it Clássico", "Classic Post-it"),
      desc: t("Papel tátil, dobra no canto e cores vivas", "Tactile paper, folded corner, and vibrant colors"),
    },
    {
      id: "minimal",
      label: t("Minimalista", "Minimalist"),
      desc: t("Limpo, neutro e sem distrações", "Clean, neutral, and distraction-free"),
    },
    {
      id: "modern",
      label: t("Moderno (Vidro)", "Modern (Glass)"),
      desc: t("Escuro translúcido estilo Windows 11", "Translucent dark Windows 11 style"),
    },
  ];

  const fonts: { id: AppSettings["fontFamily"]; label: string; sampleClass: string }[] = [
    { id: "sans", label: t("Padrão (Sans)", "Default (Sans)"), sampleClass: "font-sans" },
    { id: "hand", label: t("Manuscrita (Post-it)", "Handwritten (Sticky)"), sampleClass: "font-hand" },
    { id: "mono", label: t("Monoespaçada", "Monospace"), sampleClass: "font-mono" },
  ];

  const shortcutItems: {
    key: ShortcutActionKey;
    enabledKey: "toggleBoardEnabled" | "quickNoteEnabled" | "lockAllEnabled";
    title: string;
    desc: string;
  }[] = [
    {
      key: "toggleBoard",
      enabledKey: "toggleBoardEnabled",
      title: t("Abrir / Ocultar Mural", "Show / Hide Board"),
      desc: t(
        "Alterna a janela principal do A Note de qualquer lugar do Windows",
        "Toggles the main A Note window from anywhere in Windows"
      ),
    },
    {
      key: "quickNote",
      enabledKey: "quickNoteEnabled",
      title: t("Nova Nota Rápida Flutuante", "New Quick Floating Note"),
      desc: t(
        "Cria e abre imediatamente um novo Post-it flutuante pronto para digitar",
        "Immediately creates and opens a new floating sticky note ready for typing"
      ),
    },
    {
      key: "lockAll",
      enabledKey: "lockAllEnabled",
      title: t("Trancar Todos os Cofres", "Lock All Vaults"),
      desc: t(
        "Limpa chaves da RAM e oculta imediatamente os Post-its dos cofres cifrados",
        "Clears keys from RAM and immediately hides sticky notes from encrypted vaults"
      ),
    },
  ];

  type TabItem = {
    id: SettingsTab;
    label: string;
    desc: string;
    icon: React.ComponentType<{ className?: string }>;
  };

  const vaultTabs: TabItem[] = [
    {
      id: "sync",
      label: t("Sincronização", "Sync"),
      desc: t("Nuvem e rede local", "Cloud & local network"),
      icon: RefreshCw,
    },
    {
      id: "backup",
      label: t("Backup", "Backup"),
      desc: t("Arquivo .sbackup", ".sbackup file"),
      icon: Archive,
    },
    {
      id: "protection",
      label: t("Proteção", "Protection"),
      desc: t("Senha e formas de abrir", "Password & ways to open"),
      icon: ShieldCheck,
    },
  ];

  const appTabs: TabItem[] = [
    {
      id: "appearance",
      label: t("Aparência & Idioma", "Appearance & Language"),
      desc: t("Idioma, tema e cores", "Language, theme & colors"),
      icon: Palette,
    },
    {
      id: "dock",
      label: t("Post-its & Borda", "Stickies & Edge Dock"),
      desc: t("Ancoragem e opacidade", "Docking & opacity"),
      icon: PanelRight,
    },
    {
      id: "startup",
      label: t("Inicialização & Bandeja", "Startup & Tray"),
      desc: t("Windows, bandeja e RAM", "Windows, tray & memory"),
      icon: Monitor,
    },
    {
      id: "shortcuts",
      label: t("Atalhos Globais", "Global Shortcuts"),
      desc: t("Teclas de acesso rápido", "System hotkeys"),
      icon: Keyboard,
    },
    {
      id: "accounts",
      label: t("Contas e aparelhos", "Accounts & devices"),
      desc: t("Google Drive, OneDrive e rede local", "Google Drive, OneDrive & local network"),
      icon: Users,
    },
    {
      id: "about",
      label: t("Sobre & Licenças", "About & Licenses"),
      desc: t("Versão e licenças de terceiros", "Version & third-party licenses"),
      icon: Info,
    },
  ].filter((item) => !isMobile || !DESKTOP_TABS.includes(item.id as SettingsTab)) as TabItem[];

  const isVaultTab = VAULT_TABS.includes(tab);
  const showFooter = !NO_SAVE_TABS.includes(tab);

  const renderTabButton = (item: TabItem) => {
    const Icon = item.icon;
    const active = tab === item.id;
    const hasConflictBadge =
      item.id === "shortcuts" &&
      Object.values(shortcutStatuses).some((s) => s.enabled && Boolean(s.conflict));
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => setTab(item.id)}
        aria-current={active ? "page" : undefined}
        className={`shrink-0 md:shrink md:w-full text-left px-3 md:px-2.5 py-2 rounded-lg transition flex items-center md:items-start gap-2 md:gap-2.5 ${
          active
            ? "bg-[#faf7f2] text-[#422006] shadow-sm ring-1 ring-amber-400/70"
            : "text-[#57534e] hover:bg-black/5"
        }`}
      >
        <Icon className={`w-4 h-4 shrink-0 md:mt-0.5 ${active ? "text-amber-700" : "text-[#78716c]"}`} />
        <span className="md:flex-1 min-w-0">
          <span className="flex items-center justify-between gap-1">
            <span className="text-xs font-bold whitespace-nowrap md:truncate">{item.label}</span>
            {hasConflictBadge && <AlertTriangle className="w-3.5 h-3.5 shrink-0 text-rose-600" />}
          </span>
          <span className="hidden md:block text-[10px] text-[#78716c] truncate mt-0.5">{item.desc}</span>
        </span>
      </button>
    );
  };

  /** A row of the phone's list of sections. */
  const renderPhoneRow = (item: TabItem) => {
    const Icon = item.icon;
    const hasConflictBadge =
      item.id === "shortcuts" &&
      Object.values(shortcutStatuses).some((s) => s.enabled && Boolean(s.conflict));
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => setTab(item.id)}
        className="w-full text-left px-3.5 py-3 flex items-center gap-3 bg-white active:bg-amber-50 border-b border-[#efe9dd] last:border-b-0"
      >
        <span className="w-9 h-9 rounded-lg bg-amber-100 text-amber-800 flex items-center justify-center shrink-0">
          <Icon className="w-5 h-5" />
        </span>
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-1.5 text-sm font-bold text-[#292524]">
            {item.label}
            {hasConflictBadge && <AlertTriangle className="w-4 h-4 shrink-0 text-rose-600" />}
          </span>
          <span className="block text-xs text-[#78716c] truncate">{item.desc}</span>
        </span>
        <ChevronRight className="w-5 h-5 shrink-0 text-[#a8a29e]" />
      </button>
    );
  };

  const vaultSelect = (className: string) =>
    vaults.length > 0 && (
      <select
        value={activeVault?.id ?? ""}
        onChange={(e) => onSelectVault(e.target.value)}
        aria-label={t("Cofre aberto", "Open vault")}
        className={className}
      >
        {!activeVault && <option value="">{t("Escolha um cofre", "Choose a vault")}</option>}
        {vaults.map((v) => (
          <option key={v.id} value={v.id}>
            {v.name}
          </option>
        ))}
      </select>
    );

  const currentItem = [...vaultTabs, ...appTabs].find((item) => item.id === tab);

  const groupTitle = (text: string) => (
    <div className="shrink-0 self-center md:self-auto px-1.5 md:px-2.5 pt-0 md:pt-2 pb-0 md:pb-1 text-[10px] font-bold uppercase tracking-wider text-[#78716c] whitespace-nowrap">
      {text}
    </div>
  );

  /** What the vault tabs show instead of (or above) their content. */
  const renderVaultNotice = () => {
    if (!activeVault) {
      return (
        <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] text-xs text-[#57534e]">
          {t(
            "Nenhum cofre aberto. Crie ou traga um cofre pelo botão + da lista de cofres.",
            "No vault is open. Create or bring a vault with the + button of the vault list."
          )}
        </div>
      );
    }
    // A backup copies the vault's files as they are, so a locked vault exports just as well.
    if (activeVault.unlocked || tab === "backup") return null;
    return (
      <div
        data-vault-locked
        className="p-3.5 rounded-lg bg-amber-50 border border-amber-400 text-xs text-[#422006] flex items-center justify-between gap-3 flex-wrap"
      >
        <span className="flex items-center gap-2">
          <Lock className="w-4 h-4 shrink-0 text-amber-700" />
          {tab === "protection"
            ? t(
                `Destrave "${activeVault.name}" para mexer na senha e nas formas de abrir.`,
                `Unlock "${activeVault.name}" to manage its password and ways to open.`
              )
            : t(
                `"${activeVault.name}" está trancado: destrave-o para sincronizar.`,
                `"${activeVault.name}" is locked: unlock it to sync.`
              )}
        </span>
        <button
          type="button"
          onClick={handleClose}
          className="px-3 py-1.5 rounded-lg bg-[#422006] hover:bg-[#291403] text-[#fef08a] font-bold"
        >
          {t("Destravar", "Unlock")}
        </button>
      </div>
    );
  };

  return (
    <div
      onClick={handleClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-[2px] p-0 md:p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full h-full md:h-auto md:max-w-4xl md:max-h-[88vh] flex flex-col rounded-none md:rounded-xl bg-[#faf7f2] text-[#292524] border-0 md:border border-[#d6cfc2] shadow-2xl overflow-hidden safe-pb"
      >
        {/* Header */}
        <div className="bg-[#fef08a] border-b border-[#eab308]/50 text-[#422006] shrink-0 safe-pt">
          <div className="flex items-center justify-between px-4 md:px-5 py-3.5">
            {isMobile && !phoneMenu ? (
              <button
                type="button"
                onClick={backToMenu}
                aria-label={t("Voltar às seções", "Back to the sections")}
                className="flex items-center gap-1.5 font-bold min-w-0 -ml-1.5 pl-0.5 pr-2 py-0.5 rounded-md hover:bg-black/10"
              >
                <ChevronLeft className="w-6 h-6 shrink-0" />
                <span className="truncate">
                  {currentItem?.label}
                  {isVaultTab && activeVault && (
                    <span className="font-normal opacity-70"> · {activeVault.name}</span>
                  )}
                </span>
              </button>
            ) : (
              <div className="flex items-center gap-2 font-bold">
                <Settings className="w-5 h-5" />
                <span>{t("Configurações", "Settings")}</span>
              </div>
            )}
            <button onClick={handleClose} className="p-1.5 rounded-md hover:bg-black/10">
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Main Split Area: Top Tabs on Mobile / Left Sidebar on Desktop + Tab Body */}
        <div className="flex-1 flex flex-col md:flex-row min-h-0 overflow-hidden">
          {/* Phone: the list of sections, each one opening on the whole screen */}
          {isMobile && phoneMenu && (
            <nav
              aria-label={t("Seções de configuração", "Settings sections")}
              className="flex-1 overflow-y-auto p-3 space-y-4"
            >
              <div className="space-y-1.5">
                <div className="px-1 text-[11px] font-bold uppercase tracking-wider text-[#78716c]">
                  {t("Cofre", "Vault")}
                </div>
                {vaultSelect(
                  "w-full px-3 py-2.5 rounded-lg border border-[#d6cfc2] bg-white text-sm font-semibold text-[#292524]"
                )}
                <div className="rounded-xl border border-[#e5dfd3] overflow-hidden">
                  {vaultTabs.map(renderPhoneRow)}
                </div>
              </div>
              <div className="space-y-1.5">
                <div className="px-1 text-[11px] font-bold uppercase tracking-wider text-[#78716c]">
                  {t("Aplicativo", "App")}
                </div>
                <div className="rounded-xl border border-[#e5dfd3] overflow-hidden">
                  {appTabs.map(renderPhoneRow)}
                </div>
              </div>
            </nav>
          )}

          {/* Navigation Sidebar / Tab Bar on a narrow window */}
          {!isMobile && (
          <aside
            aria-label={t("Seções de configuração", "Settings sections")}
            className="w-full md:w-56 shrink-0 bg-[#f5f0e6] border-b md:border-b-0 md:border-r border-[#e5dfd3] p-2 md:p-2.5 flex flex-row md:flex-col gap-1 overflow-x-auto md:overflow-y-auto"
          >
            {groupTitle(t("Cofre", "Vault"))}
            {vaultSelect(
              "shrink-0 md:w-full max-w-[12rem] md:max-w-none mb-0 md:mb-1 px-2 py-1.5 rounded-md border border-[#d6cfc2] bg-white text-xs font-semibold text-[#292524]"
            )}
            {vaultTabs.map(renderTabButton)}
            <div className="shrink-0 w-px md:w-auto md:h-px bg-[#e5dfd3] mx-1 md:mx-0 md:my-2" />
            {groupTitle(t("Aplicativo", "App"))}
            {appTabs.map(renderTabButton)}
          </aside>
          )}

          {/* Tab Body */}
          <div
            ref={bodyRef}
            hidden={isMobile && phoneMenu}
            className="flex-1 min-w-0 overflow-y-auto p-4 md:p-5 space-y-6"
          >
          {saveFeedback && (
            <div className="p-3 rounded-lg bg-amber-100 border border-amber-400 text-[#422006] text-xs flex items-start gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-700" />
              <span>{saveFeedback}</span>
            </div>
          )}

          {/* TAB 1: LANGUAGE, APPEARANCE, TYPOGRAPHY & CUSTOM COLORS */}
          {tab === "appearance" && (
            <>
              {/* Language Selector */}
              <section className="space-y-2.5">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Globe className="w-4 h-4 text-amber-700" />
                  {t("Idioma / Language", "Language / Idioma")}
                </h3>
                <div className="grid grid-cols-3 gap-2">
                  {languages.map((opt) => (
                    <button
                      key={opt.id}
                      type="button"
                      onClick={() => {
                        setDraft({ ...draft, language: opt.id });
                        setPreviewLanguage(opt.id);
                      }}
                      className={`p-3 rounded-lg border text-left transition ${
                        (draft.language ?? "auto") === opt.id
                          ? "bg-amber-100 border-amber-500 text-[#422006]"
                          : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                      }`}
                    >
                      <div className="text-xs font-bold">{opt.label}</div>
                      <div className="text-[11px] text-[#57534e] mt-0.5">{opt.desc}</div>
                    </button>
                  ))}
                </div>
              </section>

              <section className="space-y-2.5 pt-1 border-t border-[#e5dfd3]">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Palette className="w-4 h-4 text-amber-700" />
                  {t("Estilo Visual", "Visual Style")}
                </h3>
                <div className="grid grid-cols-3 gap-2">
                  {themes.map((th) => (
                    <button
                      key={th.id}
                      type="button"
                      onClick={() => setDraft({ ...draft, theme: th.id })}
                      className={`p-3 rounded-lg border text-left transition ${
                        draft.theme === th.id
                          ? "bg-amber-100 border-amber-500 text-[#422006]"
                          : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                      }`}
                    >
                      <div className="text-xs font-bold">{th.label}</div>
                      <div className="text-[11px] text-[#57534e] mt-0.5">{th.desc}</div>
                    </button>
                  ))}
                </div>
              </section>

              {/* Global Font & Base Size */}
              <section className="space-y-3 pt-1 border-t border-[#e5dfd3]">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Type className="w-4 h-4 text-amber-700" />
                  {t("Tipografia Global", "Global Typography")}
                </h3>
                <div className="grid grid-cols-3 gap-2">
                  {fonts.map((f) => (
                    <button
                      key={f.id}
                      type="button"
                      onClick={() => setDraft({ ...draft, fontFamily: f.id })}
                      className={`p-3 rounded-lg border text-left transition ${
                        draft.fontFamily === f.id
                          ? "bg-amber-100 border-amber-500 text-[#422006]"
                          : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                      }`}
                    >
                      <div className={`text-sm font-bold ${f.sampleClass}`}>Aa Bb Cc</div>
                      <div className="text-[11px] text-[#57534e] mt-1">{f.label}</div>
                    </button>
                  ))}
                </div>

                <div className="p-3 rounded-lg bg-white border border-[#d6cfc2] space-y-2">
                  <div className="flex items-center justify-between text-xs">
                    <span className="font-semibold">
                      {t("Tamanho base do texto nas notas", "Base text size in notes")}
                    </span>
                    <span className="font-mono font-bold text-amber-800">{draft.fontSize}px</span>
                  </div>
                  <input
                    type="range"
                    min={12}
                    max={20}
                    step={1}
                    value={draft.fontSize}
                    onChange={(e) => setDraft({ ...draft, fontSize: Number(e.target.value) })}
                    className="w-full accent-amber-600 cursor-pointer"
                  />
                  <div
                    style={{
                      fontSize: `${draft.fontSize}px`,
                    }}
                    className={`p-2.5 rounded bg-[#fef08a] border border-[#eab308]/60 text-[#422006] ${
                      draft.fontFamily === "hand"
                        ? "font-hand"
                        : draft.fontFamily === "mono"
                        ? "font-mono"
                        : "font-sans"
                    }`}
                  >
                    {t(
                      `Prévia do texto nos Post-its e no mural (${draft.fontSize}px)`,
                      `Text preview on sticky notes and board (${draft.fontSize}px)`
                    )}
                  </div>
                </div>
              </section>

              {/* Custom HEX Colors Palette */}
              <section className="space-y-3 pt-1 border-t border-[#e5dfd3]">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Palette className="w-4 h-4 text-amber-700" />
                  {t("Paleta de Cores Personalizadas (HEX)", "Custom Color Palette (HEX)")}
                </h3>

                <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-[11px] text-[#78716c] mr-1">
                      {t("Cores padrão:", "Default colors:")}
                    </span>
                    {NOTE_COLORS.map((c) => (
                      <span
                        key={c.id}
                        title={colorLabel(c.id, c.label)}
                        style={{ backgroundColor: c.swatch }}
                        className="w-5 h-5 rounded-full border border-black/20 inline-block"
                      />
                    ))}
                  </div>

                  {/* Custom color adder */}
                  <div className="flex flex-wrap items-center gap-2 pt-2 border-t border-[#f0eae0]">
                    <input
                      type="color"
                      value={normalizeHex(newColorHex) ?? "#d9f99d"}
                      onChange={(e) => setNewColorHex(e.target.value)}
                      className="w-9 h-8 rounded cursor-pointer border border-[#d6cfc2] bg-transparent p-0.5"
                      title={t("Escolher cor", "Pick color")}
                    />
                    <input
                      type="text"
                      value={newColorHex}
                      onChange={(e) => setNewColorHex(e.target.value)}
                      placeholder="#d9f99d"
                      className="w-24 px-2 py-1.5 rounded-md border border-[#d6cfc2] font-mono text-xs select-text"
                    />
                    <input
                      type="text"
                      value={newColorLabel}
                      onChange={(e) => setNewColorLabel(e.target.value)}
                      placeholder={t("Nome da cor (ex: Lima)", "Color name (e.g. Lime)")}
                      className="flex-1 min-w-[140px] px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs select-text"
                    />
                    <button
                      type="button"
                      onClick={handleAddCustomColor}
                      className="px-3 py-1.5 rounded-md bg-amber-200 hover:bg-amber-300 text-[#422006] text-xs font-bold inline-flex items-center gap-1"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      {t("Adicionar", "Add")}
                    </button>
                  </div>
                  {colorErr && <p className="text-xs text-rose-600">{colorErr}</p>}

                  {/* Custom color list */}
                  {draft.customColors.length > 0 ? (
                    <div className="flex flex-wrap gap-2 pt-1">
                      {draft.customColors.map((c) => (
                        <div
                          key={c.id}
                          className="inline-flex items-center gap-2 px-2.5 py-1 rounded-full border border-[#d6cfc2] bg-[#faf7f2] text-xs"
                        >
                          <span
                            style={{ backgroundColor: c.hex }}
                            className="w-4 h-4 rounded-full border border-black/20"
                          />
                          <span className="font-semibold">{c.label}</span>
                          <span className="font-mono text-[10px] opacity-65">{c.hex}</span>
                          <button
                            type="button"
                            onClick={() => handleRemoveCustomColor(c.id)}
                            title={t("Remover cor personalizada", "Remove custom color")}
                            className="p-0.5 rounded hover:bg-rose-100 text-rose-600"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="text-[11px] text-[#78716c]">
                      {t(
                        "Nenhuma cor personalizada adicionada ainda. Cores criadas aqui aparecem no editor e nos Post-its flutuantes.",
                        "No custom colors added yet. Colors created here appear in the editor and floating sticky notes."
                      )}
                    </p>
                  )}
                </div>
              </section>
            </>
          )}

          {/* TAB 2: STIKI EDGE DOCKING */}
          {tab === "dock" && (
            <section className="space-y-3">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <PanelRight className="w-4 h-4 text-amber-700" />
                  {t("Ancoragem na Borda da Tela (Estilo Stiki)", "Screen Edge Docking (Stiki Style)")}
                </h3>

                <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-4">
                  {/* Default side */}
                  <div className="flex items-center justify-between">
                    <div>
                      <div className="text-xs font-semibold">
                        {t("Lado padrão da borda", "Default screen edge")}
                      </div>
                      <div className="text-[11px] text-[#78716c]">
                        {t(
                          "Para qual lado o Post-it recolhe ao ativar a ancoragem",
                          "Which side sticky notes snap to when edge docking is enabled"
                        )}
                      </div>
                    </div>
                    <div className="inline-flex rounded-lg border border-[#d6cfc2] overflow-hidden text-xs">
                      <button
                        type="button"
                        onClick={() =>
                          setDraft({ ...draft, dock: { ...draft.dock, defaultSide: "left" } })
                        }
                        className={`px-3 py-1.5 font-semibold transition ${
                          draft.dock.defaultSide === "left"
                            ? "bg-amber-200 text-[#422006]"
                            : "bg-white hover:bg-stone-50"
                        }`}
                      >
                        {t("Esquerda", "Left")}
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          setDraft({ ...draft, dock: { ...draft.dock, defaultSide: "right" } })
                        }
                        className={`px-3 py-1.5 font-semibold transition border-l border-[#d6cfc2] ${
                          draft.dock.defaultSide === "right"
                            ? "bg-amber-200 text-[#422006]"
                            : "bg-white hover:bg-stone-50"
                        }`}
                      >
                        {t("Direita", "Right")}
                      </button>
                    </div>
                  </div>

                  {/* Hover delay */}
                  <div className="space-y-1">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold">
                        {t("Atraso do hover para deslizar para fora", "Hover delay before sliding out")}
                      </span>
                      <span className="font-mono font-bold text-amber-800">
                        {draft.dock.hoverDelayMs} ms
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={800}
                      step={20}
                      value={draft.dock.hoverDelayMs}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          dock: { ...draft.dock, hoverDelayMs: Number(e.target.value) },
                        })
                      }
                      className="w-full accent-amber-600 cursor-pointer"
                    />
                    <p className="text-[11px] text-[#78716c]">
                      {t(
                        "Evita abrir a aba por acidente ao encostar o cursor na borda da tela.",
                        "Prevents accidentally opening the tab when brushing the cursor against the screen edge."
                      )}
                    </p>
                  </div>

                  {/* Visible tab width */}
                  <div className="space-y-1">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold">
                        {t("Largura da aba recolhida na borda", "Collapsed edge tab width")}
                      </span>
                      <span className="font-mono font-bold text-amber-800">
                        {draft.dock.peekWidthPx} px
                      </span>
                    </div>
                    <input
                      type="range"
                      min={12}
                      max={40}
                      step={2}
                      value={draft.dock.peekWidthPx}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          dock: { ...draft.dock, peekWidthPx: Number(e.target.value) },
                        })
                      }
                      className="w-full accent-amber-600 cursor-pointer"
                    />
                  </div>

                  {/* Default opacity */}
                  <div className="space-y-1">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold">
                        {t("Opacidade padrão de novos Post-its", "Default opacity for new sticky notes")}
                      </span>
                      <span className="font-mono font-bold text-amber-800">
                        {Math.round(draft.dock.defaultOpacity * 100)}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={40}
                      max={100}
                      step={5}
                      value={Math.round(draft.dock.defaultOpacity * 100)}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          dock: {
                            ...draft.dock,
                            defaultOpacity: Number(e.target.value) / 100,
                          },
                        })
                      }
                      className="w-full accent-amber-600 cursor-pointer"
                    />
                  </div>
                </div>
              </section>
          )}

          {/* TAB 3: WINDOWS STARTUP & SYSTEM TRAY */}
          {tab === "startup" && (
            <section className="space-y-2.5">
              <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                <Monitor className="w-4 h-4 text-amber-700" />
                {t("Inicialização & Bandeja do Windows", "Windows Startup & System Tray")}
              </h3>

                <label className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2] cursor-pointer">
                  <div>
                    <div className="text-xs font-semibold">
                      {t("Iniciar com o Windows", "Launch at Windows startup")}
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      {t(
                        "Abre automaticamente no login do Windows (inicia discreto na bandeja)",
                        "Starts automatically at Windows sign-in (quietly minimized to tray)"
                      )}
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.autostart}
                    onChange={(e) => setDraft({ ...draft, autostart: e.target.checked })}
                    className="w-4 h-4 accent-amber-600"
                  />
                </label>

                <label className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2] cursor-pointer">
                  <div>
                    <div className="text-xs font-semibold">
                      {t(
                        "Restaurar Post-its abertos ao iniciar ou destravar cofre",
                        "Restore open sticky notes on startup or vault unlock"
                      )}
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      {t(
                        "Reabre suas notas flutuantes e abas na borda exatamente onde estavam",
                        "Reopens your floating notes and edge-docked tabs right where they were"
                      )}
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.restoreStickiesOnLaunch}
                    onChange={(e) =>
                      setDraft({ ...draft, restoreStickiesOnLaunch: e.target.checked })
                    }
                    className="w-4 h-4 accent-amber-600"
                  />
                </label>

                <label className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2] cursor-pointer">
                  <div>
                    <div className="text-xs font-semibold">
                      {t(
                        "Minimizar para a bandeja ao fechar o mural",
                        "Minimize to system tray when closing the board"
                      )}
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      {t(
                        "Mantém atalhos globais e Post-its ativos em segundo plano (System Tray)",
                        "Keeps global shortcuts and sticky notes running in the background"
                      )}
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.minimizeToTray}
                    onChange={(e) => setDraft({ ...draft, minimizeToTray: e.target.checked })}
                    className="w-4 h-4 accent-amber-600"
                  />
                </label>

                <label
                  className={`flex items-center justify-between gap-3 p-3 rounded-lg bg-white border border-[#d6cfc2] transition ${
                    draft.minimizeToTray ? "cursor-pointer" : "opacity-55 cursor-not-allowed"
                  }`}
                >
                  <div>
                    <div className="text-xs font-semibold">
                      {t(
                        "Modo econômico na bandeja (liberar memória ao ocultar)",
                        "Tray power-saver mode (release memory when hidden)"
                      )}
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      {t(
                        "Descarrega o WebView2 ao ocultar o mural na bandeja, reduzindo a RAM ociosa de ~73 MB para ~4–10 MB. Atalhos, bloqueio automático e sincronização continuam ativos; reabrir leva ~0,3s.",
                        "Unloads WebView2 when minimizing the board to the tray, reducing idle RAM from ~73 MB to ~4–10 MB. Shortcuts, auto-lock, and cloud sync stay active; reopening takes ~0.3s."
                      )}
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    disabled={!draft.minimizeToTray}
                    checked={Boolean(draft.hibernateInTray)}
                    onChange={(e) => setDraft({ ...draft, hibernateInTray: e.target.checked })}
                    className="w-4 h-4 shrink-0 accent-amber-600"
                  />
                </label>
            </section>
          )}

          {/* TAB 4: GLOBAL SHORTCUTS WITH INTERACTIVE RECORDER & CONFLICT DETECTION */}
          {tab === "shortcuts" && (
            <section className="space-y-3">
              <div className="flex items-center justify-between">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <KeyRound className="w-4 h-4 text-amber-700" />
                  {t("Atalhos Globais do Sistema", "Global System Shortcuts")}
                </h3>
                <button
                  type="button"
                  onClick={() => {
                    setRecordingAction(null);
                    setDraft({ ...draft, shortcuts: { ...DEFAULT_SETTINGS.shortcuts } });
                  }}
                  className="inline-flex items-center gap-1 text-[11px] font-semibold text-[#57534e] hover:text-[#292524] px-2 py-1 rounded hover:bg-black/5"
                >
                  <RotateCcw className="w-3 h-3" />
                  {t("Restaurar padrões", "Reset defaults")}
                </button>
              </div>

              <p className="text-xs text-[#57534e]">
                {t(
                  "Clique no campo do atalho e pressione a combinação desejada (ex: ",
                  "Click a shortcut field and press your desired key combination (e.g. "
                )}
                <code>Ctrl+Alt+N</code>
                {t(
                  "). Você pode desativar cada atalho individualmente.",
                  "). You can disable each shortcut individually."
                )}
              </p>

              <div className="space-y-2.5">
                {shortcutItems.map((item) => {
                  const enabled = draft.shortcuts[item.enabledKey];
                  const accel = draft.shortcuts[item.key];
                  const isRecording = recordingAction === item.key;
                  const status = shortcutStatuses[item.key];
                  const hasConflict = enabled && Boolean(status?.conflict);

                  return (
                    <div
                      key={item.key}
                      className={`p-3.5 rounded-lg bg-white border space-y-2 ${
                        hasConflict ? "border-rose-400 bg-rose-50/40" : "border-[#d6cfc2]"
                      }`}
                    >
                      <div className="flex items-center justify-between gap-3">
                        <div className="min-w-0">
                          <div className="text-xs font-bold">{item.title}</div>
                          <div className="text-[11px] text-[#78716c]">{item.desc}</div>
                        </div>

                        <div className="flex items-center gap-2 shrink-0">
                          <button
                            type="button"
                            disabled={!enabled}
                            onClick={() => setRecordingAction(isRecording ? null : item.key)}
                            onKeyDown={(e) => {
                              if (isRecording) void handleRecordKeyDown(item.key, e);
                            }}
                            onBlur={() => {
                              if (isRecording) setRecordingAction(null);
                            }}
                            className={`min-w-[140px] px-3 py-1.5 rounded-md border font-mono text-xs font-semibold text-center transition ${
                              !enabled
                                ? "bg-stone-100 border-stone-200 text-stone-400 cursor-not-allowed"
                                : isRecording
                                ? "bg-amber-200 border-amber-600 text-[#422006] ring-2 ring-amber-400 animate-pulse"
                                : "bg-[#faf7f2] border-[#d6cfc2] hover:border-amber-500 text-[#292524]"
                            }`}
                          >
                            {isRecording
                              ? t("Pressione teclas...", "Press keys...")
                              : accel || t("Clique para gravar", "Click to record")}
                          </button>

                          <label
                            title={enabled ? t("Desativar atalho", "Disable shortcut") : t("Ativar atalho", "Enable shortcut")}
                            className="inline-flex items-center gap-1.5 text-[11px] font-medium cursor-pointer"
                          >
                            <input
                              type="checkbox"
                              checked={enabled}
                              onChange={(e) =>
                                setDraft({
                                  ...draft,
                                  shortcuts: {
                                    ...draft.shortcuts,
                                    [item.enabledKey]: e.target.checked,
                                  },
                                })
                              }
                              className="w-4 h-4 accent-amber-600"
                            />
                            <span>{enabled ? t("Ativo", "On") : "Off"}</span>
                          </label>
                        </div>
                      </div>

                      {/* Live conflict / status feedback */}
                      {enabled && status && (
                        <div className="text-[11px] flex items-center gap-1.5">
                          {status.conflict ? (
                            <span className="text-rose-700 font-medium flex items-center gap-1">
                              <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                              {status.conflict}
                            </span>
                          ) : status.registered ? (
                            <span className="text-emerald-700 flex items-center gap-1">
                              <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                              {t("Disponível e pronto para uso global", "Available and active globally")}
                            </span>
                          ) : null}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          {/* THE OPEN VAULT: sync, backup and protection */}
          {isVaultTab && renderVaultNotice()}

          {tab === "sync" && activeVault && (
            <VaultSyncTab
              key={activeVault.id}
              vault={activeVault}
              vaults={vaults}
              isMobile={isMobile}
              onVaultsChanged={onVaultsChanged}
              onOpenAccounts={() => setTab("accounts")}
            />
          )}

          {tab === "backup" && activeVault && (
            <VaultBackupTab
              key={activeVault.id}
              vault={activeVault}
              onOpenImportBackupModal={onOpenImportBackupModal}
            />
          )}

          {tab === "protection" && (
            <ProtectionTab
              vault={activeVault}
              isMobile={isMobile}
              autoLockMinutes={draft.autoLockMinutes}
              onAutoLockChange={handleAutoLockChange}
              onEncryptionEnabled={onEncryptionEnabled}
              onRecoveryKeyRegenerated={onRecoveryKeyRegenerated}
              onVaultsChanged={() => onVaultsChanged(activeVault?.id)}
            />
          )}

          {/* APP: cloud accounts, paired devices and Client IDs */}
          {tab === "accounts" && (
            <AccountsTab
              savedSettings={settings}
              draft={draft}
              setDraft={setDraft}
              activeVault={activeVault}
              vaults={vaults}
              isMobile={isMobile}
              onSaveSettings={onSaveSettings}
              onVaultsChanged={onVaultsChanged}
            />
          )}

          {/* TAB 6: ABOUT, APP LICENSE & THIRD-PARTY NOTICES */}
          {tab === "about" && <AboutTab />}
          </div>
        </div>

        {/* Footer: only on the tabs whose changes wait for "Save Settings" */}
        {showFooter && !(isMobile && phoneMenu) && (
        <div className="px-5 py-3 border-t border-[#e5dfd3] bg-[#f5f0e6] flex justify-end gap-2 shrink-0">
          <button
            onClick={handleClose}
            className="px-4 py-1.5 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200"
          >
            {t("Cancelar", "Cancel")}
          </button>
          <button
            onClick={() => void handleSave()}
            disabled={saving}
            className="px-4 py-1.5 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-60"
          >
            {saving ? t("Aplicando...", "Applying...") : t("Salvar Preferências", "Save Settings")}
          </button>
        </div>
        )}
      </div>
    </div>
  );
};
