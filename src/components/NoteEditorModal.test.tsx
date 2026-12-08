// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../api";
import type { Note } from "../types";
import { NoteEditorModal } from "./NoteEditorModal";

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
