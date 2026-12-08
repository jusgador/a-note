// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Note } from "../types";
import { NoteCard } from "./NoteCard";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const note: Note = {
  id: "n1",
  title: "Contrato",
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
const calls = {
  open: vi.fn(),
  pin: vi.fn(),
  archive: vi.fn(),
  trash: vi.fn(),
  restore: vi.fn(),
  remove: vi.fn(),
};

const show = (props: Partial<React.ComponentProps<typeof NoteCard>> = {}) =>
  act(async () =>
    root.render(
      <NoteCard
        vaultId="v1"
        note={note}
        theme="classic"
        customColors={[]}
        index={0}
        inTrash={false}
        isFloatingOpen={false}
        onOpen={calls.open}
        onDetachSticky={() => {}}
        onTogglePin={calls.pin}
        onToggleArchive={calls.archive}
        onMoveToTrash={calls.trash}
        onRestore={calls.restore}
        onDeletePermanent={calls.remove}
        {...props}
      />
    )
  );

const titles = () => [...el.querySelectorAll("button")].map((b) => b.title);

beforeEach(() => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  Object.values(calls).forEach((fn) => fn.mockClear());
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
});

afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

describe("a note card on the board", () => {
  it("offers its quick actions", async () => {
    await show();

    expect(titles()).toEqual(
      expect.arrayContaining(["Fixar no topo", "Arquivar", "Mover para lixeira"])
    );
  });

  it("offers restore and delete in the trash", async () => {
    await show({ inTrash: true });

    expect(titles()).toEqual(["Restaurar nota", "Excluir permanentemente"]);
  });
});

describe("a note card of a vault that takes no changes", () => {
  it("has no button that changes the note, and still opens it", async () => {
    await show({ readOnly: true });

    expect(titles()).toEqual([]);
    await act(async () => el.querySelector<HTMLElement>("[data-note-card-id]")!.click());
    expect(calls.open).toHaveBeenCalledOnce();
  });

  it("has no restore or delete in the trash", async () => {
    await show({ readOnly: true, inTrash: true });

    expect(titles()).toEqual([]);
  });
});
