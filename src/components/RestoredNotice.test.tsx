// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VaultSummary } from "../types";
import { RestoredNotice } from "./RestoredNotice";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const vault = (restored?: { notes: number; at: string }) =>
  ({ id: "v1", name: "Pessoal", encrypted: true, unlocked: true, restoredFromOwnCopy: restored }) as VaultSummary;

let root: Root;
let el: HTMLDivElement;

const render = (v: VaultSummary | null) => act(async () => root.render(<RestoredNotice vault={v} />));
const button = () => el.querySelector("button");

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(() => {
  act(() => root.unmount());
  el.remove();
  vi.restoreAllMocks();
});

describe("RestoredNotice", () => {
  it("shows nothing for a vault that needed nothing from the device's own copy", async () => {
    await render(vault());
    expect(el.textContent).toBe("");
    await render(null);
    expect(el.textContent).toBe("");
  });

  it("says the file was older and how many notes came back", async () => {
    await render(vault({ notes: 2, at: "2026-12-09T10:00:00Z" }));
    expect(el.textContent).toContain("não tinha o que este aparelho gravou por último");
    expect(el.textContent).toContain("(2 notas)");

    await render(vault({ notes: 1, at: "2026-12-09T10:00:00Z" }));
    expect(el.textContent).toContain("(1 nota)");
  });

  it("gives no count when only deletions or unlock methods came back", async () => {
    await render(vault({ notes: 0, at: "2026-12-09T10:00:00Z" }));
    expect(el.textContent).toContain("juntou de volta o que faltava.");
    expect(el.textContent).not.toContain("(0");
  });

  it("goes away when dismissed and comes back for another occurrence", async () => {
    await render(vault({ notes: 2, at: "2026-12-09T10:00:00Z" }));
    await act(async () => button()!.click());
    expect(el.textContent).toBe("");

    // The list is refreshed with the same occurrence: it stays dismissed
    await render(vault({ notes: 2, at: "2026-12-09T10:00:00Z" }));
    expect(el.textContent).toBe("");

    await render(vault({ notes: 1, at: "2026-12-10T08:00:00Z" }));
    expect(el.textContent).toContain("(1 nota)");
  });
});
