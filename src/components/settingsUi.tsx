import React, { useEffect, useRef, useState } from "react";
import { MessageText } from "./CloudMessages";

/** Looks shared by the Settings tabs. */
export const SECTION_TITLE =
  "flex items-center gap-1.5 text-xs font-bold uppercase tracking-wide text-[#57534e]";
export const PLAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-white hover:bg-stone-50 text-[#292524] border border-[#d6cfc2] text-xs font-semibold inline-flex items-center gap-1.5 disabled:opacity-45";
export const MAIN_BUTTON =
  "px-3 py-1.5 rounded-lg bg-[#eab308] hover:bg-[#ca8a04] text-[#422006] text-xs font-bold inline-flex items-center gap-1.5 disabled:opacity-45";
export const DANGER_LINK =
  "py-1 px-2.5 rounded-md border border-rose-200 text-rose-700 hover:bg-rose-50 text-[11px] font-semibold inline-flex items-center gap-1 disabled:opacity-45";
export const DARK_BUTTON =
  "py-1.5 px-2.5 rounded-md bg-[#422006] hover:bg-[#291403] text-[#fef08a] text-[11px] font-bold disabled:opacity-45";
export const CARD = "p-3.5 rounded-lg bg-white border border-[#d6cfc2] space-y-2.5 text-xs";
/** A block that starts closed, for what is rarely needed. */
export const DETAILS = "rounded-lg bg-white border border-[#d6cfc2] text-xs";
export const DETAILS_SUMMARY =
  "cursor-pointer px-3.5 py-2.5 font-bold text-[#292524] select-none";

export type Feedback = { kind: "ok" | "err"; text: string };

/** Success or error of the last action, brought into view when it changes. */
export const FeedbackBox: React.FC<{ feedback: Feedback | null }> = ({ feedback }) => {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (feedback) ref.current?.scrollIntoView?.({ block: "nearest" });
  }, [feedback]);
  if (!feedback) return null;
  return (
    <div
      ref={ref}
      role={feedback.kind === "err" ? "alert" : "status"}
      className={`p-3 rounded-lg text-xs border ${
        feedback.kind === "ok"
          ? "bg-emerald-50 border-emerald-200 text-emerald-900"
          : "bg-rose-50 border-rose-200 text-rose-800"
      }`}
    >
      <MessageText text={feedback.text} />
    </div>
  );
};

/** One action at a time, with its outcome shown in a FeedbackBox. */
export function useActionRunner() {
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<Feedback | null>(null);

  /** `task` returns the message to show when it works, or null to show nothing. */
  const run = async (name: string, task: () => Promise<string | null>) => {
    setFeedback(null);
    setBusyAction(name);
    try {
      const text = await task();
      if (text) setFeedback({ kind: "ok", text });
    } catch (err) {
      setFeedback({ kind: "err", text: String(err) });
    } finally {
      setBusyAction(null);
    }
  };

  return { busy: busyAction !== null, busyAction, feedback, setFeedback, run };
}
