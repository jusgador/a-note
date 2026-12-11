// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import type { Note } from "../types";
import { NoteEditorModal } from "./NoteEditorModal";

const dialog = vi.hoisted(() => ({
  message: vi.fn(async (..._args: unknown[]) => {}),
  ask: vi.fn(async (..._args: unknown[]) => true),
}));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

// jsdom draws nothing: writing by hand gives a small stand-in picture
vi.mock("../handwriting", async (importOriginal) => {
  const real = await importOriginal<typeof import("../handwriting")>();
  return {
    ...real,
    exportPng: vi.fn(async () => new Blob([new Uint8Array([137, 80])], { type: "image/png" })),
  };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const newNote: Note = {
  id: "n1",
  title: "",
  contentHtml: "",
  plainText: "",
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
let saved: Note[];
let closed: number;

/** Opens the note in place of the one on screen. */
const open = async (props: Partial<React.ComponentProps<typeof NoteEditorModal>> = {}) => {
  await act(async () => root.unmount());
  root = createRoot(el);
  await act(async () =>
    root.render(
      <NoteEditorModal
        vaultId="v1"
        encrypted={false}
        note={newNote}
        theme="classic"
        customColors={[]}
        onSave={async (note) => {
          saved.push(note);
          return note;
        }}
        onDetachSticky={async () => {}}
        onClose={() => {
          closed += 1;
        }}
        onMoveToTrash={() => {}}
        {...props}
      />
    )
  );
};

const button = (label: string) =>
  [...el.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === label || b.title === label
  );
const click = (label: string) => act(async () => button(label)!.click());
const typeTitle = (value: string) =>
  act(async () => {
    const input = el.querySelector<HTMLInputElement>('input[placeholder="Título da nota..."]')!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

/** A paste carrying one image file, as Ctrl+V with a screenshot (jsdom has no DataTransfer). */
const pasteImageOn = (target: EventTarget) =>
  act(async () => {
    const file = new File([new Uint8Array([137, 80, 78, 71])], "image.png", { type: "image/png" });
    const event = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(event, "clipboardData", {
      value: { items: [{ kind: "file", getAsFile: () => file }] },
    });
    target.dispatchEvent(event);
    // Reading the file and saving the note are asynchronous
    await new Promise((resolve) => setTimeout(resolve, 50));
  });

beforeEach(async () => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(api, "saveBlob").mockResolvedValue({
    hash: "abc123",
    filename: "image.png",
    mimeType: "image/png",
    size: 4,
    isImage: true,
  } as never);
  saved = [];
  closed = 0;
  dialog.message.mockClear();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  await act(async () =>
    root.render(
      <NoteEditorModal
        vaultId="v1"
        encrypted={false}
        note={newNote}
        theme="classic"
        customColors={[]}
        onSave={async (note) => {
          saved.push(note);
          return note;
        }}
        onDetachSticky={async () => {}}
        onClose={() => {}}
        onMoveToTrash={() => {}}
      />
    )
  );
});

afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

describe("pasting an image into a note", () => {
  it("attaches it while the focus is still on the board button that opened the note", async () => {
    const boardButton = document.createElement("button");
    document.body.append(boardButton);
    boardButton.focus();

    await pasteImageOn(boardButton);

    expect(api.saveBlob).toHaveBeenCalledOnce();
    expect(saved[saved.length - 1]?.attachments.map((a) => a.hash)).toEqual(["abc123"]);
    expect(el.textContent).toContain("Imagens (1)");
  });

  it("attaches it once when pasted inside the note", async () => {
    await pasteImageOn(el.querySelector(".tiptap-editor")!);

    expect(api.saveBlob).toHaveBeenCalledOnce();
    expect(saved[saved.length - 1]?.attachments).toHaveLength(1);
  });

  it("stops listening once the note is closed", async () => {
    await act(async () => root.unmount());
    root = createRoot(el);

    await pasteImageOn(document.body);

    expect(api.saveBlob).not.toHaveBeenCalled();
  });
});

describe("a save that fails", () => {
  it("keeps the note open and says why, instead of closing and dropping the text", async () => {
    await open({ onSave: async () => Promise.reject("Operação inválida: o cofre não aceita alterações.") });
    await typeTitle("Lista de compras");

    await click("Concluir");

    expect(closed).toBe(0);
    const alert = el.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain("Não foi possível salvar esta nota");
    expect(alert?.textContent).toContain("o cofre não aceita alterações");
    expect(el.querySelector<HTMLInputElement>('input[placeholder="Título da nota..."]')!.value).toBe(
      "Lista de compras"
    );
  });

  it("closes on a second try once the save goes through", async () => {
    let fail = true;
    await open({
      onSave: async (note) => {
        if (fail) throw new Error("sem espaço em disco");
        saved.push(note);
        return note;
      },
    });
    await typeTitle("Lista de compras");
    await click("Concluir");
    expect(closed).toBe(0);

    fail = false;
    await click("Concluir");

    expect(closed).toBe(1);
    expect(saved[saved.length - 1]?.title).toBe("Lista de compras");
  });

  it("lets the user leave without saving", async () => {
    await open({ onSave: async () => Promise.reject("falhou") });
    await typeTitle("Lista de compras");
    await click("Concluir");

    await click("Fechar sem salvar");

    expect(closed).toBe(1);
  });
});

describe("a note of a vault that takes no changes", () => {
  const withFile: Note = {
    ...newNote,
    title: "Contrato",
    tags: ["casa"],
    attachments: [
      { id: "a1", hash: "h1", filename: "contrato.pdf", mimeType: "application/pdf", size: 10, isImage: false, createdAt: "2026-12-08T12:00:00Z" },
    ],
  };

  it("is shown without anything that changes it", async () => {
    await open({ readOnly: true, note: withFile });

    expect(el.textContent).toContain("Só para leitura");
    expect(el.querySelector<HTMLInputElement>('input[placeholder="Título da nota..."]')!.readOnly).toBe(true);
    expect(el.querySelector(".ProseMirror")?.getAttribute("contenteditable")).toBe("false");
    for (const label of ["Negrito (Ctrl+B)", "Anexar arquivo", "Fixar no topo", "Arquivar", "Mover para lixeira", "Remover anexo"]) {
      expect(button(label), label).toBeUndefined();
    }
    // What only reads stays
    expect(button("Baixar arquivo")).toBeTruthy();
  });

  it("takes no pasted file and closes without saving", async () => {
    await open({ readOnly: true, note: withFile });

    await pasteImageOn(document.body);
    await click("Fechar");

    expect(api.saveBlob).not.toHaveBeenCalled();
    expect(saved).toHaveLength(0);
    expect(closed).toBe(1);
  });
});

describe("an attachment that cannot be read", () => {
  it("says so when the user asks for the file", async () => {
    vi.spyOn(api, "readBlob").mockRejectedValue(
      "Operação inválida: Este anexo não confere com o que foi guardado."
    );
    await open({
      note: {
        ...newNote,
        attachments: [
          { id: "a1", hash: "h-trocado", filename: "contrato.pdf", mimeType: "application/pdf", size: 10, isImage: false, createdAt: "2026-12-08T12:00:00Z" },
        ],
      },
    });

    await click("Baixar arquivo");

    expect(dialog.message).toHaveBeenCalledOnce();
    const text = String(dialog.message.mock.calls[0]?.[0]);
    expect(text).toContain("contrato.pdf");
    expect(text).toContain("não confere");
  });

  it("says the image could not be opened, instead of decrypting forever", async () => {
    vi.spyOn(api, "readBlob").mockRejectedValue("Operação inválida: Este anexo não confere.");
    await open({
      note: {
        ...newNote,
        attachments: [
          { id: "a2", hash: "h-imagem", filename: "foto.png", mimeType: "image/png", size: 10, isImage: true, createdAt: "2026-12-08T12:00:00Z" },
        ],
      },
    });

    expect(el.textContent).toContain("Não foi possível abrir esta imagem");
    expect(el.textContent).not.toContain("Decifrando...");
  });
});

describe("Take a photo (phone)", () => {
  const cameraInput = () => el.querySelector<HTMLInputElement>('input[type="file"][capture]');

  it("is offered only on the phone, with a field that asks Android for the camera", async () => {
    await open();
    expect(button("Tirar foto")).toBeUndefined();
    expect(cameraInput()).toBeNull();

    await open({ isMobile: true });
    expect(button("Tirar foto")).toBeDefined();
    const input = cameraInput()!;
    expect(input.getAttribute("capture")).toBe("environment");
    expect(input.accept).toBe("image/*");
  });

  it("opens the camera field and attaches the photo taken", async () => {
    await open({ isMobile: true });
    const input = cameraInput()!;
    const opened = vi.spyOn(input, "click");
    await click("Tirar foto");
    expect(opened).toHaveBeenCalledOnce();

    const photo = new File([new Uint8Array([255, 216, 255])], "foto.jpg", { type: "image/jpeg" });
    await act(async () => {
      Object.defineProperty(input, "files", { value: [photo], configurable: true });
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 50));
    });

    expect(api.saveBlob).toHaveBeenCalledWith("v1", "foto.jpg", "image/jpeg", expect.any(String));
  });
});

describe("Write by hand", () => {
  const pad = () => document.querySelector<HTMLElement>("[data-handwriting-pad]");
  const padButton = (label: string) =>
    [...pad()!.querySelectorAll("button")].find((b) => b.textContent?.trim() === label)!;
  const penStroke = () =>
    act(async () => {
      const canvas = pad()!.querySelector("canvas")!;
      const base = { bubbles: true, cancelable: true, pointerType: "pen", pointerId: 1, pressure: 0.5 };
      canvas.dispatchEvent(new PointerEvent("pointerdown", { ...base, buttons: 1, clientX: 5, clientY: 5 }));
      canvas.dispatchEvent(new PointerEvent("pointermove", { ...base, buttons: 1, clientX: 40, clientY: 30 }));
      canvas.dispatchEvent(new PointerEvent("pointerup", { ...base, buttons: 0, clientX: 40, clientY: 30 }));
    });

  beforeEach(() => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  });

  it("attaches the page written as an image of the note", async () => {
    await click("Escrever à mão");
    expect(pad()).toBeTruthy();

    await penStroke();
    await act(async () => padButton("Concluir").click());
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));

    expect(pad()).toBeNull();
    expect(api.saveBlob).toHaveBeenCalledOnce();
    const [, name, mime] = vi.mocked(api.saveBlob).mock.calls[0];
    expect(name).toMatch(/^escrita-.*\.png$/);
    expect(mime).toBe("image/png");
    expect(saved[saved.length - 1]?.attachments).toHaveLength(1);
  });

  it("keeps the sheet open, with the writing, when the image is not saved", async () => {
    vi.mocked(api.saveBlob).mockRejectedValueOnce("disco cheio");
    await click("Escrever à mão");
    await penStroke();
    await act(async () => padButton("Concluir").click());
    await act(async () => new Promise((resolve) => setTimeout(resolve, 50)));

    expect(pad()).toBeTruthy();
    expect(dialog.message).toHaveBeenCalled();
  });

  it("does not close the note with Esc while the sheet is open", async () => {
    await open();
    await click("Escrever à mão");
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });

    expect(pad()).toBeNull(); // empty sheet: Esc only closes it
    expect(closed).toBe(0);
  });

  it("is not offered on a note that takes no changes", async () => {
    await open({ readOnly: true });

    expect(button("Escrever à mão")).toBeUndefined();
  });
});
