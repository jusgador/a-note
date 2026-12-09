import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Archive,
  Cloud,
  CloudDownload,
  CloudUpload,
  Copy,
  ExternalLink,
  FolderOpen,
  HardDriveDownload,
  Lock,
  LockOpen,
  Menu,
  PictureInPicture2,
  Pin,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  Settings,
  StickyNote,
  Tag,
  Trash2,
  Wifi,
  X,
} from "lucide-react";
import { setAndroidBackEnabled, useAndroidBack } from "./androidBack";
import { api, clearAllBlobCache, clearBlobCacheForVault } from "./api";
import { ContextMenu, type ContextMenuEntry } from "./components/ContextMenu";
import { NoteCard } from "./components/NoteCard";
import { NoteEditorModal } from "./components/NoteEditorModal";
import { RestoredNotice } from "./components/RestoredNotice";
import { PROVIDER_LABELS, splitError } from "./cloud";
import { CloudImportModal, LanImportModal } from "./components/ImportVaultModals";
import { LanPairPrompt } from "./components/LanSyncSection";
import { SettingsModal, type SettingsTab } from "./components/SettingsModal";
import {
  CreateVaultModal,
  DeleteVaultModal,
  ImportBackupModal,
  OpenExistingVaultModal,
  PasswordlessSetupModal,
  RecoveryKeyModal,
  UnlockVaultView,
} from "./components/VaultModals";
import { useI18n } from "./i18n";
import {
  applyGlobalTypography,
  DEFAULT_SETTINGS,
  type AppSettings,
  type Note,
  type RemoveVaultReport,
  type SaveSettingsResponse,
  type VaultSummary,
} from "./types";

type NavSection = "notes" | "archived" | "trash";

interface ActiveDrag {
  note: Note;
  originSection: NavSection;
  initialPinned: boolean;
  previewPinned: boolean;
  offsetX: number;
  offsetY: number;
  width: number;
  initialLeft: number;
  initialTop: number;
  hoveredSidebarTarget: NavSection | null;
  /** Picked up by a long touch on the phone. */
  touch: boolean;
  /** Where the long touch picked it up, to tell a drag from a press. */
  startX: number;
  startY: number;
  /** The finger moved past the press: released without moving, it opens the note's menu. */
  moved: boolean;
}

/**
 * On the phone a note is picked up by a long press: Android's own (the `contextmenu` it sends,
 * at the delay set in its accessibility settings), or after this long held still if it sends
 * none. Moving sooner scrolls.
 */
const TOUCH_HOLD_MS = 650;

/** How far a finger may wander and still count as held still (or as a press, once picked up). */
const TOUCH_SLOP_PX = 10;

interface PendingDrag {
  note: Note;
  originSection: NavSection;
  startX: number;
  startY: number;
  offsetX: number;
  offsetY: number;
  width: number;
  pointerId: number;
  holdTimer: number | null;
  touch: boolean;
}

function getSidebarDropBadge(
  origin: NavSection,
  target: NavSection,
  t: (pt: string, en: string) => string
): { label: string; tone: "trash" | "archive" | "restore" } {
  if (target === "trash") {
    return { label: t("Mover para lixeira", "Move to trash"), tone: "trash" };
  }
  if (target === "archived") {
    return {
      label:
        origin === "trash"
          ? t("Restaurar e arquivar", "Restore & archive")
          : t("Arquivar nota", "Archive note"),
      tone: "archive",
    };
  }
  return {
    label:
      origin === "trash" ? t("Restaurar nota", "Restore note") : t("Desarquivar", "Unarchive"),
    tone: "restore",
  };
}

