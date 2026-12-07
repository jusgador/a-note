// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from "vitest";
import {
  handleAndroidBack,
  resetAndroidBackForTests,
  setAndroidBackEnabled,
  useAndroidBack,
} from "./androidBack";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root;
let el: HTMLDivElement;

let app: {
  open: (name: string) => void;
  close: (name: string) => void;
  replace: (closing: string, opening: string) => void;
};

/** Windows that open and close as the app's do; "key" refuses Back, as the Recovery Key does. */
function Windows() {
  const [open, setOpen] = useState<string[]>([]);
  app = {
    open: (name) => setOpen((o) => [...o, name]),
    close: (name) => setOpen((o) => o.filter((n) => n !== name)),
    replace: (closing, opening) => setOpen((o) => [...o.filter((n) => n !== closing), opening]),
  };
  return (
    <>
      {["drawer", "editor", "settings", "key"].map((name) => (
        <Win key={name} name={name} open={open.includes(name)} onClose={() => app.close(name)} />
      ))}
      <span id="open">{open.join(",")}</span>
    </>
  );
}

function Win({ name, open, onClose }: { name: string; open: boolean; onClose: () => void }) {
  useAndroidBack(open, () => (name === "key" ? false : onClose()));
  return null;
}

const openNow = () => el.querySelector("#open")!.textContent;
/** Android's Back, as MainActivity.kt sends it: `true` when the app handled it. */
const pressBack = async () => {
  let handled = false;
  await act(async () => {
    handled = window.__anoteBack!();
  });
  return handled;
};

beforeAll(() => setAndroidBackEnabled(true));
afterAll(() => setAndroidBackEnabled(false));

beforeEach(async () => {
  resetAndroidBackForTests();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  await act(async () => root.render(<Windows />));
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
});

describe("Android Back", () => {
  it("closes the topmost window, one per press, then lets Android leave the app", async () => {
    await act(async () => app.open("drawer"));
    await act(async () => app.open("editor"));

    expect(await pressBack()).toBe(true);
    expect(openNow()).toBe("drawer");
    expect(await pressBack()).toBe(true);
    expect(openNow()).toBe("");
    expect(await pressBack()).toBe(false);
  });

  it("forgets a window the app closed, so no Back is wasted on it", async () => {
    await act(async () => app.open("editor"));
    await act(async () => app.close("editor")); // "Done"
    expect(await pressBack()).toBe(false);
  });

  it("goes to the window that replaced another", async () => {
    await act(async () => app.open("settings"));
    // As after encrypting a vault: Settings closes and the Recovery Key opens in its place
    await act(async () => app.replace("settings", "key"));
    expect(await pressBack()).toBe(true);
    expect(openNow()).toBe("key");
  });

  it("keeps a window open however many times Back is pressed", async () => {
    await act(async () => app.open("drawer"));
    await act(async () => app.open("key"));
    for (let i = 0; i < 3; i++) {
      expect(await pressBack()).toBe(true);
      expect(openNow()).toBe("drawer,key");
    }
  });

  it("does nothing on the desktop", async () => {
    setAndroidBackEnabled(false);
    expect(window.__anoteBack).toBeUndefined();
    expect(handleAndroidBack()).toBe(false);
    setAndroidBackEnabled(true);
  });
});
