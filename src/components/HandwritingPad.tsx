import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { message } from "@tauri-apps/plugin-dialog";
import { Check, Eraser, Trash2, Undo2, X } from "lucide-react";
import { useAndroidBack } from "../androidBack";
import { api } from "../api";
import { confirmDialog } from "../dialogs";
import {
  INK_COLORS,
  drawSegment,
  drawStroke,
  drawStrokeEnd,
  drawsWith,
  erasesWith,
  exportPng,
  handwritingFileName,
  hasInk,
  inkWidth,
  notePenSeen,
  penWasSeen,
  type Stroke,
} from "../handwriting";
import { useI18n } from "../i18n";

interface HandwritingPadProps {
  /** Saves the page as an image of the note. `true` once saved: the sheet then closes. */
  onDone: (file: File) => Promise<boolean>;
  /** Closes the sheet without saving. */
  onCancel: () => void;
}

/**
 * A white sheet over the whole screen for writing by hand with a pen (the S Pen), a finger or a
 * mouse. "Done" saves the page as a picture of the note; Android's Back and Esc do the same, so
 * what was written is only dropped by "Discard".
 */
export const HandwritingPad: React.FC<HandwritingPadProps> = ({ onDone, onCancel }) => {
  const { t } = useI18n();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const ctxRef = useRef<CanvasRenderingContext2D | null>(null);
  const strokesRef = useRef<Stroke[]>([]);
  /** Earlier pages, for "Undo": one per stroke or clearing. */
  const historyRef = useRef<Stroke[][]>([]);
  const activeRef = useRef<{ pointerId: number; stroke: Stroke; pointerType: string } | null>(null);
  const busyRef = useRef(false);
  /** Strokes drawn by a finger: dropped if a pen shows up, as the hand resting on the screen. */
  const touchStrokesRef = useRef(new Set<Stroke>());

  const [color, setColor] = useState<string>(INK_COLORS[0]);
  const [eraser, setEraser] = useState(false);
  const [busy, setBusy] = useState(false);
  // Changes after every stroke, so the buttons know whether there is ink and something to undo
  const [, setVersion] = useState(0);
  const bump = () => setVersion((v) => v + 1);

  // While the sheet is open, Android passes the S Pen's side button on as an eraser tip
  useEffect(() => {
    const tell = (open: boolean) =>
      api.setHandwritingSheetOpen(open).catch((err) => console.warn("handwriting sheet:", err));
    void tell(true);
    return () => void tell(false);
  }, []);

  const redraw = useCallback(() => {
    const canvas = canvasRef.current;
    const ctx = ctxRef.current;
    if (!canvas || !ctx) return;
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    ctx.restore();
    for (const s of strokesRef.current) drawStroke(ctx, s);
    const active = activeRef.current;
    if (active) for (let i = 1; i < active.stroke.points.length; i++) drawSegment(ctx, active.stroke, i);
  }, []);

  // The sheet fills the screen; on turning the phone it takes the new size and draws again
  useLayoutEffect(() => {
    const fit = () => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const dpr = Math.min(window.devicePixelRatio || 1, 3);
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      canvas.width = Math.max(1, Math.round(width * dpr));
      canvas.height = Math.max(1, Math.round(height * dpr));
      // `desynchronized` lets the line follow the pen with less delay, where the WebView allows it
      const ctx = canvas.getContext("2d", { desynchronized: true }) as CanvasRenderingContext2D | null;
      ctxRef.current = ctx;
      ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
      redraw();
    };
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, [redraw]);

  const pointAt = (e: PointerEvent, erase: boolean) => {
    const rect = canvasRef.current!.getBoundingClientRect();
    return {
      x: e.clientX - rect.left,
      y: e.clientY - rect.top,
      w: inkWidth(e.pointerType, e.pressure, erase),
    };
  };

  const finishStroke = () => {
    const active = activeRef.current;
    if (!active) return;
    activeRef.current = null;
    if (ctxRef.current) drawStrokeEnd(ctxRef.current, active.stroke);
    historyRef.current.push(strokesRef.current);
    strokesRef.current = [...strokesRef.current, active.stroke];
    bump();
  };

  /**
   * The first time this device shows a pen (hovering or touching): what a finger drew on this
   * sheet was the hand resting on the screen, so it goes away, from the undo steps as well.
   */
  const penArrived = () => {
    if (penWasSeen()) return;
    notePenSeen();
    const byHand = touchStrokesRef.current;
    if (activeRef.current?.pointerType === "touch") activeRef.current = null;
    if (byHand.size === 0) {
      redraw();
      return;
    }
    strokesRef.current = strokesRef.current.filter((s) => !byHand.has(s));
    historyRef.current = historyRef.current.map((page) => page.filter((s) => !byHand.has(s)));
    byHand.clear();
    redraw();
    bump();
  };

  const onPointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (busyRef.current) return;
    const ev = e.nativeEvent;
    if (ev.pointerType === "mouse" && ev.button !== 0) return;
    if (ev.pointerType === "pen") penArrived();
    if (!drawsWith(ev.pointerType, penWasSeen())) return;
    if (activeRef.current) return; // a second finger while one is writing
    e.preventDefault();
    const erase = eraser || erasesWith(ev.pointerType, ev.buttons);
    const stroke: Stroke = { color, erase, points: [pointAt(ev, erase)] };
    activeRef.current = { pointerId: ev.pointerId, stroke, pointerType: ev.pointerType };
    if (ev.pointerType === "touch") touchStrokesRef.current.add(stroke);
    e.currentTarget.setPointerCapture?.(ev.pointerId);
  };

  const onPointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    // The S Pen is seen hovering above the screen before it touches it
    if (e.pointerType === "pen") penArrived();
    const active = activeRef.current;
    if (!active || active.pointerId !== e.pointerId) return;
    e.preventDefault();
    const ev = e.nativeEvent;
    // Between two screen updates the pen sends more points: take them all, for a smooth line
    const events = ev.getCoalescedEvents?.() ?? [];
    for (const p of events.length > 0 ? events : [ev]) {
      active.stroke.points.push(pointAt(p, active.stroke.erase));
      if (ctxRef.current) drawSegment(ctxRef.current, active.stroke, active.stroke.points.length - 1);
    }
  };

  const onPointerEnd = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (activeRef.current?.pointerId !== e.pointerId) return;
    finishStroke();
  };

  const undo = () => {
    const previous = historyRef.current.pop();
    if (!previous) return;
    strokesRef.current = previous;
    redraw();
    bump();
  };

  const clear = () => {
    if (strokesRef.current.length === 0) return;
    historyRef.current.push(strokesRef.current);
    strokesRef.current = [];
    redraw();
    bump();
  };

  /** Saves the page and closes. With nothing written it only closes. */
  const finish = useCallback(async () => {
    if (busyRef.current) return;
    finishStroke();
    if (!hasInk(strokesRef.current)) {
      onCancel();
      return;
    }
    busyRef.current = true;
    setBusy(true);
    try {
      const blob = await exportPng(strokesRef.current);
      if (!blob) throw new Error(t("a imagem ficou vazia", "the image came out empty"));
      const file = new File([blob], handwritingFileName(t("escrita", "handwriting")), {
        type: "image/png",
      });
      if (await onDone(file)) return;
    } catch (err) {
      await message(
        t(`Não foi possível salvar a escrita: ${err}`, `Could not save the handwriting: ${err}`),
        { title: "A Note", kind: "error" }
      );
    }
    // Not saved: the sheet stays open with what was written
    busyRef.current = false;
    setBusy(false);
  }, [onCancel, onDone, t]);

  const discard = async () => {
    if (busyRef.current) return;
    finishStroke();
    if (
      hasInk(strokesRef.current) &&
      !(await confirmDialog(
        t,
        t("Descartar o que foi escrito à mão?", "Discard what was written by hand?"),
        t("Descartar", "Discard")
      ))
    ) {
      return;
    }
    onCancel();
  };

  // Android's Back keeps what was written, as "Done" does. The sheet closes by unmounting.
  useAndroidBack(true, () => {
    void finish();
    return false;
  });

  // Esc as well; and it must not reach the note below, which would close with the sheet open
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      void finish();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [finish]);

  const written = hasInk(strokesRef.current);
  const tool = (active: boolean) =>
    `p-2 rounded-lg transition ${active ? "bg-stone-800 text-white" : "hover:bg-black/10"}`;

  return createPortal(
    <div
      data-handwriting-pad
      role="dialog"
      aria-label={t("Escrever à mão", "Write by hand")}
      onClick={(e) => e.stopPropagation()}
      className="fixed inset-0 z-[60] flex flex-col bg-stone-100 text-stone-900 safe-pt safe-pb"
    >
      <div className="flex items-center gap-1 px-2 py-1.5 border-b border-black/10 shrink-0">
        <button
          type="button"
          onClick={() => void discard()}
          disabled={busy}
          title={t("Descartar", "Discard")}
          className="p-2 rounded-lg hover:bg-black/10"
        >
          <X className="w-5 h-5" />
        </button>
        <span className="w-px h-5 bg-black/15 mx-1" />
        {INK_COLORS.map((c) => (
          <button
            key={c}
            type="button"
            onClick={() => {
              setColor(c);
              setEraser(false);
            }}
            title={t("Cor da tinta", "Ink color")}
            aria-pressed={!eraser && color === c}
            className={`w-7 h-7 rounded-full border-2 mx-0.5 ${
              !eraser && color === c ? "border-stone-800 scale-110" : "border-transparent"
            }`}
            style={{ backgroundColor: c }}
          />
        ))}
        <button
          type="button"
          onClick={() => setEraser((v) => !v)}
          title={t("Borracha (ou segure o botão da caneta ao encostar)", "Eraser (or hold the pen's button as it touches)")}
          aria-pressed={eraser}
          className={tool(eraser)}
        >
          <Eraser className="w-5 h-5" />
        </button>
        <button
          type="button"
          onClick={undo}
          disabled={busy || historyRef.current.length === 0}
          title={t("Desfazer", "Undo")}
          className="p-2 rounded-lg hover:bg-black/10 disabled:opacity-35"
        >
          <Undo2 className="w-5 h-5" />
        </button>
        <button
          type="button"
          onClick={clear}
          disabled={busy || strokesRef.current.length === 0}
          title={t("Limpar a folha", "Clear the sheet")}
          className="p-2 rounded-lg hover:bg-black/10 disabled:opacity-35"
        >
          <Trash2 className="w-5 h-5" />
        </button>
        <button
          type="button"
          onClick={() => void finish()}
          disabled={busy}
          className="ml-auto inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-stone-800 text-white text-sm font-semibold disabled:opacity-60"
        >
          <Check className="w-4 h-4" />
          {busy ? t("Salvando...", "Saving...") : written ? t("Concluir", "Done") : t("Fechar", "Close")}
        </button>
      </div>
      <canvas
        ref={canvasRef}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerEnd}
        onPointerCancel={onPointerEnd}
        onContextMenu={(e) => e.preventDefault()}
        className="flex-1 w-full min-h-0 bg-white touch-none select-none cursor-crosshair"
        style={{ touchAction: "none" }}
      />
    </div>,
    document.body
  );
};
