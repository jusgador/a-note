import React, { useEffect, useState } from "react";
import {
  Archive,
  Paperclip,
  PictureInPicture2,
  Pin,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { getBlobDataUrl } from "../api";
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
  onOpen: (note: Note) => void;
  onDetachSticky: (note: Note) => void;
  onTogglePin: (note: Note) => void;
  onToggleArchive: (note: Note) => void;
  onMoveToTrash: (note: Note) => void;
  onRestore: (note: Note) => void;
  onDeletePermanent: (note: Note) => void;
  onContextMenu?: (e: React.MouseEvent, note: Note) => void;
}

export const NoteCard: React.FC<NoteCardProps> = ({
  vaultId,
  note,
  theme,
  customColors,
  index,
  inTrash,
  isFloatingOpen,
  onOpen,
  onDetachSticky,
  onTogglePin,
  onToggleArchive,
  onMoveToTrash,
  onRestore,
  onDeletePermanent,
  onContextMenu,
}) => {
  const appearance = resolveNoteAppearance(note.color, customColors, theme, "card");
  const [thumbUrl, setThumbUrl] = useState<string | null>(null);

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

  return (
    <div
      onClick={() => onOpen(note)}
      onContextMenu={(e) => {
        if (!onContextMenu) return;
        e.preventDefault();
        e.stopPropagation();
        onContextMenu(e, note);
      }}
      style={appearance.cardStyle}
      className={`group relative border cursor-pointer transition-all duration-150 hover:-translate-y-0.5 hover:rotate-0 flex flex-col overflow-hidden ${appearance.cardClass} ${shapeClass} ${rotationClass}`}
    >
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
            className="w-full h-36 object-cover"
          />
        </div>
      )}

      <div className="p-3.5 space-y-2 flex-1 note-typography">
        <div className="flex items-start justify-between gap-2">
          {note.title ? (
            <h3 className="font-bold text-[1.02em] leading-snug break-words">{note.title}</h3>
          ) : (
            <span className="text-xs italic opacity-50">Sem título</span>
          )}
          <div className="flex items-center gap-1 shrink-0">
            {isFloatingOpen && !inTrash && (
              <span
                title="Aberto como Post-it flutuante"
                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full text-[9px] font-bold bg-black/15"
              >
                <PictureInPicture2 className="w-2.5 h-2.5" />
                Flutuante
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
            dangerouslySetInnerHTML={{ __html: note.contentHtml }}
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
                  ? "1 imagem"
                  : `${note.attachments.length} anexo(s)`}
              </span>
            )}
          </div>
        )}
      </div>

      {/* Hover quick action bar */}
      <div
        onClick={(e) => e.stopPropagation()}
        className={`px-2.5 py-1.5 flex items-center justify-between border-t opacity-0 group-hover:opacity-100 transition-opacity ${
          theme === "modern" ? "border-white/10 bg-black/20" : "border-black/10 bg-black/[0.03]"
        }`}
      >
        <span className="text-[10px] opacity-65">
          {new Date(note.updatedAt).toLocaleDateString("pt-BR", {
            day: "2-digit",
            month: "short",
          })}
        </span>
        <div className="flex items-center gap-1">
          {inTrash ? (
            <>
              <button
                onClick={() => onRestore(note)}
                title="Restaurar nota"
                className="p-1 rounded hover:bg-black/10"
              >
                <RotateCcw className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onDeletePermanent(note)}
                title="Excluir permanentemente"
                className="p-1 rounded hover:bg-rose-500/25 text-rose-700"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </>
          ) : (
            <>
              <button
                onClick={() => onDetachSticky(note)}
                title={
                  isFloatingOpen
                    ? "Focar janela Post-it flutuante"
                    : "Destacar em janela Post-it flutuante"
                }
                className={`p-1 rounded hover:bg-black/10 ${isFloatingOpen ? "bg-black/15" : ""}`}
              >
                <PictureInPicture2 className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onTogglePin(note)}
                title={note.pinned ? "Desafixar" : "Fixar no topo"}
                className={`p-1 rounded hover:bg-black/10 ${note.pinned ? "bg-black/10" : ""}`}
              >
                <Pin className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onToggleArchive(note)}
                title={note.archived ? "Desarquivar" : "Arquivar"}
                className="p-1 rounded hover:bg-black/10"
              >
                <Archive className="w-3.5 h-3.5" />
              </button>
              <button
                onClick={() => onMoveToTrash(note)}
                title="Mover para lixeira"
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
