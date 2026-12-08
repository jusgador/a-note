// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import { DEFAULT_SETTINGS, type Note } from "../types";
import { StickyWindowApp } from "./StickyWindowApp";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const note: Note = {
  id: "n1",
  title: "Lembrete",
  contentHtml: "<p>texto</p>",
  plainText: "texto",
  color: "yellow",
  tags: [],
  pinned: false,
  archived: false,
  deletedAt: null,
  attachments: [],
  createdAt: "2026-12-08T12:00:00Z",
  updatedAt: "2026-12-08T12:00:00Z",
  revision: 1,
};

let root: Root;
let el: HTMLDivElement;

const open = async (shown: Note = note) => {
  vi.spyOn(api, "getNote").mockResolvedValue(shown);
  await act(async () => root.render(<StickyWindowApp vaultId="v1" noteId="n1" initialCollapsed={false} />));
  // The note, the settings and the window state arrive asynchronously
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
};

const button = (label: string) =>
  [...el.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === label || b.title.startsWith(label)
  );
const click = (label: string) => act(async () => button(label)!.click());
const typeTitle = (value: string) =>
  act(async () => {
    const input = el.querySelector<HTMLInputElement>('input[placeholder="Título..."]')!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "getSettings").mockResolvedValue(DEFAULT_SETTINGS);
  vi.spyOn(api, "getStickyState").mockResolvedValue(null);
  vi.spyOn(api, "reportUserActivity").mockResolvedValue(undefined);
  vi.spyOn(api, "closeStickyNote").mockResolvedValue(undefined);
  vi.spyOn(api, "focusMainNote").mockResolvedValue(undefined);
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

describe("a floating note whose save fails", () => {
  it("stays open and says why, instead of closing and dropping the text", async () => {
    vi.spyOn(api, "saveNote").mockRejectedValue("Erro de E/S: Acesso negado.");
    await open();
    await typeTitle("Lembrete novo");

    await click("Fechar Post-it flutuante");

    expect(api.closeStickyNote).not.toHaveBeenCalled();
    const alert = el.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain("Não foi possível salvar");
    expect(alert?.textContent).toContain("Acesso negado");
    expect(el.querySelector<HTMLInputElement>('input[placeholder="Título..."]')!.value).toBe(
      "Lembrete novo"
    );
  });

  it("does not go back to the board either", async () => {
    vi.spyOn(api, "saveNote").mockRejectedValue("Erro de E/S: Acesso negado.");
    await open();
    await typeTitle("Lembrete novo");

    await click("Expandir no mural principal");

    expect(api.focusMainNote).not.toHaveBeenCalled();
    expect(api.closeStickyNote).not.toHaveBeenCalled();
    expect(el.querySelector('[role="alert"]')).toBeTruthy();
  });

  it("closes on a second try once the save goes through", async () => {
    const save = vi.spyOn(api, "saveNote").mockRejectedValueOnce("sem espaço em disco");
    await open();
    await typeTitle("Lembrete novo");
    await click("Fechar Post-it flutuante");
    expect(api.closeStickyNote).not.toHaveBeenCalled();

    save.mockImplementation(async (_vaultId, saved) => ({ ...saved, revision: saved.revision + 1 }));
    await click("Fechar Post-it flutuante");

    expect(api.closeStickyNote).toHaveBeenCalledOnce();
    expect(save.mock.calls[save.mock.calls.length - 1]?.[1].title).toBe("Lembrete novo");
  });

  it("lets the user leave without saving", async () => {
    vi.spyOn(api, "saveNote").mockRejectedValue("falhou");
    await open();
    await typeTitle("Lembrete novo");
    await click("Fechar Post-it flutuante");

    await click("Fechar sem salvar");

    expect(api.closeStickyNote).toHaveBeenCalledOnce();
  });
});

describe("a floating note with an image that cannot be read", () => {
  it("says so instead of waiting forever", async () => {
    vi.spyOn(api, "readBlob").mockRejectedValue("Operação inválida: Este anexo não confere.");
    await open({
      ...note,
      attachments: [
        { id: "a1", hash: "h-imagem", filename: "foto.png", mimeType: "image/png", size: 10, isImage: true, createdAt: "2026-12-08T12:00:00Z" },
      ],
    });

    expect(el.textContent).toContain("Não foi possível abrir esta imagem");
  });
});
