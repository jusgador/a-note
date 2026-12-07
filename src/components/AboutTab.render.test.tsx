// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AboutTab, NOTICES_URL, type ThirdPartyNotices } from "./AboutTab";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

vi.mock("@tauri-apps/api/app", () => ({ getVersion: () => Promise.resolve("0.2.5") }));

const NOTICES: ThirdPartyNotices = {
  format: 1,
  texts: { a: "MIT License text", b: "Apache License text" },
  packages: [
    { ecosystem: "rust", name: "serde", version: "1.0.0", license: "MIT OR Apache-2.0", platforms: ["windows", "android"], url: "https://crates.io/crates/serde", texts: ["a", "b"] },
    { ecosystem: "npm", name: "react", version: "18.3.1", license: "MIT", platforms: ["windows", "android"], url: "https://www.npmjs.com/package/react", texts: ["a"] },
    { ecosystem: "android", name: "androidx.core:core", version: "1.9.0", license: "Apache-2.0", platforms: ["android"], url: "https://developer.android.com", texts: ["b"] },
  ],
};

let root: Root;
let el: HTMLDivElement;
let fetchMock: ReturnType<typeof vi.fn>;

const button = (text: string) =>
  [...el.querySelectorAll("button")].find((b) => b.textContent?.includes(text)) as HTMLButtonElement;

beforeEach(() => {
  el = document.createElement("div");
  document.body.appendChild(el);
  root = createRoot(el);
  fetchMock = vi.fn().mockResolvedValue({ ok: true, json: () => Promise.resolve(NOTICES) });
  vi.stubGlobal("fetch", fetchMock);
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.unstubAllGlobals();
});

describe("AboutTab third-party licenses", () => {
  it("keeps the list closed and unloaded until asked for", async () => {
    await act(async () => root.render(<AboutTab />));
    expect(el.querySelector("[data-license-list]")).toBeNull();
    expect(fetchMock).not.toHaveBeenCalled();

    await act(async () => button("See libraries and licenses").click());
    expect(fetchMock).toHaveBeenCalledWith(NOTICES_URL);
    const list = el.querySelector("[data-license-list]")!;
    expect(list.textContent).toContain("3 libraries: 1 Rust, 1 npm, 1 Java/Kotlin");
    expect(list.querySelectorAll("li")).toHaveLength(3);

    // Closing and opening again does not read the file again
    await act(async () => button("Hide the list").click());
    expect(el.querySelector("[data-license-list]")).toBeNull();
    await act(async () => button("See libraries and licenses").click());
    expect(fetchMock).toHaveBeenCalledOnce();
  });

  it("shows a package's license texts only when it is opened", async () => {
    await act(async () => root.render(<AboutTab />));
    await act(async () => button("See libraries and licenses").click());
    expect(el.querySelector("pre")).toBeNull();
    await act(async () => button("serde").click());
    const texts = [...el.querySelectorAll("pre")].map((p) => p.textContent);
    expect(texts).toEqual(["MIT License text", "Apache License text"]);
  });
});
