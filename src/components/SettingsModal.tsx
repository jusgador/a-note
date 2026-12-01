import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Cloud,
  KeyRound,
  Keyboard,
  Palette,
  PanelRight,
  Plus,
  RotateCcw,
  Settings,
  ShieldCheck,
  Trash2,
  Type,
  X,
} from "lucide-react";
import { api } from "../api";
import { CloudBackupTab } from "./CloudBackupTab";
import { SecurityKeysTab } from "./SecurityKeysTab";
import {
  DEFAULT_SETTINGS,
  NOTE_COLORS,
  type AppSettings,
  type CustomColor,
  type SaveSettingsResponse,
  type ShortcutActionStatus,
  type ThemePreset,
  type VaultSummary,
} from "../types";

export type SettingsTab = "appearance" | "dock" | "shortcuts" | "cloud" | "security";

interface SettingsModalProps {
  settings: AppSettings;
  activeVault: VaultSummary | null;
  initialTab?: SettingsTab;
  onSaveSettings: (next: AppSettings) => Promise<SaveSettingsResponse>;
  onEncryptionEnabled: (vaultName: string, recoveryKey: string) => void;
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
  initialTab = "appearance",
  onSaveSettings,
  onEncryptionEnabled,
  onVaultsChanged,
  onOpenImportBackupModal,
  onClose,
}) => {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const [draft, setDraft] = useState<AppSettings>({
    ...DEFAULT_SETTINGS,
    ...settings,
    oauth: {
      ...DEFAULT_SETTINGS.oauth,
      ...(settings.oauth ?? {}),
    },
  });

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
          "Preferências salvas, mas há conflito em um ou mais atalhos globais. Veja o aviso abaixo."
        );
        return;
      }
      if (res.autostartError) {
        setTab("dock");
        setSaveFeedback(res.autostartError);
        return;
      }
      onClose();
    } catch (err) {
      setSaveFeedback(`Erro ao salvar preferências: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const handleAddCustomColor = () => {
    setColorErr(null);
    const hex = normalizeHex(newColorHex);
    if (!hex) {
      setColorErr("Informe uma cor HEX válida (ex: #d9f99d).");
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

  const themes: { id: ThemePreset; label: string; desc: string }[] = [
    { id: "classic", label: "Post-it Clássico", desc: "Papel tátil, dobra no canto e cores vivas" },
    { id: "minimal", label: "Minimalista", desc: "Limpo, neutro e sem distrações" },
    { id: "modern", label: "Moderno (Vidro)", desc: "Escuro translúcido estilo Windows 11" },
  ];

  const fonts: { id: AppSettings["fontFamily"]; label: string; sampleClass: string }[] = [
    { id: "sans", label: "Padrão (Sans)", sampleClass: "font-sans" },
    { id: "hand", label: "Manuscrita (Post-it)", sampleClass: "font-hand" },
    { id: "mono", label: "Monoespaçada", sampleClass: "font-mono" },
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
      title: "Abrir / Ocultar Mural",
      desc: "Alterna a janela principal do Anote e Note de qualquer lugar do Windows",
    },
    {
      key: "quickNote",
      enabledKey: "quickNoteEnabled",
      title: "Nova Nota Rápida Flutuante",
      desc: "Cria e abre imediatamente um novo Post-it flutuante pronto para digitar",
    },
    {
      key: "lockAll",
      enabledKey: "lockAllEnabled",
      title: "Trancar Todos os Cofres",
      desc: "Limpa chaves da RAM e oculta imediatamente os Post-its dos cofres cifrados",
    },
  ];

  const tabs: { id: SettingsTab; label: string; icon: React.ComponentType<{ className?: string }> }[] =
    [
      { id: "appearance", label: "Aparência & Cores", icon: Palette },
      { id: "dock", label: "Post-its & Borda", icon: PanelRight },
      { id: "shortcuts", label: "Atalhos Globais", icon: Keyboard },
      { id: "cloud", label: "Nuvem & Backup", icon: Cloud },
      { id: "security", label: "Segurança & Chaves", icon: ShieldCheck },
    ];

  return (
    <div
      onClick={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-[2px] p-4"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-2xl max-h-[88vh] flex flex-col rounded-xl bg-[#faf7f2] text-[#292524] border border-[#d6cfc2] shadow-2xl overflow-hidden"
      >
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-3.5 bg-[#fef08a] border-b border-[#eab308]/50 text-[#422006]">
          <div className="flex items-center gap-2 font-bold">
            <Settings className="w-5 h-5" />
            <span>Personalização, Atalhos & Segurança</span>
          </div>
          <button onClick={onClose} className="p-1 rounded-md hover:bg-black/10">
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Navigation Tabs */}
        <div className="px-4 pt-2.5 bg-[#f5f0e6] border-b border-[#e5dfd3] flex items-center gap-1 overflow-x-auto">
          {tabs.map((t) => {
            const Icon = t.icon;
            const active = tab === t.id;
            const hasConflictBadge =
              t.id === "shortcuts" &&
              Object.values(shortcutStatuses).some((s) => s.enabled && Boolean(s.conflict));
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => setTab(t.id)}
                className={`px-3 py-2 rounded-t-lg text-xs font-semibold flex items-center gap-1.5 border-b-2 transition whitespace-nowrap ${
                  active
                    ? "bg-[#faf7f2] border-amber-500 text-[#422006]"
                    : "border-transparent text-[#57534e] hover:bg-black/5"
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                <span>{t.label}</span>
                {hasConflictBadge && (
                  <AlertTriangle className="w-3.5 h-3.5 text-rose-600" />
                )}
              </button>
            );
          })}
        </div>

        {/* Tab Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-6">
          {saveFeedback && (
            <div className="p-3 rounded-lg bg-amber-100 border border-amber-400 text-[#422006] text-xs flex items-start gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-700" />
              <span>{saveFeedback}</span>
            </div>
          )}

          {/* TAB 1: APPEARANCE, TYPOGRAPHY & CUSTOM COLORS */}
          {tab === "appearance" && (
            <>
              <section className="space-y-2.5">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Palette className="w-4 h-4 text-amber-700" />
                  Estilo Visual
                </h3>
                <div className="grid grid-cols-3 gap-2">
                  {themes.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => setDraft({ ...draft, theme: t.id })}
                      className={`p-3 rounded-lg border text-left transition ${
                        draft.theme === t.id
                          ? "bg-amber-100 border-amber-500 text-[#422006]"
                          : "bg-white border-[#d6cfc2] hover:bg-stone-50"
                      }`}
                    >
                      <div className="text-xs font-bold">{t.label}</div>
                      <div className="text-[11px] text-[#57534e] mt-0.5">{t.desc}</div>
                    </button>
                  ))}
                </div>
              </section>

              {/* Global Font & Base Size */}
              <section className="space-y-3 pt-1 border-t border-[#e5dfd3]">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Type className="w-4 h-4 text-amber-700" />
                  Tipografia Global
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
                    <span className="font-semibold">Tamanho base do texto nas notas</span>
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
                    Prévia do texto nos Post-its e no mural ({draft.fontSize}px)
                  </div>
                </div>
              </section>

              {/* Custom HEX Colors Palette */}
              <section className="space-y-3 pt-1 border-t border-[#e5dfd3]">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <Palette className="w-4 h-4 text-amber-700" />
                  Paleta de Cores Personalizadas (HEX)
                </h3>

                <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-3">
                  <div className="flex items-center gap-2 flex-wrap">
                    <span className="text-[11px] text-[#78716c] mr-1">Cores padrão:</span>
                    {NOTE_COLORS.map((c) => (
                      <span
                        key={c.id}
                        title={c.label}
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
                      title="Escolher cor"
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
                      placeholder="Nome da cor (ex: Lima)"
                      className="flex-1 min-w-[140px] px-2.5 py-1.5 rounded-md border border-[#d6cfc2] text-xs select-text"
                    />
                    <button
                      type="button"
                      onClick={handleAddCustomColor}
                      className="px-3 py-1.5 rounded-md bg-amber-200 hover:bg-amber-300 text-[#422006] text-xs font-bold inline-flex items-center gap-1"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      Adicionar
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
                            title="Remover cor personalizada"
                            className="p-0.5 rounded hover:bg-rose-100 text-rose-600"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="text-[11px] text-[#78716c]">
                      Nenhuma cor personalizada adicionada ainda. Cores criadas aqui aparecem no
                      editor e nos Post-its flutuantes.
                    </p>
                  )}
                </div>
              </section>
            </>
          )}

          {/* TAB 2: STIKI EDGE DOCKING & WINDOWS AUTOSTART */}
          {tab === "dock" && (
            <>
              <section className="space-y-3">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <PanelRight className="w-4 h-4 text-amber-700" />
                  Ancoragem na Borda da Tela (Estilo Stiki)
                </h3>

                <div className="p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-4">
                  {/* Default side */}
                  <div className="flex items-center justify-between">
                    <div>
                      <div className="text-xs font-semibold">Lado padrão da borda</div>
                      <div className="text-[11px] text-[#78716c]">
                        Para qual lado o Post-it recolhe ao ativar a ancoragem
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
                        Esquerda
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
                        Direita
                      </button>
                    </div>
                  </div>

                  {/* Hover delay */}
                  <div className="space-y-1">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold">Atraso do hover para deslizar para fora</span>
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
                      Evita abrir a aba por acidente ao encostar o cursor na borda da tela.
                    </p>
                  </div>

                  {/* Visible tab width */}
                  <div className="space-y-1">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-semibold">Largura da aba recolhida na borda</span>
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
                      <span className="font-semibold">Opacidade padrão de novos Post-its</span>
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

              {/* Windows Autostart & Restore */}
              <section className="space-y-2.5 pt-1 border-t border-[#e5dfd3]">
                <h3 className="text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  Inicialização & Bandeja do Windows
                </h3>

                <label className="flex items-center justify-between p-3 rounded-lg bg-white border border-[#d6cfc2] cursor-pointer">
                  <div>
                    <div className="text-xs font-semibold">Iniciar com o Windows</div>
                    <div className="text-[11px] text-[#78716c]">
                      Abre automaticamente no login do Windows (inicia discreto na bandeja)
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
                      Restaurar Post-its abertos ao iniciar ou destravar cofre
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      Reabre suas notas flutuantes e abas na borda exatamente onde estavam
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
                      Minimizar para a bandeja ao fechar o mural
                    </div>
                    <div className="text-[11px] text-[#78716c]">
                      Mantém atalhos globais e Post-its ativos em segundo plano (System Tray)
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={draft.minimizeToTray}
                    onChange={(e) => setDraft({ ...draft, minimizeToTray: e.target.checked })}
                    className="w-4 h-4 accent-amber-600"
                  />
                </label>
              </section>
            </>
          )}

          {/* TAB 3: GLOBAL SHORTCUTS WITH INTERACTIVE RECORDER & CONFLICT DETECTION */}
          {tab === "shortcuts" && (
            <section className="space-y-3">
              <div className="flex items-center justify-between">
                <h3 className="flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]">
                  <KeyRound className="w-4 h-4 text-amber-700" />
                  Atalhos Globais do Sistema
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
                  Restaurar padrões
                </button>
              </div>

              <p className="text-xs text-[#57534e]">
                Clique no campo do atalho e pressione a combinação desejada (ex: <code>Ctrl+Alt+N</code>
                ). Você pode desativar cada atalho individualmente.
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
                              ? "Pressione teclas..."
                              : accel || "Clique para gravar"}
                          </button>

                          <label
                            title={enabled ? "Desativar atalho" : "Ativar atalho"}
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
                            <span>{enabled ? "Ativo" : "Off"}</span>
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
                              Disponível e pronto para uso global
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

          {/* TAB 4: CLOUD SYNC & BACKUP (.sbackup + Auto-Merge + Google Drive / OneDrive) */}
          {tab === "cloud" && (
            <CloudBackupTab
              draft={draft}
              setDraft={setDraft}
              activeVault={activeVault}
              onSaveSettings={onSaveSettings}
              onVaultsChanged={onVaultsChanged}
              onOpenImportBackupModal={onOpenImportBackupModal}
            />
          )}

          {/* TAB 5: SECURITY & ADVANCED KEY SLOTS */}
          {tab === "security" && (
            <SecurityKeysTab
              draft={draft}
              setDraft={setDraft}
              activeVault={activeVault}
              onEncryptionEnabled={onEncryptionEnabled}
              onVaultsChanged={() => onVaultsChanged(activeVault?.id)}
            />
          )}
        </div>

        {/* Footer */}
        <div className="px-5 py-3 border-t border-[#e5dfd3] bg-[#f5f0e6] flex justify-end gap-2">
          <button
            onClick={onClose}
            className="px-4 py-1.5 rounded-lg text-xs font-medium text-[#57534e] hover:bg-stone-200"
          >
            Cancelar
          </button>
          <button
            onClick={() => void handleSave()}
            disabled={saving}
            className="px-4 py-1.5 rounded-lg text-xs font-bold bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] disabled:opacity-60"
          >
            {saving ? "Aplicando..." : "Salvar Preferências"}
          </button>
        </div>
      </div>
    </div>
  );
};
