import React, { useCallback, useEffect, useRef, useState } from "react";
import { EditorContent, useEditor } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import Underline from "@tiptap/extension-underline";
import TaskList from "@tiptap/extension-task-list";
import TaskItem from "@tiptap/extension-task-item";
import Link from "@tiptap/extension-link";
import Placeholder from "@tiptap/extension-placeholder";
import { message } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  Bold,
  Camera,
  CheckSquare,
  Code,
  Download,
  Heading2,
  ImagePlus,
  Italic,
  Link2,
  List,
  ListOrdered,
  Paperclip,
  PenLine,
  PictureInPicture2,
  Pin,
  Plus,
  Strikethrough,
  Trash2,
  Underline as UnderlineIcon,
  X,
} from "lucide-react";
import { useAndroidBack } from "../androidBack";
import { api, fileToBase64, formatBytes, getBlobDataUrl } from "../api";
import { useI18n } from "../i18n";
import { linkClickHandler } from "../links";
import { HandwritingPad } from "./HandwritingPad";
import {
  NOTE_COLORS,
  resolveNoteAppearance,
  type AttachmentMeta,
  type CustomColor,
  type Note,
  type ThemePreset,
} from "../types";

/** The files of a paste (a screenshot, copied files), leaving out text. */
const filesIn = (data: DataTransfer | null): File[] => {
  const files: File[] = [];
  for (const item of Array.from(data?.items ?? [])) {
    if (item.kind !== "file") continue;
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  return files;
};

interface NoteEditorModalProps {
  vaultId: string;
  encrypted: boolean;
  note: Note;
  theme: ThemePreset;
  customColors: CustomColor[];
  isMobile?: boolean;
  /** The vault takes no changes (it was replaced by a new one): the note is only shown. */
  readOnly?: boolean;
  onSave: (note: Note) => Promise<Note>;
  onDetachSticky: (note: Note) => Promise<void>;
  onClose: () => void;
  onMoveToTrash: (note: Note) => void;
}

export const NoteEditorModal: React.FC<NoteEditorModalProps> = ({
  vaultId,
  encrypted,
  note: initialNote,
  theme,
  customColors,
  isMobile = false,
  readOnly = false,
  onSave,
  onDetachSticky,
  onClose,
  onMoveToTrash,
}) => {
  const { t, locale, colorLabel } = useI18n();
  const [title, setTitle] = useState(initialNote.title);
  const [colorId, setColorId] = useState(initialNote.color || "yellow");
  const [tags, setTags] = useState<string[]>(initialNote.tags || []);
  const [tagInput, setTagInput] = useState("");
  // Address being typed for a link (`null`: the link field is closed). An inline field instead of
  // `window.prompt`, whose buttons the Android WebView always shows in English.
  const [linkDraft, setLinkDraft] = useState<string | null>(null);
  const [pinned, setPinned] = useState(initialNote.pinned);
  const [archived, setArchived] = useState(initialNote.archived);
  const [attachments, setAttachments] = useState<AttachmentMeta[]>(initialNote.attachments || []);
  const [imageUrls, setImageUrls] = useState<Record<string, string>>({});
  const [saveState, setSaveState] = useState<"saved" | "saving" | "dirty">("saved");
  // Why the last save failed. While it is set the note stays open: closing would drop the text.
  const [saveError, setSaveError] = useState<string | null>(null);
  const saveFailedRef = useRef(false);
  const [imageFailed, setImageFailed] = useState<Record<string, boolean>>({});
  const [uploading, setUploading] = useState(false);
  /** The sheet for writing by hand (the S Pen) is open. */
  const [handwriting, setHandwriting] = useState(false);

  const noteRef = useRef<Note>(initialNote);
  const draftRef = useRef({
    title: initialNote.title,
    colorId: initialNote.color || "yellow",
    tags: initialNote.tags || [],
    pinned: initialNote.pinned,
    archived: initialNote.archived,
    attachments: initialNote.attachments || [],
  });
  const onSaveRef = useRef(onSave);
  onSaveRef.current = onSave;
  const editorRef = useRef<ReturnType<typeof useEditor>>(null);
  const saveTimerRef = useRef<number | null>(null);
  const activeSaveLoopRef = useRef<Promise<void> | null>(null);
  const saveRequestedRef = useRef(false);
  const localEditSeqRef = useRef(0);
  const lastSavedSeqRef = useRef(0);
  const pendingRemoteNoteRef = useRef<Note | null>(null);
  const scheduleSaveRef = useRef<() => void>(() => {});
  const closingRef = useRef(false);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const imageInputRef = useRef<HTMLInputElement>(null);
  /** Phone only: a file field that asks for a capture, so the WebView opens the camera. */
  const cameraInputRef = useRef<HTMLInputElement>(null);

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
        placeholder: t(
          "Escreva sua nota, crie checklists ou cole prints com Ctrl+V...",
          "Write your note, create checklists, or paste screenshots with Ctrl+V..."
        ),
      }),
    ],
    editorProps: {
      handleDOMEvents: {
        click: linkClickHandler((pt, en) => tRef.current(pt, en)),
        auxclick: linkClickHandler((pt, en) => tRef.current(pt, en)),
      },
    },
    content: initialNote.contentHtml || "",
    editable: !readOnly,
    onUpdate: () => {
      localEditSeqRef.current += 1;
      scheduleSaveRef.current();
    },
  });

  useEffect(() => {
    editorRef.current = editor;
  }, [editor]);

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

  const applyRemoteNote = useCallback((remote: Note) => {
    if (remote.revision <= noteRef.current.revision) return;
    noteRef.current = remote;
    draftRef.current = {
      title: remote.title,
      colorId: remote.color || "yellow",
      tags: remote.tags || [],
      pinned: remote.pinned,
      archived: remote.archived,
      attachments: remote.attachments || [],
    };
    setTitle(remote.title);
    setColorId(remote.color || "yellow");
    setTags(remote.tags || []);
    setPinned(remote.pinned);
    setArchived(remote.archived);
    setAttachments(remote.attachments || []);
    const ed = editorRef.current;
    if (ed && ed.getHTML() !== remote.contentHtml) {
      ed.commands.setContent(remote.contentHtml || "", false);
    }
  }, []);

  /** Saves what is pending. Answers `false` when the save failed: the text is then only here. */
  const persistNow = useCallback(
    async (overrides?: Partial<Note>): Promise<boolean> => {
      if (readOnly) return true;
      if (overrides) {
        if (overrides.title !== undefined) draftRef.current.title = overrides.title;
        if (overrides.color !== undefined) draftRef.current.colorId = overrides.color;
        if (overrides.tags !== undefined) draftRef.current.tags = overrides.tags;
        if (overrides.pinned !== undefined) draftRef.current.pinned = overrides.pinned;
        if (overrides.archived !== undefined) draftRef.current.archived = overrides.archived;
        if (overrides.attachments !== undefined) draftRef.current.attachments = overrides.attachments;
        localEditSeqRef.current += 1;
      }

      if (!editorRef.current) return true;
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
            const ed = editorRef.current;
            if (!ed) break;
            const seqAtStart = localEditSeqRef.current;
            const draft = draftRef.current;
            setSaveState("saving");
            const updated: Note = {
              ...noteRef.current,
              title: draft.title,
              contentHtml: ed.getHTML(),
              plainText: ed.getText(),
              color: draft.colorId,
              tags: draft.tags,
              pinned: draft.pinned,
              archived: draft.archived,
              attachments: draft.attachments,
            };
            const saved = await onSaveRef.current(updated);
            noteRef.current = saved;
            lastSavedSeqRef.current = seqAtStart;
            if (localEditSeqRef.current !== seqAtStart && saveTimerRef.current === null) {
              saveRequestedRef.current = true;
            }
          }
        } catch (e) {
          hadError = true;
          console.error("Erro ao salvar nota:", e);
          setSaveState("dirty");
          saveFailedRef.current = true;
          setSaveError(String(e));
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
            if (bufferedRemote && bufferedRemote.revision > noteRef.current.revision) {
              applyRemoteNote(bufferedRemote);
            }
          }
        }
      })();

      activeSaveLoopRef.current = loop;
      await loop;
      return !saveFailedRef.current;
    },
    [applyRemoteNote, readOnly]
  );

  const scheduleSave = useCallback(() => {
    setSaveState("dirty");
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
    }
    saveTimerRef.current = window.setTimeout(() => {
      saveTimerRef.current = null;
      void persistNow();
    }, 550);
  }, [persistNow]);

  scheduleSaveRef.current = scheduleSave;

  useEffect(() => {
    return () => {
      if (saveTimerRef.current !== null) {
        window.clearTimeout(saveTimerRef.current);
      }
    };
  }, []);

  // Leaving the app (Android sends it to the background): save what is still waiting for the
  // debounce now. Then the sync that runs on leaving takes this edit too, while the app still
  // has network.
  useEffect(() => {
    const onVisibilityChange = () => {
      if (document.visibilityState !== "hidden") return;
      const hasPending =
        saveTimerRef.current !== null ||
        localEditSeqRef.current !== lastSavedSeqRef.current;
      if (hasPending) void persistNow();
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => document.removeEventListener("visibilitychange", onVisibilityChange);
  }, [persistNow]);

  // Live sync if the same note is edited in a floating Post-it window
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    api
      .onNoteUpdated((ev) => {
        if (ev.vaultId !== vaultId || ev.note.id !== noteRef.current.id) return;
        if (ev.note.revision <= noteRef.current.revision) return;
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
      .then((fn) => (unlisten = fn));
    return () => {
      unlisten?.();
    };
  }, [vaultId, applyRemoteNote]);

  const handleClose = useCallback(async () => {
    if (closingRef.current) return;
    closingRef.current = true;
    const hasPending =
      saveTimerRef.current !== null ||
      activeSaveLoopRef.current !== null ||
      localEditSeqRef.current !== lastSavedSeqRef.current;
    if (hasPending && !(await persistNow())) {
      // Not saved: the note stays open, with the reason on screen, so the text is not lost
      closingRef.current = false;
      return;
    }
    onClose();
  }, [persistNow, onClose]);

  // On the phone, Android's Back closes the note as "Done" does, saving what is pending
  useAndroidBack(true, () => {
    void handleClose();
  });

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.key !== "Escape") return;
      e.preventDefault();
      void handleClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleClose]);

  /** Attaches the files. `false` when they were not saved (the reason was shown). */
  const handleFilesAdded = async (files: FileList | File[]): Promise<boolean> => {
    const arr = Array.from(files);
    if (arr.length === 0 || readOnly) return false;
    setUploading(true);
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
      await persistNow({ attachments: next });
      return true;
    } catch (err) {
      await message(
        t(`Não foi possível anexar o arquivo: ${err}`, `Could not attach the file: ${err}`),
        { title: "A Note", kind: "error" }
      );
      return false;
    } finally {
      setUploading(false);
    }
  };

  const handlePaste = (e: React.ClipboardEvent) => {
    const files = filesIn(e.clipboardData);
    if (files.length > 0) {
      e.preventDefault();
      void handleFilesAdded(files);
    }
  };

  // A new note opens with the focus still on the board button that opened it, so Ctrl+V lands
  // outside this window and `handlePaste` never sees it. While the note is open, a file pasted
  // anywhere else comes here too.
  const windowRef = useRef<HTMLDivElement>(null);
  const handleFilesAddedRef = useRef(handleFilesAdded);
  handleFilesAddedRef.current = handleFilesAdded;
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      if (windowRef.current?.contains(e.target as Node)) return; // `handlePaste` takes it
      const files = filesIn(e.clipboardData);
      if (files.length === 0) return;
      e.preventDefault();
      void handleFilesAddedRef.current(files);
    };
    document.addEventListener("paste", onPaste);
    return () => document.removeEventListener("paste", onPaste);
  }, []);

  const handleDrop = (e: React.DragEvent) => {
    e.preventDefault();
    if (e.dataTransfer.files && e.dataTransfer.files.length > 0) {
      void handleFilesAdded(e.dataTransfer.files);
    }
  };

  const handleDownloadAttachment = async (att: AttachmentMeta) => {
    if (isMobile) {
      // The Android WebView ignores a link with `download`: the app saves the file itself.
      try {
        const where = await api.saveAttachmentToDownloads(
          vaultId,
          att.hash,
          att.filename,
          att.mimeType
        );
        await message(t(`Anexo salvo em ${where}.`, `Attachment saved to ${where}.`), {
          title: "A Note",
        });
      } catch (err) {
        await message(
          t(`Não foi possível salvar o anexo: ${err}`, `Could not save the attachment: ${err}`),
          { title: "A Note", kind: "error" }
        );
      }
      return;
    }
    try {
      const url = await getBlobDataUrl(vaultId, att.hash, att.mimeType);
      const a = document.createElement("a");
      a.href = url;
      a.download = att.filename;
      a.click();
    } catch (err) {
      // Missing on this device, or refused because its content does not match its name
      await message(
        t(
          `Não foi possível abrir o anexo "${att.filename}": ${err}`,
          `Could not open the attachment "${att.filename}": ${err}`
        ),
        { title: "A Note", kind: "error" }
      );
    }
  };

  const handleRemoveAttachment = async (attId: string) => {
    const next = draftRef.current.attachments.filter((a) => a.id !== attId);
    draftRef.current.attachments = next;
    setAttachments(next);
    await persistNow({ attachments: next });
  };

  const handleAddTag = () => {
    const clean = tagInput.trim().replace(/^#/, "").toLowerCase();
    if (!clean || draftRef.current.tags.includes(clean)) {
      setTagInput("");
      return;
    }
    const next = [...draftRef.current.tags, clean];
    draftRef.current.tags = next;
    setTags(next);
    setTagInput("");
    void persistNow({ tags: next });
  };

  const handleRemoveTag = (tag: string) => {
    const next = draftRef.current.tags.filter((t) => t !== tag);
    draftRef.current.tags = next;
    setTags(next);
    void persistNow({ tags: next });
  };

  const handleInsertLink = () => {
    if (!editor) return;
    setLinkDraft(linkDraft === null ? editor.getAttributes("link").href || "" : null);
  };

  const applyLink = (url: string) => {
    setLinkDraft(null);
    if (!editor) return;
    if (url.trim() === "") {
      editor.chain().focus().extendMarkRange("link").unsetLink().run();
    } else {
      editor.chain().focus().extendMarkRange("link").setLink({ href: url.trim() }).run();
    }
  };

  const handleDetach = async () => {
    if (!(await persistNow())) return;
    if (noteRef.current.id) {
      await onDetachSticky(noteRef.current);
      onClose();
    }
  };

  const appearance = resolveNoteAppearance(colorId, customColors, theme, "modal");
  const modalShapeClass = theme === "classic" ? "postit-fold rounded-md" : "rounded-2xl";

  const toolbarBtn = (active: boolean) =>
    `p-1.5 rounded transition cursor-pointer ${
      active
        ? theme === "modern"
          ? "bg-cyan-500/30 text-cyan-200"
          : "bg-black/15 font-bold"
        : "hover:bg-black/10 opacity-80 hover:opacity-100"
    }`;

  return (
    <div
      onClick={() => void handleClose()}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-[2px] p-0 sm:p-4"
    >
      <div
        ref={windowRef}
        onClick={(e) => e.stopPropagation()}
        onPaste={handlePaste}
        onDragOver={(e) => e.preventDefault()}
        onDrop={handleDrop}
        style={appearance.cardStyle}
        className={`w-full h-full sm:h-auto sm:max-w-2xl sm:max-h-[88vh] flex flex-col border-0 sm:border shadow-2xl overflow-hidden safe-pt safe-pb ${appearance.cardClass} ${
          isMobile
            ? "rounded-none"
            : theme === "classic"
            ? "rounded-none sm:rounded-md postit-fold"
            : "rounded-none sm:rounded-2xl"
        }`}
      >
        {/* Classic Post-it header band */}
        {theme === "classic" && (
          <div
            style={appearance.headerStyle}
            className={`h-2.5 w-full ${appearance.headerClass} border-b border-black/10 shrink-0`}
          />
        )}

        {/* Title & top actions */}
        <div className="px-5 pt-4 pb-2 flex items-center gap-2">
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
            placeholder={t("Título da nota...", "Note title...")}
            readOnly={readOnly}
            className="flex-1 bg-transparent text-lg font-bold focus:outline-none placeholder:opacity-45 select-text"
          />
          {!isMobile && !readOnly && (
            <button
              onClick={() => void handleDetach()}
              title={t("Destacar em janela Post-it flutuante", "Pop out as floating sticky note")}
              className="p-1.5 rounded-lg hover:bg-black/10 opacity-75 hover:opacity-100"
            >
              <PictureInPicture2 className="w-4 h-4" />
            </button>
          )}
          {!readOnly && (
            <>
              <button
                onClick={() => {
                  const next = !draftRef.current.pinned;
                  draftRef.current.pinned = next;
                  setPinned(next);
                  void persistNow({ pinned: next });
                }}
                title={pinned ? t("Desafixar", "Unpin") : t("Fixar no topo", "Pin to top")}
                className={`p-1.5 rounded-lg hover:bg-black/10 ${pinned ? "bg-black/10" : "opacity-70"}`}
              >
                <Pin className={`w-4 h-4 ${pinned ? "fill-current" : ""}`} />
              </button>
              <button
                onClick={() => {
                  const next = !draftRef.current.archived;
                  draftRef.current.archived = next;
                  setArchived(next);
                  void persistNow({ archived: next });
                }}
                title={archived ? t("Desarquivar", "Unarchive") : t("Arquivar", "Archive")}
                className={`p-1.5 rounded-lg hover:bg-black/10 ${archived ? "bg-black/10" : "opacity-70"}`}
              >
                <Archive className="w-4 h-4" />
              </button>
              <button
                onClick={() => {
                  onMoveToTrash(noteRef.current);
                  onClose();
                }}
                title={t("Mover para lixeira", "Move to trash")}
                className="p-1.5 rounded-lg hover:bg-black/10 opacity-70 hover:opacity-100"
              >
                <Trash2 className="w-4 h-4" />
              </button>
            </>
          )}
          <button
            onClick={() => void handleClose()}
            title={
              readOnly
                ? t("Fechar (Esc)", "Close (Esc)")
                : t("Fechar (Esc) — salva automaticamente", "Close (Esc) — auto-saves")
            }
            className="p-1.5 rounded-lg hover:bg-black/10"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Rich Formatting Toolbar */}
        {editor && !readOnly && (
          <div className="px-3 sm:px-4 py-1.5 border-y border-black/10 flex flex-nowrap sm:flex-wrap overflow-x-auto items-center gap-0.5 bg-black/[0.03] shrink-0">
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleBold().run()}
              className={toolbarBtn(editor.isActive("bold"))}
              title={t("Negrito (Ctrl+B)", "Bold (Ctrl+B)")}
            >
              <Bold className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleItalic().run()}
              className={toolbarBtn(editor.isActive("italic"))}
              title={t("Itálico (Ctrl+I)", "Italic (Ctrl+I)")}
            >
              <Italic className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleUnderline().run()}
              className={toolbarBtn(editor.isActive("underline"))}
              title={t("Sublinhado (Ctrl+U)", "Underline (Ctrl+U)")}
            >
              <UnderlineIcon className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleStrike().run()}
              className={toolbarBtn(editor.isActive("strike"))}
              title={t("Riscado", "Strikethrough")}
            >
              <Strikethrough className="w-3.5 h-3.5" />
            </button>
            <span className="w-px h-4 bg-current opacity-15 mx-1" />
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleHeading({ level: 2 }).run()}
              className={toolbarBtn(editor.isActive("heading", { level: 2 }))}
              title={t("Subtítulo", "Subheading")}
            >
              <Heading2 className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleBulletList().run()}
              className={toolbarBtn(editor.isActive("bulletList"))}
              title={t("Lista com marcadores", "Bulleted list")}
            >
              <List className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleOrderedList().run()}
              className={toolbarBtn(editor.isActive("orderedList"))}
              title={t("Lista numerada", "Numbered list")}
            >
              <ListOrdered className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleTaskList().run()}
              className={toolbarBtn(editor.isActive("taskList"))}
              title={t("Checklist interativa", "Interactive checklist")}
            >
              <CheckSquare className="w-3.5 h-3.5" />
            </button>
            <span className="w-px h-4 bg-current opacity-15 mx-1" />
            <button
              type="button"
              onClick={() => editor.chain().focus().toggleCode().run()}
              className={toolbarBtn(editor.isActive("code"))}
              title={t("Código inline", "Inline code")}
            >
              <Code className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={handleInsertLink}
              className={toolbarBtn(editor.isActive("link"))}
              title={t("Inserir link", "Insert link")}
            >
              <Link2 className="w-3.5 h-3.5" />
            </button>
            <span className="w-px h-4 bg-current opacity-15 mx-1" />
            <button
              type="button"
              onClick={() => imageInputRef.current?.click()}
              className={toolbarBtn(false)}
              title={t("Adicionar imagem (ou cole com Ctrl+V)", "Add image (or paste with Ctrl+V)")}
            >
              <ImagePlus className="w-3.5 h-3.5" />
            </button>
            {isMobile && (
              <button
                type="button"
                onClick={() => cameraInputRef.current?.click()}
                className={toolbarBtn(false)}
                title={t("Tirar foto", "Take a photo")}
              >
                <Camera className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              onClick={() => setHandwriting(true)}
              className={toolbarBtn(false)}
              title={t("Escrever à mão", "Write by hand")}
            >
              <PenLine className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              className={toolbarBtn(false)}
              title={t("Anexar arquivo", "Attach file")}
            >
              <Paperclip className="w-3.5 h-3.5" />
            </button>

            <input
              ref={imageInputRef}
              type="file"
              accept="image/*"
              multiple
              className="hidden"
              onChange={(e) => e.target.files && void handleFilesAdded(e.target.files)}
            />
            {isMobile && (
              <input
                ref={cameraInputRef}
                type="file"
                accept="image/*"
                capture="environment"
                className="hidden"
                onChange={(e) => e.target.files && void handleFilesAdded(e.target.files)}
              />
            )}
            <input
              ref={fileInputRef}
              type="file"
              multiple
              className="hidden"
              onChange={(e) => e.target.files && void handleFilesAdded(e.target.files)}
            />
          </div>
        )}

        {handwriting && !readOnly && (
          <HandwritingPad
            onDone={async (file) => {
              const ok = await handleFilesAdded([file]);
              if (ok) setHandwriting(false);
              return ok;
            }}
            onCancel={() => setHandwriting(false)}
          />
        )}

        {editor && linkDraft !== null && (
          <form
            data-link-field
            onSubmit={(e) => {
              e.preventDefault();
              applyLink(linkDraft);
            }}
            className="flex flex-wrap items-center gap-2 px-5 py-2 border-b border-black/10 text-xs"
          >
            <input
              type="url"
              autoFocus
              value={linkDraft}
              onChange={(e) => setLinkDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setLinkDraft(null);
              }}
              placeholder="https://..."
              aria-label={t("Endereço do link", "Link address")}
              className="flex-1 min-w-[12rem] px-2 py-1.5 rounded border border-black/20 bg-white/80 text-[#292524]"
            />
            <button type="submit" className="px-2.5 py-1.5 rounded bg-black/10 hover:bg-black/20 font-semibold">
              {linkDraft.trim() === "" ? t("Tirar link", "Remove link") : t("Aplicar", "Apply")}
            </button>
            <button
              type="button"
              onClick={() => setLinkDraft(null)}
              className="px-2.5 py-1.5 rounded hover:bg-black/10"
            >
              {t("Cancelar", "Cancel")}
            </button>
          </form>
        )}

        {/* Scrollable editor body + encrypted attachments gallery */}
        <div className="flex-1 overflow-y-auto px-5 py-3 space-y-4 note-typography">
          <div className="tiptap-editor">
            <EditorContent editor={editor} />
          </div>

          {uploading && (
            <div className="text-xs opacity-75 italic">
              {encrypted
                ? t("Criptografando e salvando anexo...", "Encrypting and saving attachment...")
                : t("Salvando anexo...", "Saving attachment...")}
            </div>
          )}

          {/* Encrypted Images Grid */}
          {attachments.some((a) => a.isImage) && (
            <div className="space-y-2 pt-2 border-t border-black/10">
              <div className="text-[11px] font-semibold uppercase tracking-wide opacity-65">
                {t("Imagens", "Images")} ({attachments.filter((a) => a.isImage).length})
              </div>
              <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
                {attachments
                  .filter((a) => a.isImage)
                  .map((att) => (
                    <div
                      key={att.id}
                      className="group relative rounded-lg overflow-hidden border border-black/15 bg-black/5"
                    >
                      {imageUrls[att.hash] ? (
                        <img
                          src={imageUrls[att.hash]}
                          alt={att.filename}
                          className="w-full h-32 object-cover"
                        />
                      ) : (
                        <div className="w-full h-32 flex items-center justify-center text-center px-2 text-xs opacity-60">
                          {imageFailed[att.hash]
                            ? t("Não foi possível abrir esta imagem", "Could not open this image")
                            : t("Decifrando...", "Decrypting...")}
                        </div>
                      )}
                      <div className="absolute inset-x-0 bottom-0 bg-black/60 text-white px-2 py-1 flex items-center justify-between text-[10px] opacity-0 group-hover:opacity-100 transition">
                        <span className="truncate">{att.filename}</span>
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            onClick={() => void handleDownloadAttachment(att)}
                            title={t("Baixar", "Download")}
                            className="p-0.5 hover:text-amber-300"
                          >
                            <Download className="w-3 h-3" />
                          </button>
                          {!readOnly && (
                            <button
                              onClick={() => void handleRemoveAttachment(att.id)}
                              title={t("Remover", "Remove")}
                              className="p-0.5 hover:text-rose-300"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          )}
                        </div>
                      </div>
                    </div>
                  ))}
              </div>
            </div>
          )}

          {/* Non-image File Attachments */}
          {attachments.some((a) => !a.isImage) && (
            <div className="space-y-1.5 pt-2 border-t border-black/10">
              <div className="text-[11px] font-semibold uppercase tracking-wide opacity-65">
                {t("Anexos", "Attachments")} ({attachments.filter((a) => !a.isImage).length})
              </div>
              <div className="flex flex-wrap gap-2">
                {attachments
                  .filter((a) => !a.isImage)
                  .map((att) => (
                    <div
                      key={att.id}
                      className="inline-flex items-center gap-2 px-2.5 py-1.5 rounded-lg bg-black/10 text-xs"
                    >
                      <Paperclip className="w-3.5 h-3.5 shrink-0" />
                      <span className="font-medium max-w-[180px] truncate">{att.filename}</span>
                      <span className="text-[10px] opacity-70">{formatBytes(att.size)}</span>
                      <button
                        onClick={() => void handleDownloadAttachment(att)}
                        title={t("Baixar arquivo", "Download file")}
                        className="p-0.5 rounded hover:bg-black/15"
                      >
                        <Download className="w-3.5 h-3.5" />
                      </button>
                      {!readOnly && (
                        <button
                          onClick={() => void handleRemoveAttachment(att.id)}
                          title={t("Remover anexo", "Remove attachment")}
                          className="p-0.5 rounded hover:bg-black/15"
                        >
                          <X className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  ))}
              </div>
            </div>
          )}
        </div>

        {saveError && (
          <div
            role="alert"
            className="px-5 py-2 border-t border-rose-300 bg-rose-50 text-xs text-rose-900 flex flex-wrap items-center gap-2 shrink-0"
          >
            <span className="flex-1 min-w-[12rem] select-text">
              {t(
                `Não foi possível salvar esta nota: ${saveError}`,
                `Could not save this note: ${saveError}`
              )}{" "}
              {t(
                "O que você escreveu continua aqui: copie-o antes de fechar, se precisar.",
                "What you wrote is still here: copy it before closing, if you need it."
              )}
            </span>
            <button
              onClick={onClose}
              className="px-2.5 py-1 rounded-md bg-rose-200 hover:bg-rose-300 font-semibold"
            >
              {t("Fechar sem salvar", "Close without saving")}
            </button>
          </div>
        )}

        {/* Footer: Tags + Color Palette + Status */}
        <div className="px-5 py-3 border-t border-black/10 bg-black/[0.03] space-y-2.5">
          {/* Tags row */}
          <div className="flex flex-wrap items-center gap-1.5">
            {tags.map((tag) => (
              <span
                key={tag}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-black/10 text-xs font-medium"
              >
                #{tag}
                {!readOnly && (
                  <button
                    onClick={() => handleRemoveTag(tag)}
                    className="hover:text-rose-600"
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </span>
            ))}
            <div className={readOnly ? "hidden" : "inline-flex items-center gap-1"}>
              <input
                type="text"
                value={tagInput}
                onChange={(e) => setTagInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    handleAddTag();
                  }
                }}
                placeholder="+ tag"
                className="w-24 px-2 py-0.5 rounded bg-black/5 text-xs focus:outline-none focus:bg-black/10 placeholder:opacity-55"
              />
              {tagInput.trim() && (
                <button
                  onClick={handleAddTag}
                  className="p-0.5 rounded bg-black/15 hover:bg-black/25"
                >
                  <Plus className="w-3 h-3" />
                </button>
              )}
            </div>
          </div>

          {/* Colors & Save indicator */}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className={readOnly ? "hidden" : "flex flex-wrap items-center gap-1.5"}>
              {NOTE_COLORS.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  title={colorLabel(c.id, c.label)}
                  onClick={() => {
                    draftRef.current.colorId = c.id;
                    setColorId(c.id);
                    void persistNow({ color: c.id });
                  }}
                  style={{ backgroundColor: c.swatch }}
                  className={`w-5 h-5 rounded-full border transition ${
                    colorId === c.id
                      ? "ring-2 ring-offset-1 ring-current scale-110 border-black/40"
                      : "border-black/20 hover:scale-105"
                  }`}
                />
              ))}
              {customColors.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  title={`${c.label} (${c.hex})`}
                  onClick={() => {
                    draftRef.current.colorId = c.id;
                    setColorId(c.id);
                    void persistNow({ color: c.id });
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

            <div className="flex items-center gap-3 text-[11px] opacity-75 ml-auto">
              <span>
                {readOnly
                  ? t(
                      "Só para leitura: este cofre não aceita alterações",
                      "Read-only: this vault takes no changes"
                    )
                  : saveError
                  ? t("Não salvo", "Not saved")
                  : saveState === "saving"
                  ? t("Salvando...", "Saving...")
                  : saveState === "dirty"
                  ? t("Alterações pendentes...", "Unsaved changes...")
                  : encrypted
                  ? t("🔒 Salvo cifrado", "🔒 Saved encrypted")
                  : t("Salvo no cofre", "Saved in vault")}
              </span>
              <button
                onClick={() => void handleClose()}
                className="px-3 py-1 rounded-md bg-black/15 hover:bg-black/25 font-semibold text-xs opacity-100"
              >
                {readOnly ? t("Fechar", "Close") : t("Concluir", "Done")}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