export default function App() {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const [vaults, setVaults] = useState<VaultSummary[]>([]);
  const [activeVaultId, setActiveVaultId] = useState<string | null>(null);
  const [notes, setNotes] = useState<Note[]>([]);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [defaultDir, setDefaultDir] = useState<string>("");
  const [isMobile, setIsMobile] = useState<boolean>(false);
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState<boolean>(false);

  const [section, setSection] = useState<NavSection>("notes");
  const [selectedTag, setSelectedTag] = useState<string | null>(null);
  const [search, setSearch] = useState("");

  const [editingNote, setEditingNote] = useState<Note | null>(null);
  const [openStickyIds, setOpenStickyIds] = useState<string[]>([]);
  const [toastMsg, setToastMsg] = useState<string | null>(null);
  const [showCreateVault, setShowCreateVault] = useState(false);
  const [showOpenVault, setShowOpenVault] = useState(false);
  const [showImportBackup, setShowImportBackup] = useState(false);
  const [vaultToDelete, setVaultToDelete] = useState<VaultSummary | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    entries: ContextMenuEntry[];
  } | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  /** The tab Settings opens on: the last one used in this session. */
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("sync");
  /** On a phone, Settings opens on its list of sections, unless sent to one. */
  const [settingsOnMenu, setSettingsOnMenu] = useState(true);
  const [showCloudImport, setShowCloudImport] = useState(false);
  const [showLanImport, setShowLanImport] = useState(false);
  const [cloudSyncing, setCloudSyncing] = useState(false);
  /** Pairing link waiting for the user's yes. */
  const [pairLink, setPairLink] = useState<string | null>(null);
  const cloudSyncInFlightRef = useRef(false);
  const bootstrappedRef = useRef(false);
  const [pendingRecovery, setPendingRecovery] = useState<{
    vaultName: string;
    recoveryKey: string;
    /** Set for a vault created without a password: its unlock methods come next. */
    setupVaultId?: string;
    /** The vault has no password (it may already have its other methods). */
    passwordless?: boolean;
    /** A new key replacing the one the vault had. */
    replaced?: boolean;
    /** The key of a new vault that has just taken the place of `oldVaultName`. */
    keyReplaced?: { oldVaultName: string };
  } | null>(null);
  const [pendingSetup, setPendingSetup] = useState<{
    vaultId: string;
    vaultName: string;
  } | null>(null);

  // Drag-and-drop state & refs (pointer-based for smooth WebView2 compatibility)
  const [activeDrag, setActiveDrag] = useState<ActiveDrag | null>(null);
  const [dragPreviewNotes, setDragPreviewNotes] = useState<Note[] | null>(null);
  const boardScrollRef = useRef<HTMLDivElement | null>(null);
  const dragOverlayRef = useRef<HTMLDivElement | null>(null);
  const activeDragRef = useRef<ActiveDrag | null>(null);
  const pendingDragRef = useRef<PendingDrag | null>(null);
  const dragPreviewNotesRef = useRef<Note[] | null>(null);
  const originalNotesRef = useRef<Note[] | null>(null);
  const lastSwapRef = useRef<{ id: string; x: number; y: number } | null>(null);
  const suppressClickUntilRef = useRef<number>(0);
  /** Removes the touch-scroll blocker of a long touch on a note. */
  const releaseTouchBlockRef = useRef<(() => void) | null>(null);
  /** Opens a note's menu at a point; kept current for the window pointer listeners. */
  const noteMenuRef = useRef<(x: number, y: number, note: Note, inTrash: boolean) => void>(() => {});
  const pointerPosRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const autoScrollRafRef = useRef<number | null>(null);

  const activeVault = useMemo(
    () => vaults.find((v) => v.id === activeVaultId) ?? null,
    [vaults, activeVaultId]
  );

  /** The vault that took the place of the open one, when it is on this device. */
  const replacementVault = useMemo(
    () =>
      activeVault?.retired && activeVault.replacedBy
        ? vaults.find((v) => v.id === activeVault.replacedBy) ?? null
        : null,
    [vaults, activeVault]
  );

  const refreshVaults = useCallback(async (preferredId?: string | null) => {
    const list = await api.listVaults();
    setVaults(list);
    if (preferredId !== undefined) {
      setActiveVaultId(preferredId);
      return;
    }
    setActiveVaultId((curr) => {
      if (curr && list.some((v) => v.id === curr)) return curr;
      return list[0]?.id ?? null;
    });
  }, []);

  const loadNotes = useCallback(async (vaultId: string) => {
    try {
      const list = await api.listNotes(vaultId);
      setNotes(list);
    } catch {
      setNotes([]);
    }
  }, []);

  // On the phone, Android's Back closes the drawer and Settings instead of leaving the app
  useAndroidBack(mobileSidebarOpen, () => setMobileSidebarOpen(false));
  useAndroidBack(showSettings, () => setShowSettings(false));

  // Initial bootstrap
  useEffect(() => {
    (async () => {
      try {
        const [mobileFlag, dir, savedSettings, list, lastActive, openIds, pendingAction] =
          await Promise.all([
            api.isMobilePlatform(),
            api.getDefaultVaultsDir(),
            api.getSettings(),
            api.listVaults(),
            api.getActiveVaultId(),
            api.listOpenStickyIds(),
            api.takePendingMainAction(),
          ]);
        setAndroidBackEnabled(mobileFlag);
        setIsMobile(mobileFlag);
        setDefaultDir(dir);
        setSettings(savedSettings);
        applyGlobalTypography(savedSettings);
        setVaults(list);
        setOpenStickyIds(openIds);
        const initialId =
          pendingAction?.kind === "openNote" && list.some((v) => v.id === pendingAction.vaultId)
            ? pendingAction.vaultId
            : lastActive && list.some((v) => v.id === lastActive)
            ? lastActive
            : list[0]?.id ?? null;
        setActiveVaultId(initialId);
        bootstrappedRef.current = true;

        if (pendingAction?.kind === "openNote") {
          try {
            const n = await api.getNote(pendingAction.vaultId, pendingAction.noteId);
            setEditingNote(n);
          } catch {
            // Vault may be locked
          }
        } else if (pendingAction?.kind === "needUnlockToast") {
          setToastMsg(
            tRef.current(
              "Destrave um cofre primeiro para criar uma nota rápida flutuante.",
              "Unlock a vault first to create a quick floating note."
            )
          );
        }
      } catch (err) {
        console.error("Erro ao inicializar app:", err);
      }
    })();
  }, []);

  // A pairing link that opened the app (the phone's camera reading the computer's QR code):
  // looked for at startup and each time the app comes back to the screen.
  useEffect(() => {
    const check = () => {
      if (document.visibilityState !== "visible") return;
      void api
        .lanTakePendingPairLink()
        .then((link) => {
          if (link) setPairLink(link);
        })
        .catch(() => {});
    };
    check();
    document.addEventListener("visibilitychange", check);
    window.addEventListener("focus", check);
    return () => {
      document.removeEventListener("visibilitychange", check);
      window.removeEventListener("focus", check);
    };
  }, []);

  // Persist active vault selection so waking from Tray Hibernate restores the same vault
  useEffect(() => {
    if (!bootstrappedRef.current) return;
    void api.setActiveVaultId(activeVaultId).catch(() => {});
  }, [activeVaultId]);

  // Keep global typography synced with settings
  useEffect(() => {
    applyGlobalTypography(settings);
  }, [settings.fontFamily, settings.fontSize]);

  // Auto-hide toast
  useEffect(() => {
    if (!toastMsg) return;
    const t = window.setTimeout(() => setToastMsg(null), 4000);
    return () => window.clearTimeout(t);
  }, [toastMsg]);

  // Load notes whenever active unlocked vault changes
  useEffect(() => {
    if (activeVault && activeVault.unlocked) {
      void loadNotes(activeVault.id);
    } else {
      setNotes([]);
    }
  }, [activeVault?.id, activeVault?.unlocked, loadNotes]);

  const createNewNote = useCallback(() => {
    if (!activeVault || !activeVault.unlocked) return;
    if (activeVault.retired) {
      setToastMsg(
        tRef.current(
          "Este cofre foi substituído por outro e não aceita notas novas.",
          "This vault was replaced by another one and takes no new notes."
        )
      );
      return;
    }
    const now = new Date().toISOString();
    const blank: Note = {
      id: "",
      title: "",
      contentHtml: "",
      plainText: "",
      color: "yellow",
      tags: selectedTag ? [selectedTag] : [],
      pinned: false,
      archived: false,
      deletedAt: null,
      attachments: [],
      createdAt: now,
      updatedAt: now,
      revision: 0,
    };
    setEditingNote(blank);
  }, [activeVault, selectedTag]);

  // Tray, global shortcut & real-time multi-window sync events
  useEffect(() => {
    let unlistenNew: (() => void) | undefined;
    let unlistenLock: (() => void) | undefined;
    let unlistenNeedUnlock: (() => void) | undefined;
    let unlistenNoteUpd: (() => void) | undefined;
    let unlistenNoteDel: (() => void) | undefined;
    let unlistenSettings: (() => void) | undefined;
    let unlistenStickyList: (() => void) | undefined;
    let unlistenVaultLocked: (() => void) | undefined;
    let unlistenMainOpen: (() => void) | undefined;
    let unlistenReloaded: (() => void) | undefined;
    let unlistenCloudStatus: (() => void) | undefined;
    let unlistenUnsent: (() => void) | undefined;
    let unlistenRefused: (() => void) | undefined;
    let unlistenRetired: (() => void) | undefined;

    api
      .onTrayEvent("tray:new-note", () => {
        createNewNote();
      })
      .then((fn) => (unlistenNew = fn));

    api
      .onTrayEvent("tray:locked-all", () => {
        clearAllBlobCache();
        setEditingNote(null);
        setNotes([]);
        void refreshVaults();
        void api.listOpenStickyIds().then(setOpenStickyIds);
      })
      .then((fn) => (unlistenLock = fn));

    api
      .onTrayEvent("shortcut:need-unlock", () => {
        setToastMsg(
          tRef.current(
            "Destrave um cofre primeiro para criar uma nota rápida flutuante.",
            "Unlock a vault first to create a quick floating note."
          )
        );
      })
      .then((fn) => (unlistenNeedUnlock = fn));

    api
      .onNoteUpdated((ev) => {
        if (ev.vaultId !== activeVaultId) return;
        setNotes((prev) => {
          const exists = prev.some((n) => n.id === ev.note.id);
          if (exists) {
            return prev.map((n) =>
              n.id === ev.note.id && ev.note.revision >= n.revision ? ev.note : n
            );
          }
          return [ev.note, ...prev];
        });
        void refreshVaults(ev.vaultId);
      })
      .then((fn) => (unlistenNoteUpd = fn));

    api
      .onNoteDeleted((ev) => {
        if (ev.vaultId !== activeVaultId) return;
        setNotes((prev) => prev.filter((n) => n.id !== ev.noteId));
        setEditingNote((curr) => (curr && curr.id === ev.noteId ? null : curr));
        void refreshVaults(ev.vaultId);
      })
      .then((fn) => (unlistenNoteDel = fn));

    api
      .onSettingsUpdated((next) => {
        setSettings(next);
        applyGlobalTypography(next);
      })
      .then((fn) => (unlistenSettings = fn));

    api
      .onStickyListChanged(() => {
        void api.listOpenStickyIds().then(setOpenStickyIds);
      })
      .then((fn) => (unlistenStickyList = fn));

    api
      .onVaultLocked((vid) => {
        clearBlobCacheForVault(vid);
        if (vid === activeVaultId) {
          setEditingNote(null);
          setNotes([]);
        }
        void refreshVaults();
      })
      .then((fn) => (unlistenVaultLocked = fn));

    api
      .onMainOpenNote(async ({ vaultId, noteId }) => {
        setActiveVaultId(vaultId);
        try {
          const n = await api.getNote(vaultId, noteId);
          setEditingNote(n);
        } catch {
          // Vault may be locked
        }
      })
      .then((fn) => (unlistenMainOpen = fn));

    api
      .onVaultNotesReloaded((ev) => {
        if (ev.vaultId === activeVaultId) {
          void loadNotes(ev.vaultId);
        }
        void refreshVaults();
        const originLabel =
          ev.source === "google-drive"
            ? "Google Drive"
            : ev.source === "onedrive"
            ? "OneDrive"
            : ev.source === "rede-local"
            ? tRef.current("Rede local", "Local network")
            : ev.source === "copia-recusada"
            ? tRef.current("Cópia recusada", "Refused copy")
            : tRef.current("Pasta sincronizada", "Synced folder");
        const parts: string[] = [];
        if (ev.notesAdded > 0)
          parts.push(tRef.current(`+${ev.notesAdded} nova(s)`, `+${ev.notesAdded} new`));
        if (ev.notesUpdated > 0)
          parts.push(
            tRef.current(`${ev.notesUpdated} atualizada(s)`, `${ev.notesUpdated} updated`)
          );
        if (ev.notesRemoved > 0)
          parts.push(
            tRef.current(`${ev.notesRemoved} excluída(s)`, `${ev.notesRemoved} deleted`)
          );
        if (ev.conflictsCreated > 0)
          parts.push(
            tRef.current(
              `${ev.conflictsCreated} conflito(s) preservado(s)`,
              `${ev.conflictsCreated} conflict(s) preserved`
            )
          );
        if (parts.length > 0) {
          setToastMsg(
            tRef.current(
              `Merge automático (${originLabel}): ${parts.join(", ")}.`,
              `Auto-merge (${originLabel}): ${parts.join(", ")}.`
            )
          );
        }
      })
      .then((fn) => (unlistenReloaded = fn));

    api
      .onCloudSyncStatus((ev) => {
        if (ev.vaultId === activeVaultId) {
          cloudSyncInFlightRef.current = ev.syncing;
          setCloudSyncing(ev.syncing);
        }
        if (!ev.syncing) {
          void refreshVaults();
        }
      })
      .then((fn) => (unlistenCloudStatus = fn));

    api
      .onCloudUnsentChanges(() => {
        void refreshVaults();
      })
      .then((fn) => (unlistenUnsent = fn));

    api
      .onRefusedCopiesChanged(() => {
        void refreshVaults();
      })
      .then((fn) => (unlistenRefused = fn));

    api
      .onVaultRetired(() => {
        void refreshVaults();
        setToastMsg(
          tRef.current(
            "Um cofre foi substituído por outro com chave nova em outro aparelho. Ele não aceita mais alterações: traga o cofre novo.",
            "A vault was replaced by a new one with a new key on another device. It takes no more changes: bring the new vault."
          )
        );
      })
      .then((fn) => (unlistenRetired = fn));

    return () => {
      unlistenNew?.();
      unlistenLock?.();
      unlistenNeedUnlock?.();
      unlistenNoteUpd?.();
      unlistenNoteDel?.();
      unlistenSettings?.();
      unlistenStickyList?.();
      unlistenVaultLocked?.();
      unlistenMainOpen?.();
      unlistenReloaded?.();
      unlistenCloudStatus?.();
      unlistenUnsent?.();
      unlistenRefused?.();
      unlistenRetired?.();
    };
  }, [createNewNote, refreshVaults, loadNotes, activeVaultId]);

  // Throttled user activity heartbeat for the Rust-managed inactivity auto-lock timer
  // (auto-lock & periodic cloud sync run in Rust so they stay active even when hibernated in tray)
  useEffect(() => {
    let lastSent = 0;
    const reportActivity = () => {
      const now = Date.now();
      if (now - lastSent < 15_000) return;
      lastSent = now;
      void api.reportUserActivity();
    };

    const events = ["mousemove", "keydown", "mousedown", "wheel", "touchstart"];
    events.forEach((ev) => window.addEventListener(ev, reportActivity, { passive: true }));
    reportActivity();

    return () => {
      events.forEach((ev) => window.removeEventListener(ev, reportActivity));
    };
  }, []);

  const handleSaveNote = async (note: Note): Promise<Note> => {
    if (!activeVault) throw new Error(t("Nenhum cofre ativo", "No active vault"));
    const saved = await api.saveNote(activeVault.id, note);
    setNotes((prev) => {
      const exists = prev.some((n) => n.id === saved.id);
      if (exists) return prev.map((n) => (n.id === saved.id ? saved : n));
      return [saved, ...prev];
    });
    void refreshVaults(activeVault.id);
    return saved;
  };

  const handleTogglePin = async (note: Note) => {
    await handleSaveNote({ ...note, pinned: !note.pinned });
  };

  const handleToggleArchive = async (note: Note) => {
    await handleSaveNote({ ...note, archived: !note.archived, pinned: false });
  };

  const handleMoveToTrash = async (note: Note) => {
    if (!note.id) return;
    await handleSaveNote({
      ...note,
      deletedAt: new Date().toISOString(),
      pinned: false,
      archived: false,
    });
  };

  const handleRestore = async (note: Note) => {
    await handleSaveNote({ ...note, deletedAt: null });
  };

  const handleDeletePermanent = async (note: Note) => {
    if (!activeVault) return;
    await api.deleteNotePermanently(activeVault.id, note.id);
    setNotes((prev) => prev.filter((n) => n.id !== note.id));
    void refreshVaults(activeVault.id);
  };

  const handleEmptyTrash = async () => {
    if (!activeVault) return;
    await api.emptyTrash(activeVault.id);
    setNotes((prev) => prev.filter((n) => !n.deletedAt));
    void refreshVaults(activeVault.id);
  };

  const handleDetachSticky = async (note: Note) => {
    if (!activeVault || !note.id) return;
    try {
      await api.openStickyNote(activeVault.id, note.id);
      const ids = await api.listOpenStickyIds();
      setOpenStickyIds(ids);
    } catch (err) {
      setToastMsg(
        `${t("Não foi possível abrir o Post-it flutuante", "Could not open floating sticky note")}: ${String(err)}`
      );
    }
  };

  const handleQuickFloatingNote = async () => {
    if (!activeVault || !activeVault.unlocked) return;
    try {
      await api.createQuickStickyNote(activeVault.id);
      const ids = await api.listOpenStickyIds();
      setOpenStickyIds(ids);
    } catch (err) {
      setToastMsg(
        `${t("Erro ao criar Post-it flutuante", "Error creating floating sticky note")}: ${String(err)}`
      );
    }
  };

  const handleChangeNoteColor = async (note: Note, colorId: string) => {
    await handleSaveNote({ ...note, color: colorId });
  };

  /** Runs a change asked on the board (card buttons, note menu). When it is refused the reason
   *  is shown, instead of the button seeming to do nothing. */
  const boardAction = (action: Promise<unknown>) => {
    void action.catch((err) =>
      setToastMsg(
        `${t("Não foi possível fazer a alteração", "The change could not be made")}: ${String(err)}`
      )
    );
  };

  const openNoteContextMenu = (e: React.MouseEvent, note: Note, inTrash: boolean) => {
    // A long touch picks the note up; its menu opens on release instead (see onPointerUp)
    if (pendingDragRef.current?.touch || activeDragRef.current?.touch) return;
    const isFloating = openStickyIds.includes(note.id);
    const copyText: ContextMenuEntry = {
      type: "item",
      id: "copy-text",
      label: t("Copiar texto da nota", "Copy note text"),
      icon: <Copy className="w-3.5 h-3.5" />,
      onSelect: () => {
        const text = [note.title, note.plainText].filter(Boolean).join("\n\n");
        void navigator.clipboard.writeText(text).then(() => {
          setToastMsg(
            t(
              "Texto da nota copiado para a área de transferência.",
              "Note text copied to clipboard."
            )
          );
        });
      },
    };
    const entries: ContextMenuEntry[] = activeVault?.retired
      ? [
          // The vault takes no changes: only what reads
          {
            type: "item",
            id: "open",
            label: t("Visualizar nota", "View note"),
            icon: <ExternalLink className="w-3.5 h-3.5" />,
            onSelect: () => setEditingNote(note),
          },
          copyText,
        ]
      : inTrash
      ? [
          {
            type: "item",
            id: "open",
            label: t("Visualizar nota", "View note"),
            icon: <ExternalLink className="w-3.5 h-3.5" />,
            onSelect: () => setEditingNote(note),
          },
          {
            type: "item",
            id: "restore",
            label: t("Restaurar da lixeira", "Restore from trash"),
            icon: <RotateCcw className="w-3.5 h-3.5" />,
            onSelect: () => boardAction(handleRestore(note)),
          },
          { type: "divider", id: "div-trash" },
          {
            type: "item",
            id: "delete-perm",
            label: t("Excluir permanentemente", "Delete permanently"),
            icon: <Trash2 className="w-3.5 h-3.5" />,
            danger: true,
            onSelect: () => boardAction(handleDeletePermanent(note)),
          },
        ]
      : [
          {
            type: "item",
            id: "open",
            label: t("Abrir nota", "Open note"),
            icon: <ExternalLink className="w-3.5 h-3.5" />,
            onSelect: () => setEditingNote(note),
          },
          // Floating sticky notes are Windows only
          ...(isMobile
            ? []
            : [
                {
                  type: "item" as const,
                  id: "sticky",
                  label: isFloating
                    ? t("Focar Post-it flutuante", "Focus floating sticky note")
                    : t("Destacar como Post-it flutuante", "Pop out as floating sticky note"),
                  icon: <PictureInPicture2 className="w-3.5 h-3.5" />,
                  onSelect: () => void handleDetachSticky(note),
                },
              ]),
          { type: "divider", id: "div-1" },
          {
            type: "item",
            id: "pin",
            label: note.pinned ? t("Desafixar do topo", "Unpin from top") : t("Fixar no topo", "Pin to top"),
            icon: <Pin className="w-3.5 h-3.5" />,
            onSelect: () => boardAction(handleTogglePin(note)),
          },
          {
            type: "item",
            id: "archive",
            label: note.archived ? t("Desarquivar", "Unarchive") : t("Arquivar nota", "Archive note"),
            icon: <Archive className="w-3.5 h-3.5" />,
            onSelect: () => boardAction(handleToggleArchive(note)),
          },
          copyText,
          { type: "divider", id: "div-colors" },
          {
            type: "colors",
            id: "colors",
            currentColor: note.color,
            customColors: settings.customColors,
            onSelectColor: (colorId) => boardAction(handleChangeNoteColor(note, colorId)),
          },
          { type: "divider", id: "div-danger" },
          {
            type: "item",
            id: "trash",
            label: t("Mover para a lixeira", "Move to trash"),
            icon: <Trash2 className="w-3.5 h-3.5" />,
            danger: true,
            onSelect: () => boardAction(handleMoveToTrash(note)),
          },
        ];

    setContextMenu({ x: e.clientX, y: e.clientY, entries });
  };
  noteMenuRef.current = (x, y, note, inTrash) =>
    openNoteContextMenu({ clientX: x, clientY: y } as React.MouseEvent, note, inTrash);

  /** The ways to add a vault: create, bring from a cloud or computer, open a folder, restore. */
  const addVaultEntries = (): ContextMenuEntry[] => {
    const open = (show: () => void) => () => {
      setMobileSidebarOpen(false);
      show();
    };
    return [
      {
        type: "item",
        id: "create",
        label: t("Criar novo cofre", "Create new vault"),
        icon: <Plus className="w-3.5 h-3.5" />,
        onSelect: open(() => setShowCreateVault(true)),
      },
      { type: "divider", id: "d1" },
      {
        type: "item",
        id: "cloud",
        label: t("Trazer da nuvem", "Bring from the cloud"),
        icon: <CloudDownload className="w-3.5 h-3.5" />,
        onSelect: open(() => setShowCloudImport(true)),
      },
      {
        type: "item",
        id: "lan",
        label: t("Trazer de um computador pareado", "Bring from a paired computer"),
        icon: <Wifi className="w-3.5 h-3.5" />,
        onSelect: open(() => setShowLanImport(true)),
      },
      ...(isMobile
        ? []
        : [
            {
              type: "item" as const,
              id: "folder",
              label: t("Abrir pasta de cofre neste computador", "Open a vault folder on this computer"),
              icon: <FolderOpen className="w-3.5 h-3.5" />,
              onSelect: open(() => setShowOpenVault(true)),
            },
          ]),
      {
        type: "item",
        id: "backup",
        label: t("Restaurar de um .sbackup", "Restore from a .sbackup"),
        icon: <HardDriveDownload className="w-3.5 h-3.5" />,
        onSelect: open(() => setShowImportBackup(true)),
      },
    ];
  };

  /** Opens Settings on a tab, closing what led there. */
  const openSettingsOn = (tab: SettingsTab) => {
    setShowCloudImport(false);
    setShowLanImport(false);
    setSettingsTab(tab);
    setSettingsOnMenu(false);
    setShowSettings(true);
  };

  const openVaultContextMenu = (e: React.MouseEvent, v: VaultSummary) => {
    e.preventDefault();
    e.stopPropagation();
    const entries: ContextMenuEntry[] = [];

    if (v.id !== activeVaultId) {
      entries.push({
        type: "item",
        id: "select",
        label: t("Abrir cofre", "Open vault"),
        icon: <FolderOpen className="w-3.5 h-3.5" />,
        onSelect: () => {
          setActiveVaultId(v.id);
          setSelectedTag(null);
          setSection("notes");
        },
      });
    }

    if (v.encrypted && v.unlocked) {
      entries.push({
        type: "item",
        id: "lock",
        label: t("Trancar cofre", "Lock vault"),
        icon: <Lock className="w-3.5 h-3.5" />,
        onSelect: () => {
          void (async () => {
            await api.lockVault(v.id);
            clearBlobCacheForVault(v.id);
            if (activeVaultId === v.id) {
              setEditingNote(null);
              setNotes([]);
            }
            await refreshVaults(activeVaultId);
          })();
        },
      });
    }

    if (v.unlocked && (v.cloudSync || v.lanSync)) {
      entries.push({
        type: "item",
        id: "sync",
        label: v.cloudSync
          ? t("Sincronizar com a nuvem", "Sync with cloud")
          : t("Sincronizar com o computador", "Sync with the computer"),
        icon: <RefreshCw className="w-3.5 h-3.5" />,
        disabled: cloudSyncing,
        onSelect: () => {
          if (cloudSyncInFlightRef.current) return;
          cloudSyncInFlightRef.current = true;
          setCloudSyncing(true);
          void (async () => {
            try {
              const rep = await api.cloudSyncVault(v.id);
              await refreshVaults(activeVaultId);
              if (activeVaultId === v.id) await loadNotes(v.id);
              setToastMsg(
                `${v.cloudSync ? t("Nuvem", "Cloud") : t("Rede local", "Local network")} (${v.name}): ${rep.message}`
              );
            } catch (err) {
              setToastMsg(splitError(err).message);
            } finally {
              cloudSyncInFlightRef.current = false;
              setCloudSyncing(false);
            }
          })();
        },
      });
    }

    entries.push({
      type: "item",
      id: "copy-path",
      label: t("Copiar caminho da pasta", "Copy folder path"),
      icon: <Copy className="w-3.5 h-3.5" />,
      onSelect: () => {
        void navigator.clipboard.writeText(v.path).then(() => {
          setToastMsg(t("Caminho da pasta do cofre copiado.", "Vault folder path copied."));
        });
      },
    });

    entries.push({ type: "divider", id: "div-del" });
    entries.push({
      type: "item",
      id: "delete",
      label: t("Remover / Excluir cofre...", "Remove / Delete vault..."),
      icon: <Trash2 className="w-3.5 h-3.5" />,
      danger: true,
      onSelect: () => setVaultToDelete(v),
    });

    setContextMenu({ x: e.clientX, y: e.clientY, entries });
  };

  const openBoardContextMenu = (e: React.MouseEvent) => {
    if (!activeVault || !activeVault.unlocked || activeVault.retired || section === "trash") return;
    e.preventDefault();
    setContextMenu({
      x: e.clientX,
      y: e.clientY,
      entries: [
        {
          type: "item",
          id: "new-note",
          label: t("Novo Post-it", "New Note"),
          icon: <Plus className="w-3.5 h-3.5" />,
          onSelect: createNewNote,
        },
        // Floating sticky notes are Windows only
        ...(isMobile
          ? []
          : [
              {
                type: "item" as const,
                id: "new-floating",
                label: t("Novo Post-it flutuante", "New Floating Note"),
                icon: <PictureInPicture2 className="w-3.5 h-3.5" />,
                onSelect: () => void handleQuickFloatingNote(),
              },
            ]),
      ],
    });
  };

  const handleLockCurrent = async () => {
    if (!activeVault) return;
    await api.lockVault(activeVault.id);
    clearBlobCacheForVault(activeVault.id);
    setEditingNote(null);
    setNotes([]);
    await refreshVaults(activeVault.id);
  };

  const handleCloudSyncNow = async () => {
    if (
      !activeVault ||
      !activeVault.unlocked ||
      !(activeVault.cloudSync || activeVault.lanSync) ||
      cloudSyncInFlightRef.current
    ) {
      return;
    }
    cloudSyncInFlightRef.current = true;
    setCloudSyncing(true);
    try {
      const rep = await api.cloudSyncVault(activeVault.id);
      await loadNotes(activeVault.id);
      await refreshVaults(activeVault.id);
      setToastMsg(rep.message);
    } catch (err) {
      setToastMsg(splitError(err).message);
    } finally {
      cloudSyncInFlightRef.current = false;
      setCloudSyncing(false);
    }
  };

  const handleOpenNote = useCallback((note: Note) => {
    if (Date.now() < suppressClickUntilRef.current) return;
    setEditingNote(note);
  }, []);

  // Keep latest state/callbacks accessible inside window pointer listeners without stale closures
  const dragContextRef = useRef({
    notes,
    section,
    activeVault,
    handleSaveNote,
    handleMoveToTrash,
  });
  dragContextRef.current = {
    notes,
    section,
    activeVault,
    handleSaveNote,
    handleMoveToTrash,
  };

  const stopAutoScroll = useCallback(() => {
    if (autoScrollRafRef.current !== null) {
      window.cancelAnimationFrame(autoScrollRafRef.current);
      autoScrollRafRef.current = null;
    }
  }, []);

  const clearPendingDrag = useCallback(() => {
    const pending = pendingDragRef.current;
    if (pending) {
      if (pending.holdTimer !== null) {
        window.clearTimeout(pending.holdTimer);
      }
      pendingDragRef.current = null;
    }
  }, []);

  const startAutoScroll = useCallback(() => {
    stopAutoScroll();
    const tick = () => {
      if (!activeDragRef.current) {
        autoScrollRafRef.current = null;
        return;
      }
      const container = boardScrollRef.current;
      if (container) {
        const rect = container.getBoundingClientRect();
        const { x, y } = pointerPosRef.current;
        if (x >= rect.left && x <= rect.right) {
          const edge = 56;
          if (y < rect.top + edge && y > rect.top - 40) {
            const intensity = Math.max(0.2, (rect.top + edge - y) / edge);
            container.scrollTop -= Math.round(14 * intensity);
          } else if (y > rect.bottom - edge && y < rect.bottom + 40) {
            const intensity = Math.max(0.2, (y - (rect.bottom - edge)) / edge);
            container.scrollTop += Math.round(14 * intensity);
          }
        }
      }
      autoScrollRafRef.current = window.requestAnimationFrame(tick);
    };
    autoScrollRafRef.current = window.requestAnimationFrame(tick);
  }, [stopAutoScroll]);

  const activateDrag = useCallback(
    (pending: PendingDrag, clientX: number, clientY: number) => {
      clearPendingDrag();
      const currentNotes = dragContextRef.current.notes;
      originalNotesRef.current = currentNotes;
      dragPreviewNotesRef.current = currentNotes;
      setDragPreviewNotes(currentNotes);
      lastSwapRef.current = null;
      pointerPosRef.current = { x: clientX, y: clientY };

      const drag: ActiveDrag = {
        touch: pending.touch,
        startX: pending.startX,
        startY: pending.startY,
        moved: false,
        note: pending.note,
        originSection: pending.originSection,
        initialPinned: pending.note.pinned,
        previewPinned: pending.note.pinned,
        offsetX: pending.offsetX,
        offsetY: pending.offsetY,
        width: Math.min(Math.max(pending.width, 200), 320),
        initialLeft: clientX - pending.offsetX,
        initialTop: clientY - pending.offsetY,
        hoveredSidebarTarget: null,
      };
      activeDragRef.current = drag;
      setActiveDrag(drag);
      setContextMenu(null);
      document.body.style.userSelect = "none";
      document.body.style.cursor = "grabbing";
      if (pending.touch) navigator.vibrate?.(15);
      startAutoScroll();
    },
    [clearPendingDrag, startAutoScroll]
  );

  const updateDragAtPoint = useCallback((clientX: number, clientY: number) => {
    const drag = activeDragRef.current;
    if (!drag) return;

    pointerPosRef.current = { x: clientX, y: clientY };
    if (drag.touch && !drag.moved) {
      if (Math.hypot(clientX - drag.startX, clientY - drag.startY) < TOUCH_SLOP_PX) return;
      drag.moved = true;
    }

    if (dragOverlayRef.current) {
      const left = clientX - drag.offsetX;
      const top = clientY - drag.offsetY;
      dragOverlayRef.current.style.transform = `translate3d(${left}px, ${top}px, 0)`;
    }

    // 1. Check sidebar drop targets first (Arquivadas, Lixeira, Notas)
    let hitSidebar: NavSection | null = null;
    const sidebarTargets = document.querySelectorAll<HTMLElement>("[data-sidebar-drop]");
    for (const el of sidebarTargets) {
      const rect = el.getBoundingClientRect();
      const pad = 4;
      if (
        clientX >= rect.left - pad &&
        clientX <= rect.right + pad &&
        clientY >= rect.top - pad &&
        clientY <= rect.bottom + pad
      ) {
        const target = el.dataset.sidebarDrop as NavSection | undefined;
        if (target && target !== drag.originSection) {
          hitSidebar = target;
        }
        break;
      }
    }

    if (hitSidebar !== drag.hoveredSidebarTarget) {
      drag.hoveredSidebarTarget = hitSidebar;
      setActiveDrag({ ...drag });
    }

    if (hitSidebar) {
      return;
    }

    // 2. Check grid cards for live reordering
    const preview = dragPreviewNotesRef.current;
    if (!preview) return;

    const cardEls = document.querySelectorAll<HTMLElement>("[data-note-card-id]");
    let hitCardId: string | null = null;
    for (const el of cardEls) {
      const rect = el.getBoundingClientRect();
      if (
        clientX >= rect.left &&
        clientX <= rect.right &&
        clientY >= rect.top &&
        clientY <= rect.bottom
      ) {
        hitCardId = el.dataset.noteCardId ?? null;
        break;
      }
    }

    if (hitCardId && hitCardId !== drag.note.id) {
      const lastSwap = lastSwapRef.current;
      if (
        lastSwap &&
        lastSwap.id === hitCardId &&
        Math.hypot(clientX - lastSwap.x, clientY - lastSwap.y) < 28
      ) {
        return;
      }

      const fromIdx = preview.findIndex((n) => n.id === drag.note.id);
      const toIdx = preview.findIndex((n) => n.id === hitCardId);
      if (fromIdx !== -1 && toIdx !== -1 && fromIdx !== toIdx) {
        const next = [...preview];
        const [moved] = next.splice(fromIdx, 1);
        const targetNote = preview[toIdx];
        if (drag.originSection === "notes" && moved.pinned !== targetNote.pinned) {
          next.splice(toIdx, 0, { ...moved, pinned: targetNote.pinned });
          drag.previewPinned = targetNote.pinned;
          setActiveDrag({ ...drag });
        } else {
          next.splice(toIdx, 0, moved);
        }
        dragPreviewNotesRef.current = next;
        setDragPreviewNotes(next);
        lastSwapRef.current = { id: hitCardId, x: clientX, y: clientY };
      }
      return;
    }

    // 3. Allow dropping into empty space of the Pinned or Regular section to pin/unpin
    if (!hitCardId && drag.originSection === "notes") {
      const sections = document.querySelectorAll<HTMLElement>("[data-drop-section]");
      for (const el of sections) {
        const rect = el.getBoundingClientRect();
        if (
          clientX >= rect.left &&
          clientX <= rect.right &&
          clientY >= rect.top &&
          clientY <= rect.bottom
        ) {
          const secKind = el.dataset.dropSection;
          if (secKind === "pinned" && !drag.previewPinned) {
            const fromIdx = preview.findIndex((n) => n.id === drag.note.id);
            if (fromIdx !== -1) {
              const next = [...preview];
              const [moved] = next.splice(fromIdx, 1);
              let lastPinnedIdx = -1;
              next.forEach((n, idx) => {
                if (!n.deletedAt && !n.archived && n.pinned) lastPinnedIdx = idx;
              });
              next.splice(lastPinnedIdx + 1, 0, { ...moved, pinned: true });
              drag.previewPinned = true;
              dragPreviewNotesRef.current = next;
              setDragPreviewNotes(next);
              setActiveDrag({ ...drag });
            }
          } else if (secKind === "regular" && drag.previewPinned) {
            const fromIdx = preview.findIndex((n) => n.id === drag.note.id);
            if (fromIdx !== -1) {
              const next = [...preview];
              const [moved] = next.splice(fromIdx, 1);
              const firstRegularIdx = next.findIndex(
                (n) => !n.deletedAt && !n.archived && !n.pinned
              );
              const insertAt = firstRegularIdx === -1 ? next.length : firstRegularIdx;
              next.splice(insertAt, 0, { ...moved, pinned: false });
              drag.previewPinned = false;
              dragPreviewNotesRef.current = next;
              setDragPreviewNotes(next);
              setActiveDrag({ ...drag });
            }
          }
          break;
        }
      }
    }
  }, []);

  const finishDrag = useCallback(
    (cancelled: boolean) => {
      clearPendingDrag();
      stopAutoScroll();
      releaseTouchBlockRef.current?.();
      document.body.style.userSelect = "";
      document.body.style.cursor = "";

      const drag = activeDragRef.current;
      if (!drag) return;

      const finalNotes = dragPreviewNotesRef.current;
      const origNotes = originalNotesRef.current;

      activeDragRef.current = null;
      dragPreviewNotesRef.current = null;
      originalNotesRef.current = null;
      lastSwapRef.current = null;
      suppressClickUntilRef.current = Date.now() + 280;

      setActiveDrag(null);
      setDragPreviewNotes(null);

      if (cancelled) return;

      const ctx = dragContextRef.current;

      // Sidebar drop actions: Lixeira / Arquivadas / Notas
      if (drag.hoveredSidebarTarget) {
        const target = drag.hoveredSidebarTarget;
        if (target === "trash") {
          void ctx
            .handleMoveToTrash(drag.note)
            .then(() => setToastMsg(tRef.current("Nota movida para a lixeira.", "Note moved to trash.")))
            .catch(() =>
              setToastMsg(
                tRef.current(
                  "Não foi possível mover a nota para a lixeira.",
                  "Could not move note to trash."
                )
              )
            );
        } else if (target === "archived") {
          const updated: Note = {
            ...drag.note,
            deletedAt: null,
            archived: true,
            pinned: false,
          };
          void ctx
            .handleSaveNote(updated)
            .then(() =>
              setToastMsg(
                drag.originSection === "trash"
                  ? tRef.current("Nota restaurada e arquivada.", "Note restored and archived.")
                  : tRef.current("Nota arquivada.", "Note archived.")
              )
            )
            .catch(() =>
              setToastMsg(tRef.current("Não foi possível arquivar a nota.", "Could not archive note."))
            );
        } else if (target === "notes") {
          const updated: Note = {
            ...drag.note,
            deletedAt: null,
            archived: false,
          };
          void ctx
            .handleSaveNote(updated)
            .then(() =>
              setToastMsg(
                drag.originSection === "trash"
                  ? tRef.current("Nota restaurada da lixeira.", "Note restored from trash.")
                  : tRef.current("Nota desarquivada.", "Note unarchived.")
              )
            )
            .catch(() =>
              setToastMsg(
                tRef.current(
                  "Não foi possível mover a nota para Notas.",
                  "Could not move note to Notes."
                )
              )
            );
        }
        return;
      }

      // Board reorder persistence
      if (!finalNotes || !origNotes || !ctx.activeVault) return;
      const orderChanged =
        finalNotes.length === origNotes.length &&
        finalNotes.some((n, idx) => n.id !== origNotes[idx].id);
      const pinChanged = drag.previewPinned !== drag.initialPinned;

      if (!orderChanged && !pinChanged) return;

      const vaultId = ctx.activeVault.id;
      const orderedIds = finalNotes.map((n) => n.id);
      const pinChange = pinChanged
        ? { noteId: drag.note.id, pinned: drag.previewPinned }
        : undefined;

      // Optimistic UI update before persisting
      setNotes(finalNotes);

      void api
        .reorderNotes(vaultId, orderedIds, pinChange)
        .then((persisted) => {
          setNotes(persisted);
        })
        .catch((err) => {
          console.error("Erro ao reordenar notas:", err);
          setNotes(origNotes);
          setToastMsg(
            tRef.current(
              "Não foi possível salvar a nova ordem das notas.",
              "Could not save the new note order."
            )
          );
        });
    },
    [clearPendingDrag, stopAutoScroll]
  );

  // Global listeners while a drag is pending or active
  useEffect(() => {
    const onPointerMove = (e: PointerEvent) => {
      const pending = pendingDragRef.current;
      if (pending && e.pointerId === pending.pointerId) {
        const dist = Math.hypot(e.clientX - pending.startX, e.clientY - pending.startY);
        if (pending.touch) {
          // Moving before the hold is up is scrolling, not picking the note up
          if (dist >= TOUCH_SLOP_PX) {
            clearPendingDrag();
            releaseTouchBlockRef.current?.();
          }
          return;
        }
        if (dist >= 6) {
          activateDrag(pending, e.clientX, e.clientY);
          updateDragAtPoint(e.clientX, e.clientY);
        }
        return;
      }
      if (activeDragRef.current) {
        updateDragAtPoint(e.clientX, e.clientY);
      }
    };

    const onPointerUp = (e: PointerEvent) => {
      const drag = activeDragRef.current;
      if (drag?.touch && !drag.moved) {
        // Held and released without moving: the note's menu, as a long press opened before
        finishDrag(true);
        noteMenuRef.current(e.clientX, e.clientY, drag.note, drag.originSection === "trash");
        return;
      }
      if (pendingDragRef.current || activeDragRef.current) {
        finishDrag(false);
      }
    };

    const onPointerCancel = () => {
      if (pendingDragRef.current || activeDragRef.current) {
        finishDrag(true);
      }
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && (pendingDragRef.current || activeDragRef.current)) {
        finishDrag(true);
      }
    };

    const onWindowBlur = () => {
      if (pendingDragRef.current || activeDragRef.current) {
        finishDrag(true);
      }
    };

    // Android's long press arrives as `contextmenu`: it picks a held note up, and while a note
    // is held it opens no menu (the card under the finger may already be its placeholder)
    const onContextMenu = (e: MouseEvent) => {
      const pending = pendingDragRef.current;
      const active = activeDragRef.current;
      if (!pending?.touch && !active?.touch) return;
      e.preventDefault();
      e.stopPropagation();
      if (pending?.touch) {
        activateDrag(pending, pending.startX, pending.startY);
      }
    };

    // While a note is held the finger must not scroll the board. The WebView decides when a touch
    // starts whether its moves may be cancelled, by whether a blocking listener is there then:
    // this one always is, and cancels only while a note is held.
    const onTouchMove = (e: TouchEvent) => {
      if (activeDragRef.current?.touch && e.cancelable) e.preventDefault();
    };

    window.addEventListener("contextmenu", onContextMenu, true);
    window.addEventListener("touchmove", onTouchMove, { passive: false });
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    window.addEventListener("pointercancel", onPointerCancel);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", onWindowBlur);

    return () => {
      window.removeEventListener("contextmenu", onContextMenu, true);
      window.removeEventListener("touchmove", onTouchMove);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      window.removeEventListener("pointercancel", onPointerCancel);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", onWindowBlur);
      clearPendingDrag();
      stopAutoScroll();
      document.body.style.userSelect = "";
      document.body.style.cursor = "";
    };
  }, [activateDrag, updateDragAtPoint, finishDrag, clearPendingDrag, stopAutoScroll]);

  // Cancel any active drag if the vault locks or switches
  useEffect(() => {
    if (!activeVault?.unlocked) {
      finishDrag(true);
    }
  }, [activeVault?.id, activeVault?.unlocked, finishDrag]);

  const handleNoteDragPointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>, note: Note) => {
      const touch = e.pointerType === "touch";
      if (e.button !== 0 || !activeVault?.unlocked) return;
      const targetEl = e.target as HTMLElement | null;
      if (targetEl?.closest("button, a, input, [data-no-drag='true']")) {
        return;
      }

      clearPendingDrag();
      const cardRect = e.currentTarget.getBoundingClientRect();
      const startX = e.clientX;
      const startY = e.clientY;
      const offsetX = Math.min(Math.max(startX - cardRect.left, 16), cardRect.width - 16);
      const offsetY = Math.min(Math.max(startY - cardRect.top, 12), Math.min(cardRect.height - 12, 80));

      const pending: PendingDrag = {
        note,
        originSection: section,
        startX,
        startY,
        offsetX,
        offsetY,
        width: cardRect.width,
        pointerId: e.pointerId,
        touch,
        holdTimer: window.setTimeout(() => {
          if (pendingDragRef.current === pending) {
            activateDrag(pending, pending.startX, pending.startY);
          }
        }, touch ? TOUCH_HOLD_MS : 220),
      };
      pendingDragRef.current = pending;

      if (touch && e.target instanceof Element) {
        // Once the note is picked up the finger must not scroll the board. The touched element
        // may leave the page (the card becomes a placeholder), and its touch events then no
        // longer reach the window: the blocker goes on the element itself.
        releaseTouchBlockRef.current?.();
        const touched = e.target;
        const block = (ev: Event) => {
          if (activeDragRef.current) ev.preventDefault();
        };
        touched.addEventListener("touchmove", block, { passive: false });
        releaseTouchBlockRef.current = () => {
          touched.removeEventListener("touchmove", block);
          releaseTouchBlockRef.current = null;
        };
      }
    },
    [activeVault?.unlocked, section, clearPendingDrag, activateDrag]
  );

  const displayedNotes = dragPreviewNotes ?? notes;

  const allTags = useMemo(() => {
    const set = new Set<string>();
    notes
      .filter((n) => !n.deletedAt)
      .forEach((n) => n.tags.forEach((t) => set.add(t)));
    return Array.from(set).sort();
  }, [notes]);

  const filteredNotes = useMemo(() => {
    const q = search.trim().toLowerCase();
    return displayedNotes.filter((n) => {
      if (section === "trash" && !n.deletedAt) return false;
      if (section === "archived" && (n.deletedAt || !n.archived)) return false;
      if (section === "notes" && (n.deletedAt || n.archived)) return false;
      if (selectedTag && !n.tags.includes(selectedTag)) return false;
      if (!q) return true;
      return (
        n.title.toLowerCase().includes(q) ||
        n.plainText.toLowerCase().includes(q) ||
        n.tags.some((t) => t.toLowerCase().includes(q))
      );
    });
  }, [displayedNotes, section, selectedTag, search]);

  const pinnedNotes = useMemo(
    () => (section === "notes" ? filteredNotes.filter((n) => n.pinned) : []),
    [filteredNotes, section]
  );
  const regularNotes = useMemo(
    () => (section === "notes" ? filteredNotes.filter((n) => !n.pinned) : filteredNotes),
    [filteredNotes, section]
  );

  const theme = settings.theme;
  const isModern = theme === "modern";
  const deskClass =
    theme === "classic" ? "desk-classic" : theme === "minimal" ? "desk-minimal" : "desk-modern";

  const sidebarClass =
    theme === "classic"
      ? "bg-[#faf7f2] border-r border-[#e2dacb] text-[#292524]"
      : theme === "minimal"
      ? "bg-white border-r border-slate-200 text-slate-800"
      : "bg-slate-950/60 backdrop-blur-xl border-r border-white/10 text-slate-100";

  const topbarClass =
    theme === "classic"
      ? "bg-[#faf7f2]/90 border-b border-[#e2dacb] text-[#292524]"
      : theme === "minimal"
      ? "bg-white/90 border-b border-slate-200 text-slate-800"
      : "bg-slate-950/40 backdrop-blur-md border-b border-white/10 text-slate-100";

  return (
    <div className={`h-[100dvh] w-screen flex overflow-hidden relative safe-pt ${deskClass}`}>
      {/* Mobile Drawer Backdrop */}
      {mobileSidebarOpen && (
        <div
          onClick={() => setMobileSidebarOpen(false)}
          className="fixed inset-0 z-30 bg-black/45 backdrop-blur-[1px] md:hidden"
        />
      )}

      {/* Left Sidebar (fixed on desktop, slide-over drawer on mobile) */}
      <aside
        className={`fixed inset-y-0 left-0 z-40 w-64 md:w-60 md:static md:z-auto shrink-0 flex flex-col safe-pt safe-pb transition-transform duration-200 ease-out ${
          mobileSidebarOpen ? "translate-x-0 shadow-2xl" : "-translate-x-full md:translate-x-0"
        } ${sidebarClass}`}
      >
        {/* Brand */}
        <div className="px-4 py-3.5 flex items-center justify-between border-b border-current/10">
          <div className="flex items-center gap-2">
            <span className="w-7 h-7 rounded-md bg-[#facc15] border border-[#ca8a04]/60 shadow-sm flex items-center justify-center text-[#422006] font-black text-sm">
              A
            </span>
            <div>
              <div className="font-bold text-sm leading-none">A Note</div>
              <div className="text-[10px] opacity-60 mt-0.5">
                {t("Post-it Criptografado", "Encrypted Sticky Notes")}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-1">
            <button
              onClick={() => {
                setMobileSidebarOpen(false);
                setSettingsOnMenu(true);
                setShowSettings(true);
              }}
              title={t("Configurações", "Settings")}
              className="p-1.5 rounded-lg hover:bg-black/10 opacity-75 hover:opacity-100"
            >
              <Settings className="w-4 h-4" />
            </button>
            <button
              onClick={() => setMobileSidebarOpen(false)}
              title={t("Fechar menu", "Close menu")}
              className="p-1.5 rounded-lg hover:bg-black/10 opacity-75 hover:opacity-100 md:hidden"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Vaults Section */}
        <div className="p-3 space-y-1.5 border-b border-current/10">
          <div className="flex items-center justify-between px-1">
            <span className="text-[11px] font-bold uppercase tracking-wider opacity-60">
              {t("Cofres", "Vaults")} ({vaults.length})
            </span>
            <button
              onClick={(e) => {
                const rect = e.currentTarget.getBoundingClientRect();
                setContextMenu({ x: rect.left, y: rect.bottom + 4, entries: addVaultEntries() });
              }}
              title={t("Adicionar cofre", "Add vault")}
              aria-label={t("Adicionar cofre", "Add vault")}
              className="p-1 rounded hover:bg-black/10 opacity-75 hover:opacity-100"
            >
              <Plus className="w-3.5 h-3.5" />
            </button>
          </div>

          <div className="space-y-1 max-h-40 overflow-y-auto">
            {vaults.map((v) => {
              const active = v.id === activeVaultId;
              return (
                <div
                  key={v.id}
                  onContextMenu={(e) => openVaultContextMenu(e, v)}
                  className={`group w-full rounded-lg flex items-center gap-1 pr-1 text-xs transition ${
                    active
                      ? isModern
                        ? "bg-cyan-500/20 text-cyan-200 font-semibold border border-cyan-400/25"
                        : "bg-[#fef08a] text-[#422006] font-bold shadow-sm border border-[#eab308]/50"
                      : "hover:bg-black/5 opacity-85"
                  }`}
                >
                  <button
                    type="button"
                    onClick={() => {
                      setActiveVaultId(v.id);
                      setSelectedTag(null);
                      setSection("notes");
                      setMobileSidebarOpen(false);
                    }}
                    className="flex-1 min-w-0 px-2.5 py-2 text-left flex items-center justify-between gap-2"
                  >
                    <span className="flex items-center gap-2 truncate">
                      {v.encrypted ? (
                        v.unlocked ? (
                          <LockOpen className="w-3.5 h-3.5 shrink-0 text-emerald-600" />
                        ) : (
                          <Lock className="w-3.5 h-3.5 shrink-0 text-amber-600" />
                        )
                      ) : (
                        <StickyNote className="w-3.5 h-3.5 shrink-0 opacity-70" />
                      )}
                      <span className="truncate">{v.name}</span>
                    </span>
                    <span className="flex items-center gap-1 shrink-0">
                      {v.retired && (
                        <span
                          title={t(
                            "Cofre substituído por outro com chave nova: só para conferência",
                            "Vault replaced by a new one with a new key: only to be checked"
                          )}
                        >
                          <Archive className="w-3 h-3 opacity-70" />
                        </span>
                      )}
                      {(v.refusedCopies?.length ?? 0) > 0 && (
                        <span
                          title={t(
                            "Há um arquivo recusado na pasta deste cofre. Veja em Configurações > Sincronização.",
                            "There is a refused file in this vault's folder. See Settings > Sync."
                          )}
                        >
                          <AlertTriangle className="w-3 h-3 text-amber-600" />
                        </span>
                      )}
                      {v.cloudSync && (
                        <span
                          title={
                            v.cloudSync.lastSyncFailed
                              ? t(
                                  `A última sincronização com o ${PROVIDER_LABELS[v.cloudSync.provider]} falhou`,
                                  `The last sync with ${PROVIDER_LABELS[v.cloudSync.provider]} failed`
                                ) +
                                (v.cloudSync.hasUnsentChanges
                                  ? t(
                                      ". Há alterações só neste aparelho.",
                                      ". Some changes are only on this device."
                                    )
                                  : "")
                              : v.cloudSync.hasUnsentChanges
                              ? t(
                                  `Alterações ainda não enviadas ao ${PROVIDER_LABELS[v.cloudSync.provider]}`,
                                  `Changes not yet sent to ${PROVIDER_LABELS[v.cloudSync.provider]}`
                                )
                              : t(
                                  `Guardado no ${PROVIDER_LABELS[v.cloudSync.provider]}`,
                                  `Kept on ${PROVIDER_LABELS[v.cloudSync.provider]}`
                                )
                          }
                        >
                          {v.cloudSync.hasUnsentChanges && !v.cloudSync.lastSyncFailed ? (
                            <CloudUpload className="w-3 h-3 text-amber-600" />
                          ) : (
                            <Cloud
                              className={`w-3 h-3 ${
                                v.cloudSync.lastSyncFailed ? "text-rose-600" : "text-sky-600"
                              }`}
                            />
                          )}
                        </span>
                      )}
                      {v.lanSync && (
                        <span
                          title={
                            v.lanSync.lastSyncFailed
                              ? t(
                                  `A última sincronização com o computador "${v.lanSync.peerName}" falhou`,
                                  `The last sync with the computer "${v.lanSync.peerName}" failed`
                                )
                              : v.lanSync.hasUnsentChanges
                              ? t(
                                  `Alterações ainda não recebidas pelo computador "${v.lanSync.peerName}"`,
                                  `Changes not yet received by the computer "${v.lanSync.peerName}"`
                                )
                              : t(
                                  `Sincroniza com o computador "${v.lanSync.peerName}" pela rede local`,
                                  `Syncs with the computer "${v.lanSync.peerName}" over the local network`
                                )
                          }
                        >
                          <Wifi
                            className={`w-3 h-3 ${
                              v.lanSync.lastSyncFailed
                                ? "text-rose-600"
                                : v.lanSync.hasUnsentChanges
                                ? "text-amber-600"
                                : "text-sky-600"
                            }`}
                          />
                        </span>
                      )}
                      {v.noteCount !== null && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-black/10">
                          {v.noteCount}
                        </span>
                      )}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setVaultToDelete(v);
                    }}
                    title={t(
                      `Remover ou excluir cofre "${v.name}"`,
                      `Remove or delete vault "${v.name}"`
                    )}
                    className={`p-1 rounded-md shrink-0 transition ${
                      active
                        ? "opacity-55 hover:opacity-100 hover:bg-rose-500/20 hover:text-rose-600"
                        : "opacity-0 group-hover:opacity-65 hover:!opacity-100 focus:opacity-100 hover:bg-rose-500/20 hover:text-rose-600"
                    }`}
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                  </button>
                </div>
              );
            })}
            {vaults.length === 0 && (
              <div className="text-xs opacity-60 px-1 py-2">
                {t("Nenhum cofre ainda.", "No vaults yet.")}
              </div>
            )}
          </div>
        </div>

        {/* Navigation Views (also act as drag-and-drop targets) */}
        <div className="p-3 space-y-1">
          {(
            [
              { id: "notes", label: t("Notas", "Notes"), icon: StickyNote },
              { id: "archived", label: t("Arquivadas", "Archived"), icon: Archive },
              { id: "trash", label: t("Lixeira", "Trash"), icon: Trash2 },
            ] as const
          ).map((item) => {
            const Icon = item.icon;
            const active = section === item.id && !selectedTag;
            const isValidDrop = activeDrag !== null && activeDrag.originSection !== item.id;
            const isDropHover = activeDrag?.hoveredSidebarTarget === item.id;

            let dropStyleClass = "";
            if (isDropHover) {
              if (item.id === "trash") {
                dropStyleClass = isModern
                  ? "bg-rose-500/30 text-rose-100 border border-rose-400 ring-2 ring-rose-400/50 scale-[1.03] font-bold shadow-md"
                  : "bg-rose-100 text-rose-800 border border-rose-400 ring-2 ring-rose-300 scale-[1.03] font-bold shadow-sm";
              } else if (item.id === "archived") {
                dropStyleClass = isModern
                  ? "bg-amber-500/30 text-amber-100 border border-amber-400 ring-2 ring-amber-400/50 scale-[1.03] font-bold shadow-md"
                  : "bg-amber-100 text-amber-900 border border-amber-400 ring-2 ring-amber-300 scale-[1.03] font-bold shadow-sm";
              } else {
                dropStyleClass = isModern
                  ? "bg-emerald-500/30 text-emerald-100 border border-emerald-400 ring-2 ring-emerald-400/50 scale-[1.03] font-bold shadow-md"
                  : "bg-emerald-100 text-emerald-900 border border-emerald-400 ring-2 ring-emerald-300 scale-[1.03] font-bold shadow-sm";
              }
            } else if (isValidDrop) {
              if (item.id === "trash") {
                dropStyleClass = isModern
                  ? "border border-dashed border-rose-400/45 bg-rose-500/10 text-rose-200 opacity-100"
                  : "border border-dashed border-rose-400/60 bg-rose-50/80 text-rose-800 opacity-100";
              } else if (item.id === "archived") {
                dropStyleClass = isModern
                  ? "border border-dashed border-amber-400/45 bg-amber-500/10 text-amber-200 opacity-100"
                  : "border border-dashed border-amber-500/60 bg-amber-50/80 text-amber-900 opacity-100";
              } else {
                dropStyleClass = isModern
                  ? "border border-dashed border-emerald-400/45 bg-emerald-500/10 text-emerald-200 opacity-100"
                  : "border border-dashed border-emerald-500/60 bg-emerald-50/80 text-emerald-900 opacity-100";
              }
            }

            const dropActionShortLabel =
              item.id === "trash"
                ? t("Lixeira", "Trash")
                : item.id === "archived"
                ? t("Arquivar", "Archive")
                : activeDrag?.originSection === "trash"
                ? t("Restaurar", "Restore")
                : t("Mover", "Move");

            return (
              <button
                key={item.id}
                data-sidebar-drop={item.id}
                onClick={() => {
                  setSection(item.id);
                  setSelectedTag(null);
                  setMobileSidebarOpen(false);
                }}
                className={`w-full px-2.5 py-2 rounded-lg flex items-center justify-between gap-2 text-xs font-medium transition-all duration-150 ${
                  isDropHover || isValidDrop
                    ? dropStyleClass
                    : active
                    ? isModern
                      ? "bg-white/15 text-white border border-transparent"
                      : "bg-black/10 font-bold border border-transparent"
                    : "hover:bg-black/5 opacity-80 border border-transparent"
                }`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon
                    className={`w-4 h-4 transition-transform ${isDropHover ? "scale-125" : ""}`}
                  />
                  <span>{item.label}</span>
                </span>
                {isValidDrop && (
                  <span
                    className={`text-[10px] px-1.5 py-0.5 rounded font-semibold ${
                      isDropHover
                        ? item.id === "trash"
                          ? "bg-rose-600 text-white"
                          : item.id === "archived"
                          ? "bg-amber-600 text-white"
                          : "bg-emerald-600 text-white"
                        : "opacity-65"
                    }`}
                  >
                    {isDropHover ? t("Soltar", "Drop") : dropActionShortLabel}
                  </span>
                )}
              </button>
            );
          })}
        </div>

        {/* Tags list */}
        {allTags.length > 0 && (
          <div className="px-3 pt-1 pb-3 flex-1 overflow-y-auto space-y-1">
            <div className="px-1 text-[11px] font-bold uppercase tracking-wider opacity-60">
              Tags
            </div>
            {allTags.map((tag) => {
              const active = selectedTag === tag;
              return (
                <button
                  key={tag}
                  onClick={() => {
                    setSection("notes");
                    setSelectedTag(active ? null : tag);
                    setMobileSidebarOpen(false);
                  }}
                  className={`w-full px-2.5 py-1.5 rounded-lg flex items-center gap-2 text-xs transition ${
                    active
                      ? isModern
                        ? "bg-indigo-500/25 text-indigo-200 font-semibold"
                        : "bg-amber-200/80 text-[#422006] font-bold"
                      : "hover:bg-black/5 opacity-80"
                  }`}
                >
                  <Tag className="w-3.5 h-3.5" />
                  <span className="truncate">#{tag}</span>
                </button>
              );
            })}
          </div>
        )}
      </aside>

      {/* Main Content Area */}
      <main className="flex-1 flex flex-col min-w-0">
        {/* Topbar */}
        <header className={`px-3 md:px-5 py-2.5 md:py-3 flex items-center justify-between gap-2 md:gap-3 ${topbarClass}`}>
          <div className="flex items-center gap-2 flex-1 min-w-0 max-w-md">
            <button
              type="button"
              onClick={() => setMobileSidebarOpen(true)}
              title={t("Abrir menu de cofres", "Open vaults menu")}
              className="p-2 rounded-lg hover:bg-black/10 md:hidden shrink-0"
            >
              <Menu className="w-5 h-5" />
            </button>
            <div className="relative flex-1 min-w-0">
              <Search className="w-4 h-4 absolute left-3 top-1/2 -translate-y-1/2 opacity-50" />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t(
                  "Buscar por título, conteúdo ou #tag...",
                  "Search by title, content, or #tag..."
                )}
                disabled={!activeVault || !activeVault.unlocked}
                className={`w-full pl-9 pr-3 py-1.5 rounded-lg text-xs focus:outline-none focus:ring-2 ${
                  isModern
                    ? "bg-white/10 border border-white/15 text-white placeholder:text-slate-400 focus:ring-cyan-400"
                    : "bg-white border border-[#d6cfc2] text-[#292524] placeholder:text-[#a8a29e] focus:ring-amber-400"
                }`}
              />
            </div>
          </div>

          <div className="flex items-center gap-1.5 md:gap-2 shrink-0">
            {activeVault?.unlocked && (activeVault.cloudSync || activeVault.lanSync) && (
              <button
                onClick={() => void handleCloudSyncNow()}
                disabled={cloudSyncing}
                title={`${t("Sincronizar agora com", "Sync now with")} ${[
                  activeVault.lanSync
                    ? t(
                        `o computador "${activeVault.lanSync.peerName}"`,
                        `the computer "${activeVault.lanSync.peerName}"`
                      )
                    : null,
                  activeVault.cloudSync
                    ? `${PROVIDER_LABELS[activeVault.cloudSync.provider]} (${activeVault.cloudSync.remoteFolderName})`
                    : null,
                ]
                  .filter(Boolean)
                  .join(t(" e ", " and "))}`}
                className={`px-2.5 md:px-3 py-1.5 rounded-lg text-xs font-medium flex items-center gap-1.5 transition disabled:opacity-50 ${
                  isModern
                    ? "bg-sky-500/20 hover:bg-sky-500/30 text-sky-200 border border-sky-400/25"
                    : "bg-sky-100 hover:bg-sky-200 text-sky-900 border border-sky-300/60"
                }`}
              >
                <RefreshCw className={`w-3.5 h-3.5 ${cloudSyncing ? "animate-spin" : ""}`} />
                <span className="hidden sm:inline">
                  {cloudSyncing
                    ? t("Sincronizando...", "Syncing...")
                    : activeVault.cloudSync
                    ? t("Nuvem", "Cloud")
                    : t("Rede local", "Local network")}
                </span>
              </button>
            )}

            {activeVault?.encrypted && activeVault.unlocked && (
              <button
                onClick={() => void handleLockCurrent()}
                title={t("Trancar cofre atual (limpa chave da RAM)", "Lock current vault (clears key from RAM)")}
                className={`px-2.5 md:px-3 py-1.5 rounded-lg text-xs font-medium flex items-center gap-1.5 transition ${
                  isModern
                    ? "bg-white/10 hover:bg-white/15 text-slate-200"
                    : "bg-black/5 hover:bg-black/10"
                }`}
              >
                <Lock className="w-3.5 h-3.5" />
                <span className="hidden sm:inline">{t("Trancar", "Lock")}</span>
              </button>
            )}

            {activeVault?.unlocked && !activeVault.retired && section !== "trash" && (
              <>
                {!isMobile && (
                  <button
                    onClick={() => void handleQuickFloatingNote()}
                    title={t(
                      "Criar nota rápida em janela Post-it flutuante",
                      "Create quick note in a floating sticky window"
                    )}
                    className={`hidden sm:flex px-3 py-1.5 rounded-lg text-xs font-semibold items-center gap-1.5 transition ${
                      isModern
                        ? "bg-white/10 hover:bg-white/15 text-slate-100 border border-white/10"
                        : "bg-black/5 hover:bg-black/10"
                    }`}
                  >
                    <PictureInPicture2 className="w-3.5 h-3.5" />
                    {t("Flutuante", "Floating")}
                  </button>
                )}
                <button
                  onClick={createNewNote}
                  className={`hidden md:flex px-3.5 py-1.5 rounded-lg text-xs font-bold items-center gap-1.5 shadow-sm transition ${
                    isModern
                      ? "bg-gradient-to-r from-cyan-500 to-indigo-500 text-white"
                      : "bg-[#eab308] hover:bg-[#ca8a04] text-[#422006]"
                  }`}
                >
                  <Plus className="w-4 h-4" />
                  {t("Novo Post-it", "New Note")}
                </button>
              </>
            )}
          </div>
        </header>

        <RestoredNotice vault={activeVault} />

        {activeVault?.retired && (
          <div
            role="status"
            className="px-4 py-2 bg-amber-100 border-b border-amber-300 text-xs text-[#422006] flex items-start gap-2"
          >
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-700" />
            <span>
              {replacementVault
                ? t(
                    `Este cofre foi substituído por "${replacementVault.name}", que tem chave nova. Ele fica só para conferência e não aceita alterações. Depois de conferir o novo, apague este.`,
                    `This vault was replaced by "${replacementVault.name}", which has a new key. It stays only to be checked and takes no changes. Once you have checked the new one, delete this one.`
                  )
                : t(
                    "Este cofre foi substituído por outro com chave nova e não aceita mais alterações. O cofre novo ainda não está neste aparelho: traga-o por + Adicionar cofre (da nuvem, de um computador pareado ou de um backup) e abra-o com a senha nova.",
                    "This vault was replaced by a new one with a new key and takes no more changes. The new vault is not on this device yet: bring it with + Add vault (from the cloud, a paired computer or a backup) and open it with the new password."
                  )}
            </span>
          </div>
        )}

        {/* Workspace Body */}
        {!activeVault ? (
          <div className="flex-1 flex items-center justify-center p-6">
            <div className="max-w-md w-full bg-[#fef08a] text-[#422006] border border-[#eab308]/70 rounded-md p-6 shadow-postit postit-fold space-y-4">
              <h1 className="text-xl font-black">
                {t("Bem-vindo ao A Note!", "Welcome to A Note!")}
              </h1>
              <p className="text-sm leading-relaxed opacity-90">
                {t(
                  "Crie seu primeiro cofre de post-its (criptografado com senha + chave de recuperação, ou aberto sem senha) — na sua pasta local ou direto no Google Drive / OneDrive.",
                  "Create your first sticky-notes vault (encrypted with password + recovery key, or open without a password) — locally or synced with Google Drive / OneDrive."
                )}
              </p>
              <div className="flex flex-wrap gap-2 pt-1">
                <button
                  onClick={() => setShowCreateVault(true)}
                  className="px-4 py-2 rounded-lg bg-[#422006] text-[#fef08a] text-xs font-bold hover:bg-[#291403] flex items-center gap-1.5"
                >
                  <Plus className="w-4 h-4" />
                  {t("Criar Primeiro Cofre", "Create First Vault")}
                </button>
                <button
                  onClick={() => setShowCloudImport(true)}
                  className="px-4 py-2 rounded-lg bg-black/10 hover:bg-black/15 text-xs font-semibold flex items-center gap-1.5"
                >
                  <CloudDownload className="w-4 h-4" />
                  {t("Trazer da nuvem", "Bring from the cloud")}
                </button>
                {!isMobile && (
                  <button
                    onClick={() => setShowOpenVault(true)}
                    className="px-4 py-2 rounded-lg bg-black/10 hover:bg-black/15 text-xs font-semibold flex items-center gap-1.5"
                  >
                    <FolderOpen className="w-4 h-4" />
                    {t("Abrir pasta de cofre neste computador", "Open a vault folder on this computer")}
                  </button>
                )}
                <button
                  onClick={() => setShowImportBackup(true)}
                  className="px-4 py-2 rounded-lg bg-black/10 hover:bg-black/15 text-xs font-semibold flex items-center gap-1.5"
                >
                  <HardDriveDownload className="w-4 h-4" />
                  {t("Restaurar .sbackup", "Restore .sbackup")}
                </button>
              </div>
            </div>
          </div>
        ) : !activeVault.unlocked ? (
          <UnlockVaultView
            vault={activeVault}
            isModern={isModern}
            isMobile={isMobile}
            onUnlocked={(updated) => {
              void refreshVaults(updated.id);
              void loadNotes(updated.id);
            }}
          />
        ) : (
          <div
            ref={boardScrollRef}
            onContextMenu={openBoardContextMenu}
            className="flex-1 overflow-y-auto p-3 pb-24 md:p-5 md:pb-5 space-y-5 md:space-y-6 safe-pb"
          >
            {/* Trash banner */}
            {section === "trash" && !activeVault.retired && (
              <div
                className={`p-3 rounded-lg flex items-center justify-between text-xs border ${
                  isModern
                    ? "bg-rose-500/15 border-rose-400/25 text-rose-200"
                    : "bg-rose-50 border-rose-200 text-rose-900"
                }`}
              >
                <span>
                  {t(
                    "Notas na lixeira podem ser restauradas ou excluídas definitivamente.",
                    "Notes in trash can be restored or permanently deleted."
                  )}
                </span>
                {regularNotes.length > 0 && (
                  <button
                    onClick={() => boardAction(handleEmptyTrash())}
                    className="px-3 py-1 rounded bg-rose-600 text-white font-bold hover:bg-rose-700"
                  >
                    {t("Esvaziar Lixeira", "Empty Trash")}
                  </button>
                )}
              </div>
            )}

            {/* Quick composer bar in Notes view */}
            {section === "notes" && !activeVault.retired && (
              <button
                onClick={createNewNote}
                className={`w-full max-w-xl mx-auto flex items-center justify-between px-4 py-3 rounded-lg border text-xs transition ${
                  isModern
                    ? "bg-white/10 border-white/15 text-slate-300 hover:bg-white/15"
                    : theme === "classic"
                    ? "bg-[#fffef5] border-[#d6cfc2] text-[#78716c] shadow-sm hover:shadow-md"
                    : "bg-white border-slate-200 text-slate-500 shadow-sm hover:border-slate-300"
                }`}
              >
                <span>
                  {t(
                    "Criar uma nota rápida, checklist ou colar um print...",
                    "Create a quick note, checklist, or paste a screenshot..."
                  )}
                </span>
                <span className="px-2 py-0.5 rounded bg-amber-300/60 text-[#422006] font-bold">
                  {t("+ Post-it", "+ Note")}
                </span>
              </button>
            )}

            {/* Pinned Notes */}
            {pinnedNotes.length > 0 && (
              <section data-drop-section="pinned" className="space-y-2.5">
                <h2
                  className={`text-[11px] font-bold uppercase tracking-wider ${
                    isModern ? "text-slate-400" : "text-[#78716c]"
                  }`}
                >
                  {t("Fixadas", "Pinned")}
                </h2>
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4 items-start">
                  {pinnedNotes.map((n, i) => (
                    <NoteCard
                      key={n.id}
                      vaultId={activeVault.id}
                      note={n}
                      theme={theme}
                      customColors={settings.customColors}
                      index={i}
                      inTrash={false}
                      isFloatingOpen={openStickyIds.includes(n.id)}
                      isMobile={isMobile}
                      isDragSource={activeDrag?.note.id === n.id}
                      readOnly={!!activeVault.retired}
                      onOpen={handleOpenNote}
                      onDetachSticky={(note) => void handleDetachSticky(note)}
                      onTogglePin={(note) => boardAction(handleTogglePin(note))}
                      onToggleArchive={(note) => boardAction(handleToggleArchive(note))}
                      onMoveToTrash={(note) => boardAction(handleMoveToTrash(note))}
                      onRestore={(note) => boardAction(handleRestore(note))}
                      onDeletePermanent={(note) => boardAction(handleDeletePermanent(note))}
                      onContextMenu={(e, note) => openNoteContextMenu(e, note, false)}
                      onDragPointerDown={activeVault.retired ? undefined : handleNoteDragPointerDown}
                    />
                  ))}
                </div>
              </section>
            )}

            {/* Regular / Archived / Trash Notes */}
            {regularNotes.length > 0 ? (
              <section data-drop-section="regular" className="space-y-2.5">
                {pinnedNotes.length > 0 && (
                  <h2
                    className={`text-[11px] font-bold uppercase tracking-wider ${
                      isModern ? "text-slate-400" : "text-[#78716c]"
                    }`}
                  >
                    {t("Outras Notas", "Other Notes")}
                  </h2>
                )}
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-4 items-start">
                  {regularNotes.map((n, i) => (
                    <NoteCard
                      key={n.id}
                      vaultId={activeVault.id}
                      note={n}
                      theme={theme}
                      customColors={settings.customColors}
                      index={i + pinnedNotes.length}
                      inTrash={section === "trash"}
                      isFloatingOpen={openStickyIds.includes(n.id)}
                      isMobile={isMobile}
                      isDragSource={activeDrag?.note.id === n.id}
                      readOnly={!!activeVault.retired}
                      onOpen={handleOpenNote}
                      onDetachSticky={(note) => void handleDetachSticky(note)}
                      onTogglePin={(note) => boardAction(handleTogglePin(note))}
                      onToggleArchive={(note) => boardAction(handleToggleArchive(note))}
                      onMoveToTrash={(note) => boardAction(handleMoveToTrash(note))}
                      onRestore={(note) => boardAction(handleRestore(note))}
                      onDeletePermanent={(note) => boardAction(handleDeletePermanent(note))}
                      onContextMenu={(e, note) =>
                        openNoteContextMenu(e, note, section === "trash")
                      }
                      onDragPointerDown={activeVault.retired ? undefined : handleNoteDragPointerDown}
                    />
                  ))}
                </div>
              </section>
            ) : (
              pinnedNotes.length === 0 && (
                <div
                  className={`text-center py-16 text-sm ${
                    isModern ? "text-slate-400" : "text-[#78716c]"
                  }`}
                >
                  {search.trim()
                    ? t("Nenhuma nota encontrada para esta busca.", "No notes matched your search.")
                    : section === "trash"
                    ? t("A lixeira está vazia.", "Trash is empty.")
                    : section === "archived"
                    ? t("Nenhuma nota arquivada.", "No archived notes.")
                    : t(
                        "Este cofre ainda não tem notas. Clique em '+ Novo Post-it' para começar!",
                        "This vault has no notes yet. Click '+ New Note' to get started!"
                      )}
                </div>
              )
            )}
          </div>
        )}
      </main>

      {/* Mobile Floating Action Button (+) for thumb-friendly quick note capture */}
      {activeVault?.unlocked && !activeVault.retired && section !== "trash" && !editingNote && !showSettings && (
        <button
          type="button"
          onClick={createNewNote}
          title={t("Novo Post-it", "New Note")}
          className={`md:hidden fixed right-4 bottom-5 z-20 w-14 h-14 rounded-2xl shadow-xl flex items-center justify-center active:scale-95 transition ${
            isModern
              ? "bg-gradient-to-br from-cyan-500 to-indigo-600 text-white"
              : "bg-[#eab308] active:bg-[#ca8a04] text-[#422006] border border-[#ca8a04]/40"
          }`}
        >
          <Plus className="w-7 h-7 stroke-[2.5]" />
        </button>
      )}

      {/* Modals */}
      {editingNote && activeVault && (
        <NoteEditorModal
          vaultId={activeVault.id}
          encrypted={activeVault.encrypted}
          note={editingNote}
          theme={theme}
          customColors={settings.customColors}
          isMobile={isMobile}
          readOnly={!!activeVault.retired}
          onSave={handleSaveNote}
          onDetachSticky={handleDetachSticky}
          onClose={() => setEditingNote(null)}
          onMoveToTrash={(n) => boardAction(handleMoveToTrash(n))}
        />
      )}

      {showCreateVault && (
        <CreateVaultModal
          defaultDir={defaultDir}
          isMobile={isMobile}
          onClose={() => setShowCreateVault(false)}
          onCreated={(res) => {
            setShowCreateVault(false);
            void refreshVaults(res.summary.id);
            void loadNotes(res.summary.id);
            if (res.recoveryKey) {
              const passwordless =
                res.summary.encrypted && !res.summary.keySlotKinds.includes("password");
              setPendingRecovery({
                vaultName: res.summary.name,
                recoveryKey: res.recoveryKey,
                setupVaultId: passwordless ? res.summary.id : undefined,
              });
            }
          }}
        />
      )}

      {showOpenVault && (
        <OpenExistingVaultModal
          onClose={() => setShowOpenVault(false)}
          onOpened={(summary) => {
            setShowOpenVault(false);
            void refreshVaults(summary.id);
            if (summary.unlocked) void loadNotes(summary.id);
          }}
        />
      )}

      {pendingRecovery && (
        <RecoveryKeyModal
          vaultName={pendingRecovery.vaultName}
          recoveryKey={pendingRecovery.recoveryKey}
          passwordless={pendingRecovery.passwordless ?? Boolean(pendingRecovery.setupVaultId)}
          replaced={pendingRecovery.replaced}
          keyReplaced={pendingRecovery.keyReplaced}
          isMobile={isMobile}
          onConfirm={() => {
            if (pendingRecovery.setupVaultId) {
              setPendingSetup({
                vaultId: pendingRecovery.setupVaultId,
                vaultName: pendingRecovery.vaultName,
              });
            }
            setPendingRecovery(null);
          }}
        />
      )}

      {pendingSetup && (
        <PasswordlessSetupModal
          vaultId={pendingSetup.vaultId}
          vaultName={pendingSetup.vaultName}
          isMobile={isMobile}
          onDone={() => {
            void refreshVaults(pendingSetup.vaultId);
            setPendingSetup(null);
          }}
        />
      )}

      {showImportBackup && (
        <ImportBackupModal
          defaultDir={defaultDir}
          isMobile={isMobile}
          onClose={() => setShowImportBackup(false)}
          onRestored={(rep) => {
            setShowImportBackup(false);
            void refreshVaults(rep.summary.id);
            if (rep.summary.unlocked) void loadNotes(rep.summary.id);
            setToastMsg(
              t(
                `Backup "${rep.summary.name}" restaurado (${rep.blobCount} anexo(s)) em ${rep.restoredPath}.`,
                `Backup "${rep.summary.name}" restored (${rep.blobCount} attachment(s)) to ${rep.restoredPath}.`
              )
            );
          }}
        />
      )}

      {vaultToDelete && (
        <DeleteVaultModal
          vault={vaultToDelete}
          isMobile={isMobile}
          onClose={() => setVaultToDelete(null)}
          onDeleted={(rep: RemoveVaultReport) => {
            setVaultToDelete(null);
            clearBlobCacheForVault(rep.vaultId);
            if (activeVaultId === rep.vaultId) {
              setEditingNote(null);
              setNotes([]);
              setSelectedTag(null);
            }
            void refreshVaults();

            const details: string[] = [];
            if (rep.localFilesDeleted > 0 || rep.localFolderRemoved) {
              details.push(
                `${rep.localFilesDeleted} ${t("arquivo(s) em disco", "local file(s)")}${
                  rep.localFolderRemoved
                    ? t(" + pasta local", " + local folder")
                    : rep.localKeptOtherFiles
                    ? t(" (outros arquivos da pasta preservados)", " (other folder files preserved)")
                    : ""
                }`
              );
            }
            if (rep.cloudFilesDeleted > 0 || rep.cloudFolderRemoved) {
              details.push(
                `${rep.cloudFilesDeleted} ${t("arquivo(s) na nuvem", "cloud file(s)")}${
                  rep.cloudFolderRemoved
                    ? t(" + pasta remota", " + remote folder")
                    : rep.cloudKeptOtherFiles
                    ? t(" (outros arquivos remotos preservados)", " (other remote files preserved)")
                    : ""
                }`
              );
            }

            setToastMsg(
              details.length > 0
                ? t(
                    `Cofre "${rep.vaultName}" excluído (${details.join("; ")}).`,
                    `Vault "${rep.vaultName}" deleted (${details.join("; ")}).`
                  )
                : t(
                    `Cofre "${rep.vaultName}" removido da lista.`,
                    `Vault "${rep.vaultName}" removed from list.`
                  )
            );
          }}
        />
      )}

      {showCloudImport && (
        <CloudImportModal
          vaults={vaults}
          onClose={() => setShowCloudImport(false)}
          onImported={(summary, message) => {
            setShowCloudImport(false);
            void refreshVaults(summary.id);
            setSelectedTag(null);
            setSection("notes");
            setToastMsg(message);
          }}
          onOpenAccounts={() => openSettingsOn("accounts")}
        />
      )}

      {showLanImport && (
        <LanImportModal
          vaults={vaults}
          activeVaultId={activeVaultId}
          onClose={() => setShowLanImport(false)}
          onVaultsChanged={(preferredId) => {
            void refreshVaults(preferredId);
          }}
          onOpenAccounts={() => openSettingsOn("accounts")}
        />
      )}

      {showSettings && (
        <SettingsModal
          settings={settings}
          activeVault={activeVault}
          vaults={vaults}
          initialTab={settingsTab}
          isMobile={isMobile}
          startOnMenu={settingsOnMenu}
          onTabChange={setSettingsTab}
          onSelectVault={(vaultId) => {
            setActiveVaultId(vaultId);
            setSelectedTag(null);
            setSection("notes");
          }}
          onSaveSettings={async (next): Promise<SaveSettingsResponse> => {
            const res = await api.saveSettings(next);
            setSettings(res.settings);
            applyGlobalTypography(res.settings);
            return res;
          }}
          onEncryptionEnabled={(vault, recoveryKey, passwordless) => {
            setShowSettings(false);
            void refreshVaults(vault.id);
            setPendingRecovery({
              vaultName: vault.name,
              recoveryKey,
              setupVaultId: passwordless ? vault.id : undefined,
            });
          }}
          onRecoveryKeyRegenerated={(vault, recoveryKey) => {
            setShowSettings(false);
            void refreshVaults(vault.id);
            setPendingRecovery({
              vaultName: vault.name,
              recoveryKey,
              passwordless: !vault.keySlotKinds.includes("password"),
              replaced: true,
            });
          }}
          onVaultKeyReplaced={(newVault, recoveryKey, info) => {
            setShowSettings(false);
            setEditingNote(null);
            setSelectedTag(null);
            setSection("notes");
            void refreshVaults(newVault.id);
            void loadNotes(newVault.id);
            setPendingRecovery({
              vaultName: newVault.name,
              recoveryKey,
              setupVaultId: info.passwordless ? newVault.id : undefined,
              passwordless: info.passwordless,
              keyReplaced: { oldVaultName: info.oldVaultName },
            });
          }}
          onVaultsChanged={(preferredId) => {
            void refreshVaults(preferredId);
            const targetId = preferredId ?? activeVault?.id;
            if (targetId) void loadNotes(targetId);
          }}
          onOpenImportBackupModal={() => {
            setShowSettings(false);
            setShowImportBackup(true);
          }}
          onClose={() => setShowSettings(false)}
        />
      )}

      {contextMenu && (
        <ContextMenu
          x={contextMenu.x}
          y={contextMenu.y}
          theme={theme}
          entries={contextMenu.entries}
          onClose={() => setContextMenu(null)}
        />
      )}

      {/* Floating dragged note preview */}
      {activeDrag && activeVault && (
        <div
          ref={dragOverlayRef}
          style={{
            width: activeDrag.width,
            transform: `translate3d(${pointerPosRef.current.x - activeDrag.offsetX}px, ${
              pointerPosRef.current.y - activeDrag.offsetY
            }px, 0)`,
          }}
          className="fixed top-0 left-0 z-50 pointer-events-none"
        >
          <div
            className={`transition-transform duration-150 ${
              activeDrag.hoveredSidebarTarget
                ? "scale-[0.84] -rotate-2 opacity-95"
                : "scale-[1.03] rotate-[1.2deg]"
            }`}
          >
            <NoteCard
              vaultId={activeVault.id}
              note={activeDrag.note}
              theme={theme}
              customColors={settings.customColors}
              index={0}
              inTrash={activeDrag.originSection === "trash"}
              isFloatingOpen={openStickyIds.includes(activeDrag.note.id)}
              isOverlay
              overlayActionBadge={
                activeDrag.hoveredSidebarTarget
                  ? getSidebarDropBadge(
                      activeDrag.originSection,
                      activeDrag.hoveredSidebarTarget,
                      t
                    )
                  : null
              }
              onOpen={() => {}}
              onDetachSticky={() => {}}
              onTogglePin={() => {}}
              onToggleArchive={() => {}}
              onMoveToTrash={() => {}}
              onRestore={() => {}}
              onDeletePermanent={() => {}}
            />
          </div>
        </div>
      )}

      {pairLink && (
        <LanPairPrompt
          link={pairLink}
          onDone={(message) => {
            setPairLink(null);
            if (message) {
              setToastMsg(message);
              void refreshVaults(activeVaultId);
            }
          }}
        />
      )}

      {toastMsg && (
        <div className="fixed bottom-4 right-4 z-50 max-w-sm px-4 py-2.5 rounded-lg bg-[#422006] text-[#fef08a] text-xs font-medium shadow-xl border border-[#eab308]/40">
          {toastMsg}
        </div>
      )}
    </div>
  );
}
