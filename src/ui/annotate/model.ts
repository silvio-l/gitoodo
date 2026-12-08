// The annotation editor (#1857): what a developer marks on a screenshot before it goes into a
// task or a feedback message. Chosen after a look at a dedicated screenshot tool: arrows, boxes,
// a marker, text, numbered steps, concealing secrets (pixelated for good, the picture leaves the
// machine) and cropping, all undoable. Pure, so every rule is tested without a canvas.

/** A point in image pixels. */
export interface Point {
  readonly x: number;
  readonly y: number;
}

export interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export const TOOLS = ["arrow", "rect", "marker", "text", "counter", "conceal", "crop"] as const;
export type Tool = (typeof TOOLS)[number];

/** Single keys that pick a tool while no text is being typed. */
export const TOOL_KEYS: Readonly<Record<Tool, string>> = {
  arrow: "a",
  rect: "r",
  marker: "h",
  text: "t",
  counter: "n",
  conceal: "b",
  crop: "c",
};

/** The colours a mark can have; red first, it stands out on most screens. */
export const COLORS = ["red", "orange", "green", "blue", "black"] as const;
export type MarkColor = (typeof COLORS)[number];

/**
 * The paint of each colour. These are colours in the picture, not in the app's interface: they
 * must look the same in light and dark mode, so they are not theme tokens.
 */
export const PAINT: Readonly<Record<MarkColor, string>> = {
  red: "#e5262a",
  orange: "#f59e0b",
  green: "#16a34a",
  blue: "#2563eb",
  black: "#111111",
};

export type Shape =
  | { readonly kind: "arrow"; readonly from: Point; readonly to: Point; readonly color: MarkColor }
  | { readonly kind: "rect"; readonly rect: Rect; readonly color: MarkColor }
  | { readonly kind: "marker"; readonly rect: Rect; readonly color: MarkColor }
  | {
      readonly kind: "text";
      readonly at: Point;
      readonly text: string;
      readonly color: MarkColor;
    }
  | { readonly kind: "counter"; readonly at: Point; readonly n: number; readonly color: MarkColor }
  | { readonly kind: "conceal"; readonly rect: Rect };

/** What the picture looks like now: the marks in drawing order and the crop, if any. */
export interface Marks {
  readonly shapes: readonly Shape[];
  readonly crop: Rect | null;
}

const NO_MARKS: Marks = { shapes: [], crop: null };

/** Undo history: every change is one step. */
export interface History {
  readonly past: readonly Marks[];
  readonly present: Marks;
  readonly future: readonly Marks[];
}

export const EMPTY_HISTORY: History = { past: [], present: NO_MARKS, future: [] };

function commit(history: History, next: Marks): History {
  return { past: [...history.past, history.present], present: next, future: [] };
}

export function undo(history: History): History {
  const previous = history.past.at(-1);
  if (previous === undefined) return history;
  return {
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future],
  };
}

export function redo(history: History): History {
  const [next, ...rest] = history.future;
  if (next === undefined) return history;
  return { past: [...history.past, history.present], present: next, future: rest };
}

export function addShape(history: History, shape: Shape): History {
  const { present } = history;
  return commit(history, { ...present, shapes: [...present.shapes, shape] });
}

/** Crops to `rect`; a crop that is too small to mean anything is ignored. */
export function setCrop(history: History, rect: Rect): History {
  if (!largeEnough(rect)) return history;
  return commit(history, { ...history.present, crop: rect });
}

export function clearCrop(history: History): History {
  if (history.present.crop === null) return history;
  return commit(history, { ...history.present, crop: null });
}

/** The rectangle two drag points span, whichever way the drag went. */
export function rectBetween(a: Point, b: Point): Rect {
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(a.x - b.x),
    height: Math.abs(a.y - b.y),
  };
}

