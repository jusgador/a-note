import React, { useEffect, useMemo, useState } from "react";
import {
  Archive,
  Paperclip,
  PictureInPicture2,
  Pin,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { getBlobDataUrl } from "../api";
import { useI18n } from "../i18n";
import { sanitizeNoteHtml } from "../sanitize";
import {
  resolveNoteAppearance,
  type CustomColor,
  type Note,
  type ThemePreset,
} from "../types";

interface NoteCardProps {
  vaultId: string;
  note: Note;
  theme: ThemePreset;
  customColors: CustomColor[];
  index: number;
  inTrash: boolean;
  isFloatingOpen: boolean;
  isMobile?: boolean;
  isDragSource?: boolean;
  isOverlay?: boolean;
  /** The vault takes no changes (it was replaced by a new one): the card only opens the note. */
  readOnly?: boolean;
  overlayActionBadge?: {
    label: string;
    tone: "trash" | "archive" | "restore";
  } | null;
  onOpen: (note: Note) => void;
  onDetachSticky: (note: Note) => void;
  onTogglePin: (note: Note) => void;
  onToggleArchive: (note: Note) => void;
  onMoveToTrash: (note: Note) => void;
  onRestore: (note: Note) => void;
  onDeletePermanent: (note: Note) => void;
  onContextMenu?: (e: React.MouseEvent, note: Note) => void;
  onDragPointerDown?: (e: React.PointerEvent<HTMLDivElement>, note: Note) => void;
}

export const NoteCard: React.FC<NoteCardProps> = ({
  vaultId,
  note,
  theme,
  customColors,
  index,
  inTrash,
  isFloatingOpen,
  isMobile = false,
  isDragSource = false,
  isOverlay = false,
  readOnly = false,
  overlayActionBadge = null,
  onOpen,
  onDetachSticky,
  onTogglePin,
  onToggleArchive,
  onMoveToTrash,
  onRestore,
  onDeletePermanent,
  onContextMenu,
  onDragPointerDown,
}) => {
  const { t, locale } = useI18n();
  const appearance = resolveNoteAppearance(note.color, customColors, theme, "card");
  const [thumbUrl, setThumbUrl] = useState<string | null>(null);

  const previewHtml = useMemo(() => sanitizeNoteHtml(note.contentHtml), [note.contentHtml]);

  const firstImage = note.attachments.find((a) => a.isImage);
  const otherAttachmentsCount = note.attachments.length - (firstImage ? 1 : 0);

  useEffect(() => {
    let cancelled = false;
    if (!firstImage) {
      setThumbUrl(null);
      return;
    }
    getBlobDataUrl(vaultId, firstImage.hash, firstImage.mimeType)
      .then((url) => {
        if (!cancelled) setThumbUrl(url);
      })
      .catch(() => {
        if (!cancelled) setThumbUrl(null);
      });
    return () => {
      cancelled = true;
    };
  }, [vaultId, firstImage?.hash, firstImage?.mimeType]);

  // Subtle organic rotation only in Classic Post-it mode
  const rotationClass =
    theme === "classic"
      ? index % 3 === 0
        ? "-rotate-[0.45deg]"
        : index % 3 === 1
        ? "rotate-[0.4deg]"
        : "-rotate-[0.2deg]"
      : "";

  const shapeClass =
    theme === "classic"
      ? "postit-fold rounded-sm shadow-postit hover:shadow-postit-hover"
      : theme === "minimal"
      ? "rounded-xl shadow-sm hover:shadow-md"
      : "rounded-xl shadow-lg hover:bg-white/[0.13]";

  const placeholderBorderClass =
    theme === "modern"
      ? "border-cyan-400/50 bg-cyan-500/10"
      : theme === "minimal"
      ? "border-slate-400/70 bg-slate-200/50"
      : "border-amber-600/45 bg-amber-900/[0.06]";

  const badgeToneClass =
    overlayActionBadge?.tone === "trash"
      ? "bg-rose-600 text-white border-rose-400/60"
      : overlayActionBadge?.tone === "archive"
      ? "bg-amber-600 text-white border-amber-300/60"
      : "bg-emerald-600 text-white border-emerald-300/60";

  if (isDragSource && !isOverlay) {
    return (
      <div
        data-note-card-id={note.id}
        data-note-pinned={note.pinned ? "true" : "false"}
        className={`relative border-2 border-dashed rounded-lg select-none transition-all duration-150 overflow-hidden ${placeholderBorderClass}`}
      >
        {/* Invisible mirror to preserve exact card height in the grid */}
        <div className="invisible pointer-events-none flex flex-col">
          {theme === "classic" && <div className="h-2 w-full" />}
          {thumbUrl && <div className="w-full h-36" />}
          <div className="p-3.5 space-y-2 flex-1 note-typography">
            <div className="flex items-start justify-between gap-2">
              {note.title ? (
                <h3 className="font-bold text-[1.02em] leading-snug break-words">{note.title}</h3>
              ) : (
                <span className="text-xs italic">{t("Sem título", "Untitled")}</span>
              )}
            </div>
            {note.contentHtml && (
              <div
                className="note-preview text-[0.92em] leading-relaxed max-h-44 overflow-hidden break-words"
                dangerouslySetInnerHTML={{ __html: previewHtml }}
              />
            )}
            {(note.tags.length > 0 || note.attachments.length > 0) && (
              <div className="flex flex-wrap items-center gap-1 pt-1">
                {note.tags.map((tag) => (
                  <span key={tag} className="text-[11px] px-1.5 py-0.5 rounded font-medium">
                    #{tag}
                  </span>
                ))}
                {note.attachments.length > 0 && (
                  <span className="inline-flex items-center gap-1 text-[11px] px-1.5 py-0.5 rounded">
                    {t("1 anexo", "1 attachment")}
                  </span>
                )}
              </div>
            )}
          </div>
          <div className="px-2.5 py-1.5 h-[30px]" />
        </div>
      </div>
    );
  }

  return (
    <div
      data-note-card-id={isOverlay ? undefined : note.id}
      data-note-pinned={isOverlay ? undefined : note.pinned ? "true" : "false"}
      onPointerDown={
        !isOverlay && onDragPointerDown ? (e) => onDragPointerDown(e, note) : undefined
      }
      onClick={isOverlay ? undefined : () => onOpen(note)}
      onContextMenu={(e) => {
        if (isOverlay || !onContextMenu) return;
        e.preventDefault();
        e.stopPropagation();
        onContextMenu(e, note);
      }}
      style={appearance.cardStyle}
      className={`group relative border select-none [-webkit-touch-callout:none] flex flex-col overflow-hidden ${appearance.cardClass} ${
        isOverlay
          ? `${
              theme === "classic" ? "postit-fold rounded-sm" : "rounded-xl"
            } note-drag-overlay pointer-events-none ring-2 ring-black/15`
          : `${readOnly ? "cursor-pointer" : "cursor-grab active:cursor-grabbing"} transition-all duration-150 hover:-translate-y-0.5 hover:rotate-0 ${shapeClass} ${rotationClass}`
      }`}
    >
      {/* Floating action indicator when dragging over a sidebar target */}
      {isOverlay && overlayActionBadge && (
        <div
          className={`absolute top-2 right-2 z-20 px-2.5 py-1 rounded-full text-[11px] font-bold border shadow-md flex items-center gap-1.5 ${badgeToneClass}`}
        >
          {overlayActionBadge.tone === "trash" ? (
            <Trash2 className="w-3 h-3" />
          ) : overlayActionBadge.tone === "archive" ? (
            <Archive className="w-3 h-3" />
          ) : (
            <RotateCcw className="w-3 h-3" />
          )}
          <span>{overlayActionBadge.label}</span>
        </div>
      )}

      {/* Classic top adhesive tape strip */}
      {theme === "classic" && (
        <div
          style={appearance.headerStyle}
          className={`h-2 w-full ${appearance.headerClass} border-b border-black/5`}
        />
      )}

      {/* First encrypted image thumbnail if present */}
      {thumbUrl && (
        <div className="w-full max-h-40 overflow-hidden border-b border-black/10 bg-black/5">
          <img
            src={thumbUrl}
            alt={firstImage?.filename}
            draggable={false}
            className="w-full h-36 object-cover pointer-events-none"
          />
        </div>
      )}

      <div className="p-3.5 space-y-2 flex-1 note-typography">
        <div className="flex items-start justify-between gap-2">
          {note.title ? (
            <h3 className="font-bold text-[1.02em] leading-snug break-words">{note.title}</h3>
          ) : (
            <span className="text-xs italic opacity-50">{t("Sem título", "Untitled")}</span>
          )}
          <div className="flex items-center gap-1 shrink-0">
            {isFloatingOpen && !inTrash && (
              <span
                title={t("Aberto como Post-it flutuante", "Open as floating sticky note")}
                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full text-[9px] font-bold bg-black/15"
              >
                <PictureInPicture2 className="w-2.5 h-2.5" />
                {t("Flutuante", "Floating")}
              </span>
            )}
            {note.pinned && !inTrash && (
              <Pin className="w-3.5 h-3.5 shrink-0 fill-current opacity-80" />
            )}
          </div>
        </div>

        {/* Formatted preview */}
        {note.contentHtml && (
          <div
            className="note-preview text-[0.92em] leading-relaxed opacity-90 max-h-44 overflow-hidden break-words pointer-events-none"
            dangerouslySetInnerHTML={{ __html: previewHtml }}
          />
        )}

        {/* Tags & attachments */}
        {(note.tags.length > 0 || note.attachments.length > 0) && (
          <div className="flex flex-wrap items-center gap-1 pt-1">
            {note.tags.map((tag) => (
              <span
                key={tag}
                className={`text-[11px] px-1.5 py-0.5 rounded font-medium ${
                  theme === "modern"
                    ? "bg-white/10 text-slate-200"
                    : "bg-black/10 text-current"
                }`}
              >
                #{tag}
              </span>
            ))}
            {note.attachments.length > 0 && (
              <span
                className={`inline-flex items-center gap-1 text-[11px] px-1.5 py-0.5 rounded ${
                  theme === "modern"
                    ? "bg-cyan-500/20 text-cyan-200"
                    : "bg-black/10 text-current"
                }`}
              >
                <Paperclip className="w-3 h-3" />
                {firstImage && otherAttachmentsCount === 0
                  ? t("1 imagem", "1 image")
                  : t(
                      `${note.attachments.length} anexo(s)`,
                      `${note.attachments.length} attachment(s)`
                    )}
              </span>
            )}
          </div>
        )}
      </div>

      {/* Hover quick action bar (always visible on touch/mobile) */}
      <div
        onClick={(e) => e.stopPropagation()}
        className={`px-2.5 py-1.5 flex items-center justify-between border-t transition-opacity ${
          isMobile ? "opacity-100" : "opacity-100 md:opacity-0 md:group-hover:opacity-100"
        } ${
          theme === "modern" ? "border-white/10 bg-black/20" : "border-black/10 bg-black/[0.03]"
        }`}
      >
        <span className="text-[10px] opacity-65">
          {new Date(note.updatedAt).toLocaleDateString(locale, {
            day: "2-digit",
            month: "short",
          })}
        </span>
        <div data-no-drag="true" className="flex items-center gap-1">
          {readOnly ? null : inTrash ? (
            <>
              <button
                onClick={() => onRestore(note)}
                title={t("Restaurar nota", "Restore note")}
                className="p-1 rounded hover:bg-black/10"
              >
                <RotateCcw className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onDeletePermanent(note)}
                title={t("Excluir permanentemente", "Delete permanently")}
                className="p-1 rounded hover:bg-rose-500/25 text-rose-700"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </>
          ) : (
            <>
              {!isMobile && (
                <button
                  onClick={() => onDetachSticky(note)}
                  title={
                    isFloatingOpen
                      ? t("Focar janela Post-it flutuante", "Focus floating sticky note")
                      : t("Destacar em janela Post-it flutuante", "Pop out as floating sticky note")
                  }
                  className={`p-1 rounded hover:bg-black/10 ${isFloatingOpen ? "bg-black/15" : ""}`}
                >
                  <PictureInPicture2 className="w-3.5 h-3.5" />
                </button>
              )}
              <button
                onClick={() => onTogglePin(note)}
                title={note.pinned ? t("Desafixar", "Unpin") : t("Fixar no topo", "Pin to top")}
                className={`p-1 rounded hover:bg-black/10 ${note.pinned ? "bg-black/10" : ""}`}
              >
                <Pin className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onToggleArchive(note)}
                title={note.archived ? t("Desarquivar", "Unarchive") : t("Arquivar", "Archive")}
                className="p-1 rounded hover:bg-black/10"
              >
                <Archive className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onMoveToTrash(note)}
                title={t("Mover para lixeira", "Move to trash")}
                className="p-1 rounded hover:bg-black/10"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
};
