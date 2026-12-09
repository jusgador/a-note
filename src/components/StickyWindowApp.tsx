import React, { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { EditorContent, useEditor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import Underline from "@tiptap/extension-underline";
import TaskList from "@tiptap/extension-task-list";
import TaskItem from "@tiptap/extension-task-item";
import Link from "@tiptap/extension-link";
import Placeholder from "@tiptap/extension-placeholder";
import {
  ArrowLeftRight,
  Bold,
  CheckSquare,
  Droplet,
  GripHorizontal,
  ImagePlus,
  Italic,
  List,
  Lock,
  LockOpen,
  Maximize2,
  Palette,
  PanelLeft,
  PanelRight,
  Paperclip,
  Pin,
  Type,
  Underline as UnderlineIcon,
  X,
} from "lucide-react";
import { api, fileToBase64, getBlobDataUrl, isTauriRuntime } from "../api";
import { useI18n } from "../i18n";
import { linkClickHandler } from "../links";
import {
  applyGlobalTypography,
  DEFAULT_SETTINGS,
  NOTE_COLORS,
  resolveNoteAppearance,
  type AppSettings,
  type AttachmentMeta,
  type Note,
  type StickyWindowState,
} from "../types";

interface StickyWindowAppProps {
  vaultId: string;
  noteId: string;
  initialCollapsed: boolean;
}

type ResizeDirection =
  | "East"
  | "North"
  | "NorthEast"
  | "NorthWest"
  | "South"
  | "SouthEast"
  | "SouthWest"
  | "West";

export const StickyWindowApp: React.FC<StickyWindowAppProps> = ({
  vaultId,
  noteId,
  initialCollapsed,
}) => {
  const { t, locale, colorLabel } = useI18n();
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [stickyState, setStickyState] = useState<StickyWindowState>({
    vaultId,
    noteId,
    x: null,
    y: null,
    width: 320,
    height: 360,
    alwaysOnTop: false,
    dockedEdge: null,
    dockLockedOpen: false,
    opacity: 1,
    isOpen: true,
  });

  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [colorId, setColorId] = useState("yellow");
  const [attachments, setAttachments] = useState<AttachmentMeta[]>([]);
  const [imageUrls, setImageUrls] = useState<Record<string, string>>({});
  const [imageFailed, setImageFailed] = useState<Record<string, boolean>>({});
  const [saveState, setSaveState] = useState<"saved" | "saving" | "dirty">("saved");
  // Why the last save failed. While it is set the window stays open: closing would drop the text.
  const [saveError, setSaveError] = useState<string | null>(null);
  const saveFailedRef = useRef(false);
  const [attachError, setAttachError] = useState<string | null>(null);

  const [isCollapsed, setIsCollapsed] = useState(initialCollapsed);
  const [showToolbar, setShowToolbar] = useState(false);
  const [showColorMenu, setShowColorMenu] = useState(false);
  const [showOpacityMenu, setShowOpacityMenu] = useState(false);

  const noteRef = useRef<Note | null>(null);
  const draftRef = useRef<{
    title: string;
    colorId: string;
    attachments: AttachmentMeta[];
  }>({
    title: "",
    colorId: "yellow",
    attachments: [],
  });
  const localRevisionRef = useRef<number>(0);
  const saveTimerRef = useRef<number | null>(null);
  const activeSaveLoopRef = useRef<Promise<void> | null>(null);
  const saveRequestedRef = useRef(false);
  const localEditSeqRef = useRef(0);
  const lastSavedSeqRef = useRef(0);
  const pendingRemoteNoteRef = useRef<Note | null>(null);
  const scheduleSaveRef = useRef<() => void>(() => {});
  const hoverExpandTimerRef = useRef<number | null>(null);
  const leaveCollapseTimerRef = useRef<number | null>(null);
  const justExpandedUntilRef = useRef<number>(0);
  const justCollapsedUntilRef = useRef<number>(0);
  const isCollapsedRef = useRef<boolean>(initialCollapsed);
  const stickyStateRef = useRef<StickyWindowState>(stickyState);
  const showColorMenuRef = useRef<boolean>(false);
  const showOpacityMenuRef = useRef<boolean>(false);
  const isFileDialogOpenRef = useRef<boolean>(false);
  const closingRef = useRef<boolean>(false);
  const imageInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    isCollapsedRef.current = isCollapsed;
  }, [isCollapsed]);

  useEffect(() => {
    stickyStateRef.current = stickyState;
  }, [stickyState]);

  useEffect(() => {
    showColorMenuRef.current = showColorMenu;
  }, [showColorMenu]);

  useEffect(() => {
    showOpacityMenuRef.current = showOpacityMenu;
  }, [showOpacityMenu]);

  // Transparent background for frameless sticky window
  useEffect(() => {
    document.documentElement.classList.add("sticky-window");
    return () => {
      document.documentElement.classList.remove("sticky-window");
    };
  }, []);

  // Report user activity from floating stickies to the Rust auto-lock timer
  useEffect(() => {
    let lastSent = 0;
    const reportActivity = () => {
      const now = Date.now();
      if (now - lastSent < 15_000) return;
      lastSent = now;
      void api.reportUserActivity();
    };
    const events = ["mousemove", "keydown", "mousedown", "wheel"];
    events.forEach((ev) => window.addEventListener(ev, reportActivity, { passive: true }));
    return () => {
      events.forEach((ev) => window.removeEventListener(ev, reportActivity));
    };
  }, []);

  const editorRef = useRef<ReturnType<typeof useEditor>>(null);

  const applyRemoteNote = useCallback((remote: Note) => {
    if (remote.revision <= localRevisionRef.current) return;
    noteRef.current = remote;
    localRevisionRef.current = remote.revision;
    draftRef.current = {
      title: remote.title,
      colorId: remote.color || "yellow",
      attachments: remote.attachments || [],
    };
    setTitle(remote.title);
    setColorId(remote.color || "yellow");
    setAttachments(remote.attachments || []);
    if (editorRef.current && editorRef.current.getHTML() !== remote.contentHtml) {
      editorRef.current.commands.setContent(remote.contentHtml || "", false);
    }
  }, []);

  /** Saves what is pending. Answers `false` when the save failed: the text is then only here. */
  const persistNow = useCallback(
    async (
      editorInstance?: ReturnType<typeof useEditor>,
      overrides?: Partial<Note>
    ): Promise<boolean> => {
      if (overrides) {
        if (overrides.title !== undefined) draftRef.current.title = overrides.title;
        if (overrides.color !== undefined) draftRef.current.colorId = overrides.color;
        if (overrides.attachments !== undefined) draftRef.current.attachments = overrides.attachments;
        localEditSeqRef.current += 1;
      }

      const activeEditor = editorInstance ?? editorRef.current;
      if (!noteRef.current || !activeEditor) return true;
      if (saveTimerRef.current !== null) {
        window.clearTimeout(saveTimerRef.current);
        saveTimerRef.current = null;
      }

      saveRequestedRef.current = true;
      if (activeSaveLoopRef.current) {
        await activeSaveLoopRef.current;
        return !saveFailedRef.current;
      }

      const loop = (async () => {
        let hadError = false;
        try {
          while (saveRequestedRef.current) {
            saveRequestedRef.current = false;
            const ed = editorRef.current ?? activeEditor;
            if (!noteRef.current || !ed) break;
            const seqAtStart = localEditSeqRef.current;
            const draft = draftRef.current;
            setSaveState("saving");
            const payload: Note = {
              ...noteRef.current,
              title: draft.title,
              contentHtml: ed.getHTML(),
              plainText: ed.getText(),
              color: draft.colorId,
              attachments: draft.attachments,
            };
            const saved = await api.saveNote(vaultId, payload);
            noteRef.current = saved;
            localRevisionRef.current = saved.revision;
            lastSavedSeqRef.current = seqAtStart;
            if (localEditSeqRef.current !== seqAtStart && saveTimerRef.current === null) {
              saveRequestedRef.current = true;
            }
          }
        } catch (err) {
          hadError = true;
          console.error("Erro ao salvar post-it:", err);
          setSaveState("dirty");
          saveFailedRef.current = true;
          setSaveError(String(err));
        } finally {
          activeSaveLoopRef.current = null;
          if (!hadError) {
            saveFailedRef.current = false;
            setSaveError(null);
          }
          const bufferedRemote = pendingRemoteNoteRef.current;
          pendingRemoteNoteRef.current = null;
          const hasUnflushedLocalEdits =
            saveTimerRef.current !== null ||
            localEditSeqRef.current !== lastSavedSeqRef.current;
          if (!hadError && !hasUnflushedLocalEdits) {
            setSaveState("saved");
            if (bufferedRemote && bufferedRemote.revision > localRevisionRef.current) {
              applyRemoteNote(bufferedRemote);
            }
          }
        }
      })();

      activeSaveLoopRef.current = loop;
      await loop;
      return !saveFailedRef.current;
    },
    [vaultId, applyRemoteNote]
  );

  const scheduleSave = useCallback(() => {
    setSaveState("dirty");
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
    }
    saveTimerRef.current = window.setTimeout(() => {
      saveTimerRef.current = null;
      if (editorRef.current) {
        void persistNow(editorRef.current);
      }
    }, 450);
  }, [persistNow]);

  scheduleSaveRef.current = scheduleSave;
  const persistNowRef = useRef(persistNow);
  persistNowRef.current = persistNow;

  const editorPlaceholder = t(
    "Anote aqui... (Ctrl+V para colar prints)",
    "Write here... (Ctrl+V to paste screenshots)"
  );
  const editorPlaceholderRef = useRef(editorPlaceholder);
  editorPlaceholderRef.current = editorPlaceholder;

  const tRef = useRef(t);
  tRef.current = t;

  const editor = useEditor({
    extensions: [
      StarterKit.configure({
        heading: { levels: [1, 2] },
      }),
      Underline,
      TaskList,
      TaskItem.configure({ nested: true }),
      // Clicks are handled below (`linkClickHandler`): never by navigating this window
      Link.configure({ openOnClick: false }),
      Placeholder.configure({
        placeholder: () => editorPlaceholderRef.current,
      }),
    ],
    editorProps: {
      handleDOMEvents: {
        click: linkClickHandler((pt, en) => tRef.current(pt, en)),
        auxclick: linkClickHandler((pt, en) => tRef.current(pt, en)),
      },
    },
    content: "",
    onUpdate: () => {
      if (noteRef.current) {
        localEditSeqRef.current += 1;
        scheduleSaveRef.current();
      }
    },
  });

  useEffect(() => {
    editorRef.current = editor;
  }, [editor]);

  useEffect(() => {
    editorPlaceholderRef.current = editorPlaceholder;
    if (editor && !editor.isDestroyed) {
      try {
        editor.view.dispatch(editor.state.tr);
      } catch {
        // Editor view not mounted yet
      }
    }
  }, [editor, editorPlaceholder]);

  // Initial load of note, settings, and sticky state
  useEffect(() => {
    let active = true;
    (async () => {
      try {
        const [fetchedSettings, fetchedNote, fetchedSticky] = await Promise.all([
          api.getSettings(),
          api.getNote(vaultId, noteId),
          api.getStickyState(noteId),
        ]);
        if (!active) return;
        setSettings(fetchedSettings);
        applyGlobalTypography(fetchedSettings);

        noteRef.current = fetchedNote;
        localRevisionRef.current = fetchedNote.revision;
        draftRef.current = {
          title: fetchedNote.title,
          colorId: fetchedNote.color || "yellow",
          attachments: fetchedNote.attachments || [],
        };
        setTitle(fetchedNote.title);
        setColorId(fetchedNote.color || "yellow");
        setAttachments(fetchedNote.attachments || []);
        if (editor) {
          editor.commands.setContent(fetchedNote.contentHtml || "", false);
        }

        if (fetchedSticky) {
          setStickyState(fetchedSticky);
          const shouldStartCollapsed =
            initialCollapsed && Boolean(fetchedSticky.dockedEdge) && !fetchedSticky.dockLockedOpen;
          setIsCollapsed(shouldStartCollapsed);
        }
        setLoaded(true);
      } catch (err) {
        if (!active) return;
        setLoadError(String(err));
      }
    })();
    return () => {
      active = false;
    };
  }, [vaultId, noteId, editor, initialCollapsed]);

  // Load decrypted previews for image attachments
  useEffect(() => {
    let active = true;
    attachments
      .filter((a) => a.isImage)
      .forEach((att) => {
        if (imageUrls[att.hash] || imageFailed[att.hash]) return;
        getBlobDataUrl(vaultId, att.hash, att.mimeType)
          .then((url) => {
            if (active) {
              setImageUrls((prev) => ({ ...prev, [att.hash]: url }));
            }
          })
          .catch(() => {
            // Missing on this device, damaged or swapped in the vault folder
            if (active) setImageFailed((prev) => ({ ...prev, [att.hash]: true }));
          });
      });
    return () => {
      active = false;
    };
  }, [attachments, vaultId]);

  // Real-time synchronization listeners
  useEffect(() => {
    let unNoteUpd: (() => void) | undefined;
    let unNoteDel: (() => void) | undefined;
    let unSettings: (() => void) | undefined;
    let unStickySt: (() => void) | undefined;
    let unFlush: (() => void) | undefined;

    // The vault is about to be locked, which closes this window at once: what was typed in
    // the last half second, and not saved yet, is saved now. The lock waits for the answer.
    api
      .onStickyFlush(async (vaultIds) => {
        if (!vaultIds.includes(vaultId)) return;
        try {
          const pending =
            saveTimerRef.current !== null || localEditSeqRef.current !== lastSavedSeqRef.current;
          if (pending) await persistNowRef.current();
          else if (activeSaveLoopRef.current) await activeSaveLoopRef.current;
        } finally {
          // Answered even when the save failed: the vault is locked all the same
          void api.stickyFlushed(noteId);
        }
      })
      .then((fn) => (unFlush = fn));

    api
      .onNoteUpdated((ev) => {
        if (ev.vaultId !== vaultId || ev.note.id !== noteId) return;
        if (ev.note.deletedAt) {
          void api.closeStickyNote(noteId);
          return;
        }
        if (ev.note.revision <= localRevisionRef.current) return;
        if (activeSaveLoopRef.current) {
          if (
            !pendingRemoteNoteRef.current ||
            ev.note.revision > pendingRemoteNoteRef.current.revision
          ) {
            pendingRemoteNoteRef.current = ev.note;
          }
          return;
        }
        if (
          saveTimerRef.current !== null ||
          localEditSeqRef.current !== lastSavedSeqRef.current
        ) {
          return;
        }

        applyRemoteNote(ev.note);
      })
      .then((fn) => (unNoteUpd = fn));

    api
      .onNoteDeleted((ev) => {
        if (ev.noteId === noteId) {
          void api.closeStickyNote(noteId);
        }
      })
      .then((fn) => (unNoteDel = fn));

    api
      .onSettingsUpdated((next) => {
        setSettings(next);
        applyGlobalTypography(next);
        if (isCollapsedRef.current) {
          void api.setStickyDockExpanded(noteId, false);
        }
      })
      .then((fn) => (unSettings = fn));

    api
      .onStickyStateUpdated((st) => {
        if (st.noteId === noteId) {
          setStickyState(st);
          if (!st.dockedEdge) {
            setIsCollapsed(false);
          } else if (st.dockLockedOpen) {
            setIsCollapsed(false);
          }
        }
      })
      .then((fn) => (unStickySt = fn));

    return () => {
      unFlush?.();
      unNoteUpd?.();
      unNoteDel?.();
      unSettings?.();
      unStickySt?.();
    };
  }, [vaultId, noteId, applyRemoteNote]);

  // Persist window geometry on move/resize
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let geoTimer: number | null = null;
    const scheduleGeoSave = () => {
      if (geoTimer) window.clearTimeout(geoTimer);
      geoTimer = window.setTimeout(() => {
        void api.saveStickyGeometry(noteId, isCollapsedRef.current).then((saved) => {
          if (saved) {
            setStickyState((prev) => {
              const merged = {
                ...prev,
                x: saved.x,
                y: saved.y,
                width: saved.width,
                height: saved.height,
              };
              stickyStateRef.current = merged;
              return merged;
            });
          }
        });
      }, 420);
    };

    let unMoved: (() => void) | undefined;
    let unResized: (() => void) | undefined;

    win.onMoved(scheduleGeoSave).then((fn) => (unMoved = fn));
    win.onResized(scheduleGeoSave).then((fn) => (unResized = fn));

    return () => {
      if (geoTimer) window.clearTimeout(geoTimer);
      unMoved?.();
      unResized?.();
    };
  }, [noteId]);

  // Cleanup timers
  useEffect(() => {
    return () => {
      if (saveTimerRef.current) window.clearTimeout(saveTimerRef.current);
      if (hoverExpandTimerRef.current) window.clearTimeout(hoverExpandTimerRef.current);
      if (leaveCollapseTimerRef.current) window.clearTimeout(leaveCollapseTimerRef.current);
    };
  }, []);

  const clearDockTimers = useCallback(() => {
    if (hoverExpandTimerRef.current) {
      window.clearTimeout(hoverExpandTimerRef.current);
      hoverExpandTimerRef.current = null;
    }
    if (leaveCollapseTimerRef.current) {
      window.clearTimeout(leaveCollapseTimerRef.current);
      leaveCollapseTimerRef.current = null;
    }
  }, []);

  const expandDocked = useCallback(() => {
    clearDockTimers();
    justExpandedUntilRef.current = Date.now() + 380;
    isCollapsedRef.current = false;
    setIsCollapsed(false);
    void api.setStickyDockExpanded(noteId, true);
  }, [clearDockTimers, noteId]);

  const collapseDocked = useCallback(() => {
    const current = stickyStateRef.current;
    if (!current.dockedEdge || current.dockLockedOpen) return;
    clearDockTimers();
    justCollapsedUntilRef.current = Date.now() + 280;
    setShowColorMenu(false);
    setShowOpacityMenu(false);
    isCollapsedRef.current = true;
    setIsCollapsed(true);
    void api.setStickyDockExpanded(noteId, false);
  }, [clearDockTimers, noteId]);

  const collapseIfCursorOutside = useCallback(async () => {
    const current = stickyStateRef.current;
    if (!current.dockedEdge || current.dockLockedOpen || isCollapsedRef.current) return;
    if (showColorMenuRef.current || showOpacityMenuRef.current || isFileDialogOpenRef.current) {
      return;
    }
    if (isTauriRuntime()) {
      try {
        const inside = await api.isCursorInsideSticky(noteId);
        if (inside) return;
      } catch {
        // Fall through and collapse if cursor check fails
      }
    }
    const latest = stickyStateRef.current;
    if (!latest.dockedEdge || latest.dockLockedOpen || isCollapsedRef.current) return;
    if (showColorMenuRef.current || showOpacityMenuRef.current || isFileDialogOpenRef.current) {
      return;
    }
    collapseDocked();
  }, [collapseDocked, noteId]);

  const scheduleCollapseCheck = useCallback(
    (baseDelayMs: number) => {
      const current = stickyStateRef.current;
      if (!current.dockedEdge || current.dockLockedOpen || isCollapsedRef.current) return;
      if (showColorMenuRef.current || showOpacityMenuRef.current || isFileDialogOpenRef.current) {
        return;
      }
      const remainingGuard = Math.max(0, justExpandedUntilRef.current - Date.now());
      const delay = Math.max(baseDelayMs, remainingGuard + 120);
      if (leaveCollapseTimerRef.current) window.clearTimeout(leaveCollapseTimerRef.current);
      leaveCollapseTimerRef.current = window.setTimeout(() => {
        leaveCollapseTimerRef.current = null;
        void collapseIfCursorOutside();
      }, delay);
    },
    [collapseIfCursorOutside]
  );

  useEffect(() => {
    const handleWindowBlur = () => {
      scheduleCollapseCheck(180);
    };
    const handleWindowFocus = () => {
      isFileDialogOpenRef.current = false;
    };
    window.addEventListener("blur", handleWindowBlur);
    window.addEventListener("focus", handleWindowFocus);
    return () => {
      window.removeEventListener("blur", handleWindowBlur);
      window.removeEventListener("focus", handleWindowFocus);
    };
  }, [scheduleCollapseCheck]);

  const handleCollapsedMouseEnter = () => {
    if (hoverExpandTimerRef.current) window.clearTimeout(hoverExpandTimerRef.current);
    const baseDelay = Math.max(0, settings.dock.hoverDelayMs ?? 180);
    const remainingCollapseGuard = Math.max(0, justCollapsedUntilRef.current - Date.now());
    const delay = Math.max(baseDelay, remainingCollapseGuard);
    if (delay === 0) {
      expandDocked();
    } else {
      hoverExpandTimerRef.current = window.setTimeout(() => {
        hoverExpandTimerRef.current = null;
        expandDocked();
      }, delay);
    }
  };

  const handleCollapsedMouseLeave = () => {
    if (hoverExpandTimerRef.current) {
      window.clearTimeout(hoverExpandTimerRef.current);
      hoverExpandTimerRef.current = null;
    }
  };

  const handleExpandedMouseEnter = () => {
    if (leaveCollapseTimerRef.current) {
      window.clearTimeout(leaveCollapseTimerRef.current);
      leaveCollapseTimerRef.current = null;
    }
  };

  const handleExpandedMouseMove = () => {
    if (leaveCollapseTimerRef.current) {
      window.clearTimeout(leaveCollapseTimerRef.current);
      leaveCollapseTimerRef.current = null;
    }
  };

  const handleExpandedMouseLeave = () => {
    scheduleCollapseCheck(320);
  };

  const patchStickyState = async (
    patch: Partial<StickyWindowState>,
    expandedOverride?: boolean
  ) => {
    const next: StickyWindowState = { ...stickyStateRef.current, ...patch };
    stickyStateRef.current = next;
    setStickyState(next);
    try {
      const expanded = expandedOverride ?? !isCollapsedRef.current;
      const saved = await api.updateStickyState(next, expanded);
      stickyStateRef.current = saved;
      setStickyState(saved);
    } catch (err) {
      console.error("Erro ao atualizar estado da janela Post-it:", err);
    }
  };

  const handleToggleAlwaysOnTop = () => {
    void patchStickyState({ alwaysOnTop: !stickyStateRef.current.alwaysOnTop });
  };

  const handleToggleDock = () => {
    if (stickyStateRef.current.dockedEdge) {
      clearDockTimers();
      isCollapsedRef.current = false;
      setIsCollapsed(false);
      void patchStickyState({ dockedEdge: null, dockLockedOpen: false }, true);
    } else {
      clearDockTimers();
      justCollapsedUntilRef.current = Date.now() + 280;
      setShowColorMenu(false);
      setShowOpacityMenu(false);
      isCollapsedRef.current = true;
      setIsCollapsed(true);
      void patchStickyState(
        {
          dockedEdge: settings.dock.defaultSide || "right",
          alwaysOnTop: true,
          dockLockedOpen: false,
        },
        false
      );
    }
  };

  const handleFlipDockSide = () => {
    const current = stickyStateRef.current;
    if (!current.dockedEdge) return;
    const nextSide = current.dockedEdge === "right" ? "left" : "right";
    const shouldCollapse = !current.dockLockedOpen;
    if (shouldCollapse) {
      clearDockTimers();
      justCollapsedUntilRef.current = Date.now() + 280;
      setShowColorMenu(false);
      setShowOpacityMenu(false);
      isCollapsedRef.current = true;
      setIsCollapsed(true);
    }
    void patchStickyState({ dockedEdge: nextSide }, !shouldCollapse);
  };

  const handleToggleDockLockOpen = () => {
    void patchStickyState({ dockLockedOpen: !stickyStateRef.current.dockLockedOpen }, true);
  };

  const hasPendingLocalChanges = () =>
    saveTimerRef.current !== null ||
    activeSaveLoopRef.current !== null ||
    localEditSeqRef.current !== lastSavedSeqRef.current;

  const handleCloseSticky = useCallback(async () => {
    if (closingRef.current) return;
    closingRef.current = true;
    const hasPending =
      saveTimerRef.current !== null ||
      activeSaveLoopRef.current !== null ||
      localEditSeqRef.current !== lastSavedSeqRef.current;
    if (hasPending && editorRef.current && !(await persistNow(editorRef.current))) {
      // Not saved: the window stays open, with the reason on screen, so the text is not lost
      closingRef.current = false;
      return;
    }
    await api.closeStickyNote(noteId);
  }, [noteId, persistNow]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.key !== "Escape") return;
      if (isCollapsedRef.current) return;
      e.preventDefault();
      if (loadError) {
        void api.closeStickyNote(noteId);
      } else {
        void handleCloseSticky();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleCloseSticky, loadError, noteId]);

  const handleExpandToMainBoard = async () => {
    if (hasPendingLocalChanges() && editorRef.current && !(await persistNow(editorRef.current))) {
      return;
    }
    await api.focusMainNote(vaultId, noteId);
    await api.closeStickyNote(noteId);
  };

  const handleHeaderMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest("button, input, textarea, [data-no-drag='true']")) return;
    if (isTauriRuntime()) {
      void getCurrentWindow().startDragging();
    }
  };

  const startResize = (dir: ResizeDirection) => (e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (isTauriRuntime()) {
      void getCurrentWindow().startResizeDragging(dir);
    }
  };

  const handleFilesAdded = async (files: FileList | File[]) => {
    const arr = Array.from(files);
    if (arr.length === 0 || !editorRef.current) return;
    setAttachError(null);
    try {
      const added: AttachmentMeta[] = [];
      for (const file of arr) {
        const b64 = await fileToBase64(file);
        const mime = file.type || "application/octet-stream";
        const name = file.name || `${t("print", "screenshot")}-${Date.now()}.png`;
        const meta = await api.saveBlob(vaultId, name, mime, b64);
        added.push(meta);
        if (meta.isImage) {
          setImageUrls((prev) => ({
            ...prev,
            [meta.hash]: `data:${mime};base64,${b64}`,
          }));
        }
      }
      const next = [...draftRef.current.attachments, ...added];
      draftRef.current.attachments = next;
      setAttachments(next);
      await persistNow(editorRef.current, { attachments: next });
    } catch (err) {
      setAttachError(String(err));
    }
  };

  const handlePaste = (e: React.ClipboardEvent) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (let i = 0; i < items.length; i++) {
      if (items[i].kind === "file") {
        const f = items[i].getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      void handleFilesAdded(files);
    }
  };

  const handleDrop = (e: React.DragEvent) => {
    e.preventDefault();
    if (e.dataTransfer.files && e.dataTransfer.files.length > 0) {
      void handleFilesAdded(e.dataTransfer.files);
    }
  };

  const theme = settings.theme;
  const appearance = resolveNoteAppearance(colorId, settings.customColors, theme, "sticky");
  const isDockedLeft = stickyState.dockedEdge === "left";
  const isDockedRight = stickyState.dockedEdge === "right";

  if (loadError) {
    return (
      <div className="h-screen w-screen flex flex-col items-center justify-center p-4 bg-[#fef08a] text-[#422006] border border-[#eab308] rounded-md text-xs text-center gap-2">
        <p className="font-semibold">
          {t("Cofre trancado ou nota indisponível.", "Vault locked or note unavailable.")}
        </p>
        <button
          onClick={() => void api.closeStickyNote(noteId)}
          className="px-3 py-1 rounded bg-[#422006] text-[#fef08a] font-bold"
        >
          {t("Fechar", "Close")}
        </button>
      </div>
    );
  }

  // Collapsed Stiki Edge Tab
  if (stickyState.dockedEdge && isCollapsed) {
    return (
      <div
        onMouseEnter={handleCollapsedMouseEnter}
        onMouseLeave={handleCollapsedMouseLeave}
        onClick={expandDocked}
        title={`${title || t("Post-it", "Sticky Note")} — ${t(
          "Passe o mouse ou clique para abrir",
          "Hover or click to open"
        )}`}
        style={{
          opacity: Math.max(0.75, stickyState.opacity),
          ...appearance.cardStyle,
        }}
        className={`h-screen w-screen flex flex-col items-center justify-between py-2.5 px-0.5 cursor-pointer select-none border shadow-md transition-opacity ${
          appearance.cardClass
        } ${
          isDockedLeft
            ? "rounded-r-lg border-l-0"
            : "rounded-l-lg border-r-0"
        }`}
      >
        <div
          className={`w-1.5 h-1.5 rounded-full shrink-0 ${
            saveError ? "bg-rose-600 animate-pulse" : "bg-current opacity-55"
          }`}
          title={
            saveError
              ? t("Não salvo: abra para ver o motivo", "Not saved: open to see why")
              : t("Post-it ancorado na borda", "Sticky note docked to edge")
          }
        />
        <span className="writing-vertical text-[10px] font-bold tracking-wide truncate max-h-[75%] opacity-85">
          {title.trim() || t("Post-it", "Sticky Note")}
        </span>
        <div className="w-1 h-4 rounded-full bg-current opacity-35 shrink-0" />
      </div>
    );
  }

  const shellRadius = isDockedLeft
    ? "rounded-r-lg rounded-l-none"
    : isDockedRight
    ? "rounded-l-lg rounded-r-none"
    : theme === "classic"
    ? "rounded-sm postit-fold"
    : "rounded-xl";

  return (
    <div
      onMouseEnter={handleExpandedMouseEnter}
      onMouseMove={handleExpandedMouseMove}
      onMouseLeave={handleExpandedMouseLeave}
      onPaste={handlePaste}
      onDragOver={(e) => e.preventDefault()}
      onDrop={handleDrop}
      style={{
        opacity: stickyState.opacity,
        ...appearance.cardStyle,
      }}
      className={`relative h-screen w-screen flex flex-col border overflow-hidden shadow-postit-hover select-none ${appearance.cardClass} ${shellRadius}`}
    >
      {/* Invisible edge & corner resize handles */}
      <div
        onMouseDown={startResize("North")}
        className="absolute top-0 inset-x-2 h-1 cursor-ns-resize z-30"
      />
      <div
        onMouseDown={startResize("South")}
        className="absolute bottom-0 inset-x-2 h-1.5 cursor-ns-resize z-30"
      />
      {!isDockedLeft && (
        <div
          onMouseDown={startResize("West")}
          className="absolute left-0 inset-y-2 w-1.5 cursor-ew-resize z-30"
        />
      )}
      {!isDockedRight && (
        <div
          onMouseDown={startResize("East")}
          className="absolute right-0 inset-y-2 w-1.5 cursor-ew-resize z-30"
        />
      )}
      <div
        onMouseDown={startResize("NorthWest")}
        className="absolute top-0 left-0 w-2.5 h-2.5 cursor-nwse-resize z-30"
      />
      <div
        onMouseDown={startResize("NorthEast")}
        className="absolute top-0 right-0 w-2.5 h-2.5 cursor-nesw-resize z-30"
      />
      <div
        onMouseDown={startResize("SouthWest")}
        className="absolute bottom-0 left-0 w-2.5 h-2.5 cursor-nesw-resize z-30"
      />
      <div
        onMouseDown={startResize("SouthEast")}
        className="absolute bottom-0 right-0 w-3.5 h-3.5 cursor-nwse-resize z-30"
      />

      {/* Minimalist draggable header bar */}
      <header
        onMouseDown={handleHeaderMouseDown}
        style={appearance.headerStyle}
        className={`px-1.5 py-1.5 flex items-center justify-between gap-1 border-b border-black/10 cursor-grab active:cursor-grabbing shrink-0 ${appearance.headerClass}`}
      >
        <div
          className="flex items-center gap-1 min-w-0 opacity-75"
          title={
            saveError
              ? t("Não salvo", "Not saved")
              : saveState === "saving"
              ? t("Salvando...", "Saving...")
              : saveState === "dirty"
              ? t("Alterações pendentes...", "Pending changes...")
              : t("Arraste para mover o Post-it", "Drag to move sticky note")
          }
        >
          <GripHorizontal className="w-3.5 h-3.5 shrink-0" />
          <span
            className={`w-1.5 h-1.5 rounded-full shrink-0 ${
              saveError
                ? "bg-rose-600 animate-pulse"
                : saveState === "saved"
                ? "bg-emerald-600/70"
                : "bg-amber-600 animate-pulse"
            }`}
          />
          {!stickyState.dockedEdge && (
            <span className="text-[10px] font-semibold truncate hidden min-[340px]:inline">
              {saveState === "saving" ? t("Salvando...", "Saving...") : t("Post-it", "Sticky")}
            </span>
          )}
        </div>

        <div
          data-no-drag="true"
          className="flex items-center gap-0.5 shrink-0"
        >
          {/* Always on Top */}
          <button
            type="button"
            onClick={handleToggleAlwaysOnTop}
            title={
              stickyState.alwaysOnTop
                ? t(
                    "Sempre no topo: ATIVO (clique para desativar)",
                    "Always on top: ON (click to turn off)"
                  )
                : t("Manter sempre no topo (Always on Top)", "Keep always on top")
            }
            className={`px-1.5 py-1 rounded transition inline-flex items-center gap-0.5 text-[10px] font-semibold ${
              stickyState.alwaysOnTop || stickyState.dockedEdge
                ? "bg-black/20 opacity-100"
                : "opacity-70 hover:opacity-100 hover:bg-black/10"
            }`}
          >
            <Pin
              className={`w-3 h-3 shrink-0 ${
                stickyState.alwaysOnTop || stickyState.dockedEdge ? "fill-current" : ""
              }`}
            />
            <span className="hidden min-[290px]:inline">{t("Topo", "Top")}</span>
          </button>

          {/* Dock to screen edge (Stiki mode) */}
          <button
            type="button"
            onClick={handleToggleDock}
            title={
              stickyState.dockedEdge
                ? t(
                    "Desancorar da borda (voltar ao modo livre)",
                    "Undock from edge (return to free mode)"
                  )
                : settings.dock.defaultSide === "left"
                ? t("Ancorar na borda esquerda (estilo Stiki)", "Dock to left edge (Stiki style)")
                : t("Ancorar na borda direita (estilo Stiki)", "Dock to right edge (Stiki style)")
            }
            className={`px-1.5 py-1 rounded transition inline-flex items-center gap-0.5 text-[10px] font-semibold ${
              stickyState.dockedEdge
                ? "bg-black/20 opacity-100"
                : "opacity-70 hover:opacity-100 hover:bg-black/10"
            }`}
          >
            {isDockedLeft || (!stickyState.dockedEdge && settings.dock.defaultSide === "left") ? (
              <PanelLeft className="w-3 h-3 shrink-0" />
            ) : (
              <PanelRight className="w-3 h-3 shrink-0" />
            )}
            {!stickyState.dockedEdge && (
              <span className="hidden min-[300px]:inline">{t("Borda", "Dock")}</span>
            )}
          </button>

          {/* Extra Dock Controls: flip edge + lock open */}
          {stickyState.dockedEdge && (
            <>
              <button
                type="button"
                onClick={handleFlipDockSide}
                title={t(
                  "Trocar lado da borda (Esquerda ↔ Direita)",
                  "Switch dock side (Left ↔ Right)"
                )}
                className="p-1 rounded opacity-75 hover:opacity-100 hover:bg-black/10 transition"
              >
                <ArrowLeftRight className="w-3 h-3" />
              </button>
              <button
                type="button"
                onClick={handleToggleDockLockOpen}
                title={
                  stickyState.dockLockedOpen
                    ? t(
                        "Destravar (recolhe ao sair com o mouse)",
                        "Unlock (collapses when mouse leaves)"
                      )
                    : t("Travar aberto na borda", "Lock open at edge")
                }
                className={`p-1 rounded transition ${
                  stickyState.dockLockedOpen
                    ? "bg-black/20 opacity-100"
                    : "opacity-70 hover:opacity-100 hover:bg-black/10"
                }`}
              >
                {stickyState.dockLockedOpen ? (
                  <Lock className="w-3 h-3" />
                ) : (
                  <LockOpen className="w-3 h-3" />
                )}
              </button>
            </>
          )}

          {/* Opacity popover toggle */}
          <button
            type="button"
            onClick={() => {
              setShowOpacityMenu((v) => !v);
              setShowColorMenu(false);
            }}
            title={`${t("Opacidade", "Opacity")} (${Math.round(stickyState.opacity * 100)}%)`}
            className={`p-1 rounded transition ${
              showOpacityMenu ? "bg-black/20 opacity-100" : "opacity-70 hover:opacity-100 hover:bg-black/10"
            }`}
          >
            <Droplet className="w-3 h-3" />
          </button>

          {/* Color picker toggle */}
          <button
            type="button"
            onClick={() => {
              setShowColorMenu((v) => !v);
              setShowOpacityMenu(false);
            }}
            title={t("Cor do Post-it", "Sticky note color")}
            className={`p-1 rounded transition ${
              showColorMenu ? "bg-black/20 opacity-100" : "opacity-70 hover:opacity-100 hover:bg-black/10"
            }`}
          >
            <Palette className="w-3 h-3" />
          </button>

          {/* Compact formatting bar toggle */}
          <button
            type="button"
            onClick={() => setShowToolbar((v) => !v)}
            title={t("Formatação rápida", "Quick formatting")}
            className={`p-1 rounded transition ${
              showToolbar ? "bg-black/20 opacity-100" : "opacity-70 hover:opacity-100 hover:bg-black/10"
            }`}
          >
            <Type className="w-3 h-3" />
          </button>

          {/* Expand back into main board (closes floating Post-it) */}
          <button
            type="button"
            onClick={() => void handleExpandToMainBoard()}
            title={t(
              "Expandir no mural principal (fecha este Post-it flutuante)",
              "Open in main board (closes this floating sticky note)"
            )}
            className="p-1 rounded opacity-70 hover:opacity-100 hover:bg-black/10 transition"
          >
            <Maximize2 className="w-3 h-3" />
          </button>

          {/* Close floating Post-it */}
          <button
            type="button"
            onClick={() => void handleCloseSticky()}
            title={t(
              "Fechar Post-it flutuante (Esc) — a nota continua salva no mural",
              "Close floating sticky note (Esc) — note stays saved on the board"
            )}
            className="p-1 rounded opacity-75 hover:opacity-100 hover:bg-rose-500/25 transition"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </header>

      {/* Inline Opacity Drawer */}
      {showOpacityMenu && (
        <div className="px-3 py-2 border-b border-black/10 bg-black/[0.06] flex items-center gap-2 text-[11px]">
          <span className="font-semibold shrink-0">{t("Opacidade", "Opacity")}</span>
          <input
            type="range"
            min={35}
            max={100}
            step={5}
            value={Math.round(stickyState.opacity * 100)}
            onChange={(e) => {
              const val = Number(e.target.value) / 100;
              void patchStickyState({ opacity: val });
            }}
            className="flex-1 accent-amber-600 cursor-pointer"
          />
          <span className="font-mono w-8 text-right">{Math.round(stickyState.opacity * 100)}%</span>
        </div>
      )}

      {/* Inline Color Swatch Drawer */}
      {showColorMenu && (
        <div className="px-3 py-2 border-b border-black/10 bg-black/[0.06] flex flex-wrap items-center gap-1.5">
          {NOTE_COLORS.map((c) => (
            <button
              key={c.id}
              type="button"
              title={colorLabel(c.id, c.label)}
              onClick={() => {
                draftRef.current.colorId = c.id;
                setColorId(c.id);
                setShowColorMenu(false);
                if (editorRef.current) void persistNow(editorRef.current, { color: c.id });
              }}
              style={{ backgroundColor: c.swatch }}
              className={`w-5 h-5 rounded-full border transition ${
                colorId === c.id
                  ? "ring-2 ring-offset-1 ring-current scale-110 border-black/40"
                  : "border-black/20 hover:scale-105"
              }`}
            />
          ))}
          {settings.customColors.map((c) => (
            <button
              key={c.id}
              type="button"
              title={`${c.label} (${c.hex})`}
              onClick={() => {
                draftRef.current.colorId = c.id;
                setColorId(c.id);
                setShowColorMenu(false);
                if (editorRef.current) void persistNow(editorRef.current, { color: c.id });
              }}
              style={{ backgroundColor: c.hex }}
              className={`w-5 h-5 rounded-full border transition ${
                colorId === c.id
                  ? "ring-2 ring-offset-1 ring-current scale-110 border-black/40"
                  : "border-black/25 hover:scale-105"
              }`}
            />
          ))}
        </div>
      )}

      {/* Optional Compact Formatting Toolbar */}
      {showToolbar && editor && (
        <div className="px-2 py-1 border-b border-black/10 bg-black/[0.04] flex items-center gap-0.5 flex-wrap">
          <button
            type="button"
            onClick={() => editor.chain().focus().toggleBold().run()}
            className={`p-1 rounded ${editor.isActive("bold") ? "bg-black/15" : "hover:bg-black/10"}`}
            title={t("Negrito", "Bold")}
          >
            <Bold className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => editor.chain().focus().toggleItalic().run()}
            className={`p-1 rounded ${editor.isActive("italic") ? "bg-black/15" : "hover:bg-black/10"}`}
            title={t("Itálico", "Italic")}
          >
            <Italic className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => editor.chain().focus().toggleUnderline().run()}
            className={`p-1 rounded ${
              editor.isActive("underline") ? "bg-black/15" : "hover:bg-black/10"
            }`}
            title={t("Sublinhado", "Underline")}
          >
            <UnderlineIcon className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => editor.chain().focus().toggleTaskList().run()}
            className={`p-1 rounded ${
              editor.isActive("taskList") ? "bg-black/15" : "hover:bg-black/10"
            }`}
            title={t("Checklist", "Checklist")}
          >
            <CheckSquare className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => editor.chain().focus().toggleBulletList().run()}
            className={`p-1 rounded ${
              editor.isActive("bulletList") ? "bg-black/15" : "hover:bg-black/10"
            }`}
            title={t("Lista", "Bullet list")}
          >
            <List className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              isFileDialogOpenRef.current = true;
              imageInputRef.current?.click();
            }}
            className="p-1 rounded hover:bg-black/10"
            title={t("Anexar imagem", "Attach image")}
          >
            <ImagePlus className="w-3.5 h-3.5" />
          </button>
          <input
            ref={imageInputRef}
            type="file"
            accept="image/*"
            multiple
            className="hidden"
            onChange={(e) => {
              isFileDialogOpenRef.current = false;
              if (e.target.files) void handleFilesAdded(e.target.files);
            }}
          />
        </div>
      )}

      {saveError && (
        <div
          role="alert"
          data-no-drag="true"
          className="px-3 py-1.5 border-b border-rose-300 bg-rose-50 text-[11px] text-rose-900 flex flex-wrap items-center gap-1.5 shrink-0"
        >
          <span className="flex-1 min-w-[9rem] select-text">
            {t(
              `Não foi possível salvar: ${saveError}`,
              `Could not save: ${saveError}`
            )}{" "}
            {t(
              "O que você escreveu continua aqui: copie-o antes de fechar, se precisar.",
              "What you wrote is still here: copy it before closing, if you need it."
            )}
          </span>
          <button
            type="button"
            onClick={() => void api.closeStickyNote(noteId)}
            className="px-2 py-0.5 rounded bg-rose-200 hover:bg-rose-300 font-semibold"
          >
            {t("Fechar sem salvar", "Close without saving")}
          </button>
        </div>
      )}
      {attachError && (
        <div
          role="alert"
          data-no-drag="true"
          className="px-3 py-1.5 border-b border-rose-300 bg-rose-50 text-[11px] text-rose-900 flex items-start gap-1.5 shrink-0"
        >
          <span className="flex-1 select-text">
            {t(
              `Não foi possível anexar o arquivo: ${attachError}`,
              `Could not attach the file: ${attachError}`
            )}
          </span>
          <button
            type="button"
            onClick={() => setAttachError(null)}
            title={t("Fechar aviso", "Dismiss")}
            className="p-0.5 rounded hover:bg-rose-200"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      )}

      {/* Post-it Body */}
      <div className="flex-1 overflow-y-auto px-3.5 py-2.5 space-y-2 note-typography">
        {!loaded ? (
          <div className="text-xs opacity-60 py-4 text-center">
            {t("Carregando nota...", "Loading note...")}
          </div>
        ) : (
          <>
            <input
              type="text"
              value={title}
              onChange={(e) => {
                const nextTitle = e.target.value;
                draftRef.current.title = nextTitle;
                localEditSeqRef.current += 1;
                setTitle(nextTitle);
                scheduleSave();
              }}
              placeholder={t("Título...", "Title...")}
              className="w-full bg-transparent font-bold text-[1.05em] focus:outline-none placeholder:opacity-45 select-text"
            />
            <div className="tiptap-editor tiptap-sticky">
              <EditorContent editor={editor} />
            </div>

            {attachments.some((a) => a.isImage) && (
              <div className="grid grid-cols-2 gap-1.5 pt-1.5 border-t border-black/10">
                {attachments
                  .filter((a) => a.isImage)
                  .map((att) => (
                    <div
                      key={att.id}
                      className="rounded overflow-hidden border border-black/15 bg-black/5"
                    >
                      {imageUrls[att.hash] ? (
                        <img
                          src={imageUrls[att.hash]}
                          alt={att.filename}
                          className="w-full h-20 object-cover"
                        />
                      ) : (
                        <div className="h-20 flex items-center justify-center text-center px-1 text-[10px] opacity-60">
                          {imageFailed[att.hash]
                            ? t("Não foi possível abrir esta imagem", "Could not open this image")
                            : "..."}
                        </div>
                      )}
                    </div>
                  ))}
              </div>
            )}

            {attachments.some((a) => !a.isImage) && (
              <div className="flex flex-wrap gap-1 pt-1">
                {attachments
                  .filter((a) => !a.isImage)
                  .map((att) => (
                    <span
                      key={att.id}
                      className="inline-flex items-center gap-1 text-[10px] px-1.5 py-0.5 rounded bg-black/10"
                    >
                      <Paperclip className="w-2.5 h-2.5" />
                      <span className="truncate max-w-[120px]">{att.filename}</span>
                    </span>
                  ))}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
};
