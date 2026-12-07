import { useEffect, useRef } from "react";

/**
 * Android's Back button on the phone. MainActivity.kt asks the page first: each open window,
 * menu, drawer or screen registers here, and Back closes the topmost one. With none open, or
 * on a page that does not answer, Android does what it always does (leaves the app).
 *
 * The page's history is not used: the WebView skips history entries added without a tap, so
 * Back could jump over a window that must stay open. Off on the desktop.
 */

/** Returns `false` to stay open; anything else means it is closing. */
type BackHandler = () => boolean | void;

interface Entry {
  onBack: BackHandler;
}

declare global {
  interface Window {
    /** Called by MainActivity.kt on Android's Back: `true` when the page handled it. */
    __anoteBack?: () => boolean;
  }
}

const stack: Entry[] = [];
let enabled = false;

const remove = (entry: Entry) => {
  const at = stack.lastIndexOf(entry);
  if (at >= 0) stack.splice(at, 1);
};

/** Android's Back: closes the topmost window. `false` when there is none. */
export function handleAndroidBack(): boolean {
  const top = stack[stack.length - 1];
  if (!top) return false;
  if (top.onBack() !== false) {
    // Closing: a second quick Back goes to the window below, not to this one again
    remove(top);
  }
  return true;
}

/** Turned on once the app knows it runs on a phone. */
export function setAndroidBackEnabled(on: boolean) {
  enabled = on;
  if (typeof window !== "undefined") {
    window.__anoteBack = on ? handleAndroidBack : undefined;
  }
}

/**
 * While `open`, Android's Back calls `onBack` instead of leaving the app. `onBack` closes the
 * window, as its X or Cancel would, or returns `false` to keep it open.
 */
export function useAndroidBack(open: boolean, onBack: BackHandler) {
  const handler = useRef(onBack);
  handler.current = onBack;

  useEffect(() => {
    if (!open || !enabled) return;
    const entry: Entry = { onBack: () => handler.current() };
    stack.push(entry);
    return () => remove(entry);
  }, [open]);
}

/** For the tests: forgets every window. */
export function resetAndroidBackForTests() {
  stack.length = 0;
}
