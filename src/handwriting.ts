/**
 * Writing by hand on a note: the strokes of a stylus (the S Pen on a Samsung phone), a finger or a
 * mouse, drawn on a sheet and saved as a PNG picture of the note, like a pasted screenshot.
 *
 * The WebView gives the S Pen as a pointer of type "pen", with its pressure and its side button;
 * no Samsung library is needed.
 */

export interface InkPoint {
  x: number;
  y: number;
  /** Line width at this point, in CSS pixels. */
  w: number;
}

export interface Stroke {
  color: string;
  /** An eraser stroke: it clears what is under it. */
  erase: boolean;
  points: InkPoint[];
}

export const INK_COLORS = ["#1c1917", "#1d4ed8", "#dc2626"] as const;
export const SHEET_COLOR = "#ffffff";

const BASE_WIDTH = 2.6;
const ERASER_WIDTH = 26;

/**
 * Pressure taken as a full press. The S Pen (Galaxy S23 Ultra, seen 10/12/2026) gives about 0.06
 * for a light stroke and 0.4 for a firm one, so a scale up to 1 would leave every line thin.
 */
const FULL_PRESSURE = 0.45;
/** Pressure for a pen that reports 0 (some do on the first contact): a light normal stroke. */
const UNKNOWN_PRESSURE = 0.12;

/** The line width for a point: a pen draws thinner or thicker with its pressure. */
export function inkWidth(pointerType: string, pressure: number, erase: boolean): number {
  if (erase) return ERASER_WIDTH;
  if (pointerType !== "pen") return BASE_WIDTH;
  const p = Math.min((pressure > 0 ? pressure : UNKNOWN_PRESSURE) / FULL_PRESSURE, 1);
  return BASE_WIDTH * (0.5 + 1.1 * p);
}

/**
 * Once the pen has touched the sheet, the finger stops drawing: the hand resting on the screen
 * while writing would leave marks. Before that a finger draws, for phones without a pen.
 */
export function drawsWith(pointerType: string, penSeen: boolean): boolean {
  return !(pointerType === "touch" && penSeen);
}

/**
 * Whether this device was seen with a pen: from then on the sheet ignores the hand that rests on
 * the screen before the pen touches it, also after the app is opened again. Kept on the device as
 * a plain yes (no note data); without storage, only while the app is open.
 */
const PEN_SEEN_KEY = "anote.handwriting.penSeen";
const readPenSeen = () => {
  try {
    return localStorage.getItem(PEN_SEEN_KEY) === "1";
  } catch {
    return false;
  }
};
let penSeenOnDevice = readPenSeen();
export const penWasSeen = () => penSeenOnDevice;
export const notePenSeen = () => {
  penSeenOnDevice = true;
  try {
    localStorage.setItem(PEN_SEEN_KEY, "1");
  } catch {
    // Storage refused: remembered while the app is open
  }
};
/** For the tests: forgets the pen, or reads it again from storage with `reload`. */
export const forgetPenForTests = (reload = false) => {
  if (!reload) {
    try {
      localStorage.removeItem(PEN_SEEN_KEY);
    } catch {
      // no storage in this test
    }
  }
  penSeenOnDevice = readPenSeen();
};

/**
 * The pen erases with its side button held (the second bit) or with an eraser tip (the fifth
 * bit). The WebView drops the S Pen's button, so while the sheet is open the app's Android side
 * passes a touch that starts with the button held as an eraser tip (`MainActivity.kt`). A click
 * of the button with the pen in the air opens Samsung's pen menu and never reaches the app.
 */
export function erasesWith(pointerType: string, buttons: number): boolean {
  return pointerType === "pen" && (buttons & (2 | 32)) !== 0;
}

const mid = (a: InkPoint, b: InkPoint): InkPoint => ({
  x: (a.x + b.x) / 2,
  y: (a.y + b.y) / 2,
  w: (a.w + b.w) / 2,
});

const prepare = (ctx: CanvasRenderingContext2D, stroke: Stroke) => {
  ctx.globalCompositeOperation = stroke.erase ? "destination-out" : "source-over";
  ctx.strokeStyle = stroke.color;
  ctx.fillStyle = stroke.color;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
};

/**
 * Draws the piece of the stroke that point `i` adds: a curve between the middles of the last
 * segments, so the line comes out smooth and not as a chain of straight bits.
 */
