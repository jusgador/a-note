// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { handleAndroidBack, resetAndroidBackForTests, setAndroidBackEnabled } from "../androidBack";
import { api } from "../api";
import { forgetPenForTests, type Stroke } from "../handwriting";
import { HandwritingPad } from "./HandwritingPad";

const dialog = vi.hoisted(() => ({
  message: vi.fn(async (..._args: unknown[]) => {}),
  ask: vi.fn(async (..._args: unknown[]) => true),
}));
vi.mock("@tauri-apps/plugin-dialog", () => dialog);

// jsdom draws nothing: the picture is the strokes it was asked for
const exported = vi.hoisted(() => ({ strokes: [] as Stroke[] }));
vi.mock("../handwriting", async (importOriginal) => {
  const real = await importOriginal<typeof import("../handwriting")>();
  return {
    ...real,
    exportPng: vi.fn(async (strokes: Stroke[]) => {
      exported.strokes = strokes;
      return real.hasInk(strokes) ? new Blob([new Uint8Array([137, 80])], { type: "image/png" }) : null;
    }),
  };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root;
let el: HTMLDivElement;
let onDone: ReturnType<typeof vi.fn<(file: File) => Promise<boolean>>>;
let onCancel: ReturnType<typeof vi.fn<() => void>>;

const canvas = () => document.querySelector<HTMLCanvasElement>("[data-handwriting-pad] canvas")!;
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("[data-handwriting-pad] button")].find(
    (b) => b.textContent?.trim() === label || b.title === label
  );
const click = (label: string) => act(async () => button(label)!.click());

const pointer = (type: string, init: PointerEventInit) =>
  act(async () => {
    canvas().dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, ...init }));
  });

/** A stroke from (10, 10) to (60, 40). */
const stroke = async (pointerType: string, pointerId = 1, buttons = 1) => {
  const base = { pointerType, pointerId, buttons, pressure: 0.6 };
  await pointer("pointerdown", { ...base, clientX: 10, clientY: 10 });
  await pointer("pointermove", { ...base, clientX: 30, clientY: 25 });
  await pointer("pointermove", { ...base, clientX: 60, clientY: 40 });
  await pointer("pointerup", { ...base, buttons: 0, clientX: 60, clientY: 40 });
};

const settle = () => act(async () => new Promise((resolve) => setTimeout(resolve, 0)));

