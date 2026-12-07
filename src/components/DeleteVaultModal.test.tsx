// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { VaultSummary } from "../types";
import { DeleteVaultModal } from "./VaultModals";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const PESSOAL = { id: "v1", name: "Pessoal", path: "/cofres/Pessoal", encrypted: true } as VaultSummary;

let root: Root;
let el: HTMLDivElement;

const render = (isMobile: boolean) =>
  act(async () =>
    root.render(<DeleteVaultModal vault={PESSOAL} isMobile={isMobile} onClose={() => {}} onDeleted={() => {}} />)
  );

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

describe("DeleteVaultModal", () => {
  it("on Windows, points to reopening the folder from the vault list", async () => {
    await render(false);
    expect(el.textContent).toContain("Abrir pasta de cofre neste computador");
  });

  it("on a phone, does not promise a folder the phone cannot open", async () => {
    await render(true);
    expect(el.textContent).not.toContain("Abrir pasta de cofre");
    expect(el.textContent).not.toContain("Post-its flutuantes");
    expect(el.textContent).toContain("traga-o da nuvem, de um computador pareado ou de um backup");
  });
});
