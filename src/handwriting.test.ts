import { describe, expect, it } from "vitest";
import {
  drawsWith,
  erasesWith,
  handwritingFileName,
  hasInk,
  inkBounds,
  inkWidth,
  type Stroke,
} from "./handwriting";

const line = (points: [number, number][], erase = false, w = 2): Stroke => ({
  color: "#000",
  erase,
  points: points.map(([x, y]) => ({ x, y, w })),
});

describe("inkWidth", () => {
  it("draws thicker with more pressure of the pen", () => {
    expect(inkWidth("pen", 0.9, false)).toBeGreaterThan(inkWidth("pen", 0.2, false));
  });

  it("gives the S Pen's usual pressures a visible range of widths", () => {
    // Measured on a Galaxy S23 Ultra: about 0.06 light and 0.4 firm
    expect(inkWidth("pen", 0.06, false)).toBeGreaterThanOrEqual(1.5);
    expect(inkWidth("pen", 0.4, false)).toBeGreaterThanOrEqual(3.5);
    expect(inkWidth("pen", 1, false)).toBe(inkWidth("pen", 0.45, false));
  });

  it("draws a light normal line when a pen reports no pressure", () => {
    expect(inkWidth("pen", 0, false)).toBe(inkWidth("pen", 0.12, false));
  });

  it("keeps one width for a finger and a mouse", () => {
    expect(inkWidth("touch", 1, false)).toBe(inkWidth("mouse", 0.5, false));
  });

  it("erases with a wide tip", () => {
    expect(inkWidth("pen", 0.1, true)).toBeGreaterThan(inkWidth("pen", 1, false));
  });
});

describe("who draws", () => {
  it("lets a finger draw until a pen touches the sheet", () => {
    expect(drawsWith("touch", false)).toBe(true);
    expect(drawsWith("touch", true)).toBe(false);
    expect(drawsWith("pen", true)).toBe(true);
    expect(drawsWith("mouse", true)).toBe(true);
  });

  it("erases with the pen's side button or eraser end, never with a mouse's right button", () => {
    expect(erasesWith("pen", 1)).toBe(false);
    expect(erasesWith("pen", 1 | 2)).toBe(true);
    expect(erasesWith("pen", 32)).toBe(true);
    expect(erasesWith("mouse", 2)).toBe(false);
  });
});

describe("inkBounds", () => {
  it("is the written area with a margin", () => {
    expect(inkBounds([line([[10, 20], [110, 70]])], 5)).toEqual({
      x: 4,
      y: 14,
      width: 112,
      height: 62,
    });
  });

  it("leaves out eraser strokes", () => {
    const box = inkBounds([line([[10, 10], [20, 20]]), line([[500, 500]], true, 26)], 0);
    expect(box!.x + box!.width).toBeLessThan(30);
  });

  it("is null with nothing written", () => {
    expect(inkBounds([])).toBeNull();
    expect(inkBounds([line([[1, 1]], true)])).toBeNull();
  });
});

describe("hasInk", () => {
  it("counts only written strokes", () => {
    expect(hasInk([])).toBe(false);
    expect(hasInk([line([[1, 1]], true)])).toBe(false);
    expect(hasInk([line([[1, 1]])])).toBe(true);
  });
});

describe("handwritingFileName", () => {
  it("carries the date and time", () => {
    expect(handwritingFileName("escrita", new Date(2026, 11, 10, 9, 5, 7))).toBe(
      "escrita-2026-12-10-090507.png"
    );
  });
});