/** `rect` clipped to an image of `width` × `height`. */
export function clampRect(rect: Rect, width: number, height: number): Rect {
  const x = Math.max(0, Math.min(rect.x, width));
  const y = Math.max(0, Math.min(rect.y, height));
  return {
    x,
    y,
    width: Math.max(0, Math.min(rect.x + rect.width, width) - x),
    height: Math.max(0, Math.min(rect.y + rect.height, height) - y),
  };
}

/** A drag shorter than this (image pixels) is a click, not a shape. */
const MIN_DRAG = 4;

export function largeEnough(rect: Rect): boolean {
  return rect.width >= MIN_DRAG && rect.height >= MIN_DRAG;
}

export function longEnough(from: Point, to: Point): boolean {
  return Math.hypot(to.x - from.x, to.y - from.y) >= MIN_DRAG;
}

/** The number the next step marker gets: one more than the highest so far. */
export function nextCounter(shapes: readonly Shape[]): number {
  return shapes.reduce((n, s) => (s.kind === "counter" ? Math.max(n, s.n) : n), 0) + 1;
}

/**
 * Line width for an image: marks keep their weight relative to the picture, so a Retina
 * screenshot (twice the pixels) gets lines twice as thick as one at 1×.
 */
export function strokeWidth(width: number, height: number): number {
  return Math.max(2, Math.round(Math.min(width, height) / 220));
}

export function fontSize(width: number, height: number): number {
  return Math.max(14, Math.round(Math.min(width, height) / 32));
}

export function counterRadius(width: number, height: number): number {
  return Math.round(fontSize(width, height) * 0.8);
}

/**
 * Edge of a pixel block when concealing: coarse enough that text below cannot be read or
 * reconstructed (at least 12 image pixels, more on large pictures).
 */
export function concealBlock(width: number, height: number): number {
  return Math.max(12, Math.round(Math.min(width, height) / 60));
}

/** The two short lines of an arrow head at `to`, as their outer ends. */
export function arrowHead(from: Point, to: Point, stroke: number): readonly [Point, Point] {
  const angle = Math.atan2(to.y - from.y, to.x - from.x);
  const length = Math.min(stroke * 5, Math.hypot(to.x - from.x, to.y - from.y) * 0.6);
  const spread = Math.PI / 7;
  return [
    {
      x: to.x - length * Math.cos(angle - spread),
      y: to.y - length * Math.sin(angle - spread),
    },
    {
      x: to.x - length * Math.cos(angle + spread),
      y: to.y - length * Math.sin(angle + spread),
    },
  ];
}

/** The part of the picture that is saved: the crop, else all of it. */
export function outputRect(marks: Marks, width: number, height: number): Rect {
  return marks.crop === null ? { x: 0, y: 0, width, height } : clampRect(marks.crop, width, height);
}

/** Whether anything was changed (an unchanged picture is kept as it was, not drawn again). */
export function edited(marks: Marks): boolean {
  return marks.shapes.length > 0 || marks.crop !== null;
}

/** The tool a pressed key picks, `null` for other keys or with a modifier held. */
export function toolForKey(
  event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey">,
): Tool | null {
  if (event.metaKey || event.ctrlKey || event.altKey) return null;
  const key = event.key.toLowerCase();
  return TOOLS.find((tool) => TOOL_KEYS[tool] === key) ?? null;
}

/** Cmd+Z / Ctrl+Z undoes, with Shift (or Ctrl+Y) it redoes. */
export function historyKey(
  event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">,
  mac: boolean,
): "undo" | "redo" | null {
  const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (!mod || event.altKey) return null;
  const key = event.key.toLowerCase();
  if (key === "z") return event.shiftKey ? "redo" : "undo";
  if (key === "y" && !mac && !event.shiftKey) return "redo";
  return null;
}

/** File name for the edited picture: the same stem, now a PNG. */
export function editedName(name: string): string {
  const stem = name.replace(/\.[^./\\]*$/, "");
  return `${stem === "" ? "screenshot" : stem}.png`;
}
