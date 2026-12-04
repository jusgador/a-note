import React, { useEffect, useRef } from "react";
import { splitError } from "../cloud";
import { useI18n } from "../i18n";

/** A message for the user, with the technical detail (if it has one) collapsed. */
export const MessageText: React.FC<{ text: string }> = ({ text }) => {
  const { t } = useI18n();
  const { message, detail } = splitError(text);
  return (
    <div className="min-w-0">
      <p>{message}</p>
      {detail && (
        <details className="mt-1 text-[11px] opacity-80">
          <summary className="cursor-pointer">{t("Detalhe técnico", "Technical detail")}</summary>
          <pre className="mt-1 whitespace-pre-wrap break-all font-mono text-[10px]">{detail}</pre>
        </details>
      )}
    </div>
  );
};

interface ConfirmBoxProps {
  title: string;
  confirmLabel: string;
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  children: React.ReactNode;
}

export const ConfirmBox: React.FC<ConfirmBoxProps> = ({
  title,
  confirmLabel,
  busy,
  onConfirm,
  onCancel,
  children,
}) => {
  const { t } = useI18n();
  const boxRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    boxRef.current?.scrollIntoView?.({ block: "nearest" });
  }, []);
  return (
    <div
      ref={boxRef}
      role="alertdialog"
      aria-label={title}
      className="p-3.5 rounded-lg bg-amber-50 border border-amber-500 space-y-2.5 text-xs text-[#422006]"
    >
      <p className="font-bold">{title}</p>
      <div className="space-y-1.5 leading-relaxed">{children}</div>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          disabled={busy}
          onClick={onConfirm}
          className="px-3 py-1.5 rounded-md bg-[#422006] hover:bg-[#291403] text-[#fef08a] font-bold disabled:opacity-45"
        >
          {busy ? t("Aguarde...", "Please wait...") : confirmLabel}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={onCancel}
          className="px-3 py-1.5 rounded-md bg-white border border-[#d6cfc2] hover:bg-stone-50 font-semibold disabled:opacity-45"
        >
          {t("Cancelar", "Cancel")}
        </button>
      </div>
    </div>
  );
};