export function drawSegment(ctx: CanvasRenderingContext2D, stroke: Stroke, i: number) {
  const pts = stroke.points;
  if (i < 1 || i >= pts.length) return;
  prepare(ctx, stroke);
  const from = i === 1 ? pts[0] : mid(pts[i - 2], pts[i - 1]);
  const to = mid(pts[i - 1], pts[i]);
  ctx.lineWidth = pts[i - 1].w;
  ctx.beginPath();
  ctx.moveTo(from.x, from.y);
  ctx.quadraticCurveTo(pts[i - 1].x, pts[i - 1].y, to.x, to.y);
  ctx.stroke();
}

/** Closes the stroke: the last half segment, or a dot for a single touch. */
export function drawStrokeEnd(ctx: CanvasRenderingContext2D, stroke: Stroke) {
  const pts = stroke.points;
  if (pts.length === 0) return;
  prepare(ctx, stroke);
  const last = pts[pts.length - 1];
  if (pts.length === 1) {
    ctx.beginPath();
    ctx.arc(last.x, last.y, last.w / 2, 0, Math.PI * 2);
    ctx.fill();
    return;
  }
  const from = mid(pts[pts.length - 2], last);
  ctx.lineWidth = last.w;
  ctx.beginPath();
  ctx.moveTo(from.x, from.y);
  ctx.lineTo(last.x, last.y);
  ctx.stroke();
}

export function drawStroke(ctx: CanvasRenderingContext2D, stroke: Stroke) {
  for (let i = 1; i < stroke.points.length; i++) drawSegment(ctx, stroke, i);
  drawStrokeEnd(ctx, stroke);
}

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The area with ink, with a margin around it. `null` when nothing was written. */
export function inkBounds(strokes: Stroke[], margin = 16): Box | null {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const s of strokes) {
    if (s.erase) continue;
    for (const p of s.points) {
      minX = Math.min(minX, p.x - p.w / 2);
      minY = Math.min(minY, p.y - p.w / 2);
      maxX = Math.max(maxX, p.x + p.w / 2);
      maxY = Math.max(maxY, p.y + p.w / 2);
    }
  }
  if (minX === Infinity) return null;
  const x = Math.floor(minX - margin);
  const y = Math.floor(minY - margin);
  return { x, y, width: Math.ceil(maxX + margin) - x, height: Math.ceil(maxY + margin) - y };
}

/** Whether something written is left on the sheet. */
export const hasInk = (strokes: Stroke[]) => strokes.some((s) => !s.erase && s.points.length > 0);

/** Picture scale: twice the screen size for sharp lines, but no side over this many pixels. */
const EXPORT_SCALE = 2;
const EXPORT_MAX_SIDE = 4096;

/**
 * The written area as a PNG on a white sheet. The ink is drawn on a clear layer first, so the
 * eraser only clears ink, and then laid on the sheet.
 */
export function exportPng(strokes: Stroke[]): Promise<Blob | null> {
  const box = inkBounds(strokes);
  if (!box) return Promise.resolve(null);
  const scale = Math.min(EXPORT_SCALE, EXPORT_MAX_SIDE / Math.max(box.width, box.height));
  const width = Math.max(1, Math.round(box.width * scale));
  const height = Math.max(1, Math.round(box.height * scale));

  const ink = document.createElement("canvas");
  ink.width = width;
  ink.height = height;
  const inkCtx = ink.getContext("2d");
  const sheet = document.createElement("canvas");
  sheet.width = width;
  sheet.height = height;
  const sheetCtx = sheet.getContext("2d");
  if (!inkCtx || !sheetCtx) return Promise.reject(new Error("canvas unavailable"));

  inkCtx.setTransform(scale, 0, 0, scale, -box.x * scale, -box.y * scale);
  for (const s of strokes) drawStroke(inkCtx, s);
  sheetCtx.fillStyle = SHEET_COLOR;
  sheetCtx.fillRect(0, 0, width, height);
  sheetCtx.drawImage(ink, 0, 0);

  return new Promise((resolve) => sheet.toBlob((blob) => resolve(blob), "image/png"));
}

/** File name for a page written by hand, with the date and time: `escrita-2026-12-10-153012.png`. */
export function handwritingFileName(prefix: string, now = new Date()): string {
  const two = (n: number) => String(n).padStart(2, "0");
  const date = `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}`;
  const time = `${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `${prefix}-${date}-${time}.png`;
}