beforeEach(async () => {
  vi.spyOn(navigator, "language", "get").mockReturnValue("pt-BR");
  vi.spyOn(navigator, "languages", "get").mockReturnValue(["pt-BR"]);
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  dialog.message.mockClear();
  dialog.ask.mockReset().mockResolvedValue(true);
  exported.strokes = [];
  forgetPenForTests();
  onDone = vi.fn(async (_file: File) => true);
  onCancel = vi.fn();
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  await act(async () => root.render(<HandwritingPad onDone={onDone} onCancel={onCancel} />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  setAndroidBackEnabled(false);
  resetAndroidBackForTests();
  vi.restoreAllMocks();
});

describe("writing by hand", () => {
  it("saves what the pen wrote as a PNG named with the date", async () => {
    await stroke("pen");
    await click("Concluir");
    await settle();

    expect(onDone).toHaveBeenCalledOnce();
    const file = onDone.mock.calls[0][0];
    expect(file.type).toBe("image/png");
    expect(file.name).toMatch(/^escrita-\d{4}-\d{2}-\d{2}-\d{6}\.png$/);
    expect(exported.strokes).toHaveLength(1);
    expect(exported.strokes[0].points).toHaveLength(3);
    expect(exported.strokes[0].erase).toBe(false);
  });

  it("lets a finger write on a phone without a pen", async () => {
    await stroke("touch");
    await click("Concluir");
    await settle();

    expect(onDone).toHaveBeenCalledOnce();
  });

  it("ignores the hand on the screen once the pen has written", async () => {
    await stroke("pen");
    await stroke("touch", 2);
    await click("Concluir");
    await settle();

    expect(exported.strokes).toHaveLength(1);
  });

  it("drops the line of a hand that touched the sheet just before the pen", async () => {
    const hand = { pointerType: "touch", pointerId: 7, buttons: 1, pressure: 0.5 };
    await pointer("pointerdown", { ...hand, clientX: 200, clientY: 200 });
    await pointer("pointermove", { ...hand, clientX: 210, clientY: 205 });
    await stroke("pen", 1);
    await pointer("pointerup", { ...hand, buttons: 0, clientX: 210, clientY: 205 });
    await click("Concluir");
    await settle();

    expect(exported.strokes).toHaveLength(1);
    expect(exported.strokes[0].points[0].x).toBe(10);
  });

  it("remembers the pen on the next sheet, so the hand resting first does not draw", async () => {
    await stroke("pen");
    await click("Concluir");
    await settle();
    await act(async () => root.unmount());
    root = createRoot(el);
    await act(async () => root.render(<HandwritingPad onDone={onDone} onCancel={onCancel} />));

    await stroke("touch", 2);
    await stroke("pen");
    await click("Concluir");
    await settle();

    expect(exported.strokes).toHaveLength(1);
    expect(exported.strokes[0].points[0].x).toBe(10);
  });

  it("drops what the hand drew before the pen first touched the sheet", async () => {
    await stroke("touch", 7);
    await stroke("pen");
    await click("Concluir");
    await settle();

    expect(exported.strokes).toHaveLength(1);
    expect(exported.strokes[0].points[0].x).toBe(10);
  });

  it("knows the pen from its hover, before it touches", async () => {
    await pointer("pointermove", { pointerType: "pen", pointerId: 1, buttons: 0, clientX: 5, clientY: 5 });
    await stroke("touch", 7);
    await click("Fechar");

    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("still knows the pen after the app is opened again", async () => {
    await stroke("pen");
    forgetPenForTests(true); // the app opened again: memory read back from the device
    await act(async () => root.unmount());
    root = createRoot(el);
    await act(async () => root.render(<HandwritingPad onDone={onDone} onCancel={onCancel} />));

    await stroke("touch", 7);
    await click("Fechar");

    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("erases with the pen's side button held", async () => {
    await stroke("pen");
    await stroke("pen", 1, 1 | 2);
    await click("Concluir");
    await settle();

    expect(exported.strokes.map((s) => s.erase)).toEqual([false, true]);
  });

  it("closes without saving when nothing was written", async () => {
    await stroke("pen", 1, 1 | 2); // only the eraser
    await click("Fechar");
    await settle();

    expect(onDone).not.toHaveBeenCalled();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("undoes the last stroke and the clearing of the sheet", async () => {
    await stroke("pen");
    await stroke("pen");
    await click("Desfazer");
    await click("Limpar a folha");
    expect(button("Fechar")).toBeTruthy(); // nothing left to save
    await click("Desfazer");
    await click("Concluir");
    await settle();

    expect(exported.strokes).toHaveLength(1);
  });

  it("asks before discarding what was written, and keeps it on Cancel", async () => {
    await stroke("pen");
    dialog.ask.mockResolvedValueOnce(false);
    await click("Descartar");
    expect(dialog.ask).toHaveBeenCalledOnce();
    expect(onCancel).not.toHaveBeenCalled();

    await click("Descartar");
    expect(onCancel).toHaveBeenCalledOnce();
    expect(onDone).not.toHaveBeenCalled();
  });

  it("discards an empty sheet without asking", async () => {
    await click("Descartar");

    expect(dialog.ask).not.toHaveBeenCalled();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("stays open with the writing when saving fails", async () => {
    onDone.mockResolvedValueOnce(false);
    await stroke("pen");
    await click("Concluir");
    await settle();
    expect(button("Concluir")).toBeTruthy();

    await click("Concluir");
    await settle();
    expect(onDone).toHaveBeenCalledTimes(2);
    expect(exported.strokes).toHaveLength(1);
  });
});

describe("leaving the sheet", () => {
  it("saves on Android's Back instead of losing the writing", async () => {
    setAndroidBackEnabled(true);
    await act(async () => root.unmount());
    root = createRoot(el);
    await act(async () => root.render(<HandwritingPad onDone={onDone} onCancel={onCancel} />));

    await stroke("pen");
    let handled = false;
    await act(async () => {
      handled = handleAndroidBack();
    });
    await settle();

    expect(handled).toBe(true);
    expect(onDone).toHaveBeenCalledOnce();
  });

  it("saves on Esc and keeps the key from the window below", async () => {
    const below = vi.fn();
    window.addEventListener("keydown", below);
    await stroke("pen");
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    await settle();
    window.removeEventListener("keydown", below);

    expect(onDone).toHaveBeenCalledOnce();
    expect(below).not.toHaveBeenCalled();
  });
});

describe("the pen's side button on Android", () => {
  it("tells the app's Android side while the sheet is open, so the held button erases", async () => {
    const tell = vi.spyOn(api, "setHandwritingSheetOpen").mockResolvedValue();
    await act(async () => root.unmount());
    tell.mockClear(); // the sheet opened before the spy
    root = createRoot(el);
    await act(async () => root.render(<HandwritingPad onDone={onDone} onCancel={onCancel} />));
    expect(tell.mock.calls).toEqual([[true]]);

    await act(async () => root.unmount());
    expect(tell.mock.calls).toEqual([[true], [false]]);
    root = createRoot(el); // for afterEach
  });

  it("erases with the eraser tip the Android side turns the held button into", async () => {
    await stroke("pen");
    await stroke("pen", 1, 32);
    await click("Concluir");
    await settle();

    expect(exported.strokes.map((s) => s.erase)).toEqual([false, true]);
  });
});
