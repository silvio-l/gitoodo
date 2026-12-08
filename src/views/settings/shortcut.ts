// Global shortcut: key press -> accelerator string (as `tauri-plugin-global-shortcut` parses
// it), accelerator -> display tokens (macOS symbols, elsewhere localized names joined by "+"),
// and the checks that reject combinations before they reach the shell.
//
// Keys are read from `KeyboardEvent.code` (the physical key), which is what the native hotkey
// registers too, so the result does not depend on the keyboard layout.

export interface Modifiers {
  readonly ctrl: boolean;
  readonly alt: boolean;
  readonly shift: boolean;
  /** ⌘ on macOS, the Windows key elsewhere. */
  readonly meta: boolean;
}

/** Subset of `KeyboardEvent` the recorder needs. */
export interface KeyPress extends Modifiers {
  readonly code: string;
}

export type RejectReason = "needs_modifier" | "unsupported_key" | "reserved";

export type RecordResult =
  /** Only modifiers are held: keep listening and show them. */
  | { readonly kind: "pending"; readonly mods: Modifiers }
  /** Escape alone: stop recording, keep the current shortcut. */
  | { readonly kind: "cancel" }
  /** Tab alone: leave the recorder so keyboard users are never trapped. */
  | { readonly kind: "pass" }
  | { readonly kind: "ok"; readonly accelerator: string }
  | { readonly kind: "rejected"; readonly reason: RejectReason };

/** Parsed accelerator: modifiers as pressed on this platform plus one key code. */
export interface Combo {
  readonly mods: Modifiers;
  readonly code: string;
}

/** Localized names for the non-macOS display. */
export interface KeyLabels {
  readonly ctrl: string;
  readonly alt: string;
  readonly shift: string;
  readonly meta: string;
  readonly space: string;
  readonly delete: string;
}

const MODIFIER_CODES = new Set([
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "ShiftLeft",
  "ShiftRight",
  "CapsLock",
  "Fn",
  "FnLock",
]);

/** Named codes the native parser accepts verbatim, with their macOS glyph or plain label. */
const NAMED: Readonly<Record<string, { readonly mac: string; readonly other: string }>> = {
  Backquote: { mac: "`", other: "`" },
  Backslash: { mac: "\\", other: "\\" },
  BracketLeft: { mac: "[", other: "[" },
  BracketRight: { mac: "]", other: "]" },
  Comma: { mac: ",", other: "," },
  Equal: { mac: "=", other: "=" },
  Minus: { mac: "-", other: "-" },
  Period: { mac: ".", other: "." },
  Quote: { mac: "'", other: "'" },
  Semicolon: { mac: ";", other: ";" },
  Slash: { mac: "/", other: "/" },
  Space: { mac: "space", other: "space" },
  Enter: { mac: "↩", other: "Enter" },
  Tab: { mac: "⇥", other: "Tab" },
  Backspace: { mac: "⌫", other: "Backspace" },
  Delete: { mac: "⌦", other: "delete" },
  Escape: { mac: "⎋", other: "Esc" },
  Insert: { mac: "Ins", other: "Ins" },
  Home: { mac: "↖", other: "Home" },
  End: { mac: "↘", other: "End" },
  PageUp: { mac: "⇞", other: "PgUp" },
  PageDown: { mac: "⇟", other: "PgDn" },
  ArrowUp: { mac: "↑", other: "↑" },
  ArrowDown: { mac: "↓", other: "↓" },
  ArrowLeft: { mac: "←", other: "←" },
  ArrowRight: { mac: "→", other: "→" },
  NumpadAdd: { mac: "Num +", other: "Num +" },
  NumpadSubtract: { mac: "Num -", other: "Num -" },
  NumpadMultiply: { mac: "Num *", other: "Num *" },
  NumpadDivide: { mac: "Num /", other: "Num /" },
  NumpadDecimal: { mac: "Num .", other: "Num ." },
  NumpadEqual: { mac: "Num =", other: "Num =" },
  NumpadEnter: { mac: "Num ↩", other: "Num Enter" },
};

/** Aliases of the native parser (upper case) -> code. */
const ALIASES: Readonly<Record<string, string>> = {
  "`": "Backquote",
  "\\": "Backslash",
  "[": "BracketLeft",
  "]": "BracketRight",
  ",": "Comma",
  "=": "Equal",
  "-": "Minus",
  ".": "Period",
  "'": "Quote",
  ";": "Semicolon",
  "/": "Slash",
  ESC: "Escape",
  UP: "ArrowUp",
  DOWN: "ArrowDown",
  LEFT: "ArrowLeft",
  RIGHT: "ArrowRight",
  NUMADD: "NumpadAdd",
  NUMPLUS: "NumpadAdd",
  NUMPADPLUS: "NumpadAdd",
  NUMSUBTRACT: "NumpadSubtract",
  NUMMULTIPLY: "NumpadMultiply",
  NUMDIVIDE: "NumpadDivide",
  NUMDECIMAL: "NumpadDecimal",
  NUMEQUAL: "NumpadEqual",
  NUMENTER: "NumpadEnter",
};

const F_KEY = /^F([1-9]|1\d|2[0-4])$/;

/** Canonical code for a key code from the browser, or `null` if it cannot be a hotkey. */
function supportedCode(code: string): string | null {
  if (/^Key[A-Z]$/.test(code) || /^Digit\d$/.test(code) || /^Numpad\d$/.test(code)) return code;
  if (F_KEY.test(code)) return code;
  return code in NAMED ? code : null;
}

/** Canonical code for a key token of an accelerator string, or `null`. */
function codeFromToken(token: string): string | null {
  const upper = token.toUpperCase();
  if (/^[A-Z]$/.test(upper)) return `Key${upper}`;
  if (/^\d$/.test(upper)) return `Digit${upper}`;
  if (/^KEY[A-Z]$/.test(upper)) return `Key${upper.slice(3)}`;
  if (/^DIGIT\d$/.test(upper)) return `Digit${upper.slice(5)}`;
  const numpad = /^NUM(?:PAD)?(\d)$/.exec(upper);
  if (numpad !== null) return `Numpad${numpad[1] ?? ""}`;
  if (F_KEY.test(upper)) return upper;
  const alias = ALIASES[upper];
  if (alias !== undefined) return alias;
  return Object.keys(NAMED).find((name) => name.toUpperCase() === upper) ?? null;
}

const NO_MODS: Modifiers = { ctrl: false, alt: false, shift: false, meta: false };

/**
 * Parses an accelerator such as `CmdOrCtrl+Shift+G` like the native parser does (case-insensitive,
 * modifiers first, exactly one key). `null` when it is not a single valid combination.
 */
export function parseAccelerator(accelerator: string, mac: boolean): Combo | null {
  const tokens = accelerator.split("+").map((token) => token.trim());
  if (tokens.length === 0 || tokens.some((token) => token === "")) return null;
  let mods = NO_MODS;
  let code: string | null = null;
  for (const token of tokens) {
    if (code !== null) return null;
    switch (token.toUpperCase()) {
      case "OPTION":
      case "ALT":
        mods = { ...mods, alt: true };
        break;
      case "CONTROL":
      case "CTRL":
        mods = { ...mods, ctrl: true };
        break;
      case "COMMAND":
      case "CMD":
      case "SUPER":
        mods = { ...mods, meta: true };
        break;
      case "SHIFT":
        mods = { ...mods, shift: true };
        break;
      case "COMMANDORCONTROL":
      case "COMMANDORCTRL":
      case "CMDORCTRL":
      case "CMDORCONTROL":
        mods = mac ? { ...mods, meta: true } : { ...mods, ctrl: true };
        break;
      default:
        code = codeFromToken(token);
        if (code === null) return null;
    }
  }
  return code === null ? null : { mods, code };
}

/** Key token for the accelerator string. */
function keyToken(code: string): string {
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  return code;
}

/**
 * Accelerator for a combination. The platform's main modifier (⌘ on macOS, Ctrl elsewhere) is
 * written as `CmdOrCtrl`, so the suggested default and exported settings read the same everywhere.
 */
export function toAccelerator(combo: Combo, mac: boolean): string {
  const { mods } = combo;
  const parts: string[] = [];
  if (mac ? mods.meta : mods.ctrl) parts.push("CmdOrCtrl");
  if (mac && mods.ctrl) parts.push("Ctrl");
  if (!mac && mods.meta) parts.push("Super");
  if (mods.alt) parts.push("Alt");
  if (mods.shift) parts.push("Shift");
  parts.push(keyToken(combo.code));
  return parts.join("+");
}

/** Same combination on this platform, however the two strings are spelled. */
export function sameShortcut(a: string | null, b: string | null, mac: boolean): boolean {
  if (a === null || b === null) return a === b;
  const left = parseAccelerator(a, mac);
  const right = parseAccelerator(b, mac);
  if (left === null || right === null) return a.trim() === b.trim();
  return toAccelerator(left, mac) === toAccelerator(right, mac);
}

/** Combinations the system or every app already uses; a global hotkey there would break them. */
const RESERVED_MAC = [
  "Cmd+Q",
  "Cmd+W",
  "Cmd+H",
  "Cmd+M",
  "Cmd+Tab",
  "Cmd+Shift+Tab",
  "Cmd+`",
  "Cmd+Space",
  "Ctrl+Space",
  "Cmd+Alt+Space",
  "Cmd+,",
  "Cmd+A",
  "Cmd+C",
  "Cmd+V",
  "Cmd+X",
  "Cmd+Z",
  "Cmd+Shift+Z",
  "Cmd+S",
  "Cmd+F",
  "Cmd+N",
  "Cmd+O",
  "Cmd+P",
  "Cmd+T",
  "Cmd+Shift+3",
  "Cmd+Shift+4",
  "Cmd+Shift+5",
  "Cmd+Alt+Escape",
  "Cmd+Ctrl+Q",
  "Cmd+Ctrl+F",
];

const RESERVED_OTHER = [
  "Ctrl+A",
  "Ctrl+C",
  "Ctrl+V",
  "Ctrl+X",
  "Ctrl+Y",
  "Ctrl+Z",
  "Ctrl+S",
  "Ctrl+F",
  "Ctrl+N",
  "Ctrl+O",
  "Ctrl+P",
  "Ctrl+T",
  "Ctrl+W",
  "Ctrl+Escape",
  "Ctrl+Shift+Escape",
  "Ctrl+Alt+Delete",
  "Alt+F4",
  "Alt+Tab",
  "Alt+Shift+Tab",
  "Alt+Space",
  "Super+L",
  "Super+D",
  "Super+E",
  "Super+R",
  "Super+Tab",
  "Super+Shift+S",
];

function reserved(combo: Combo, mac: boolean): boolean {
  const accelerator = toAccelerator(combo, mac);
  return (mac ? RESERVED_MAC : RESERVED_OTHER).some((entry) => {
    const parsed = parseAccelerator(entry, mac);
    return parsed !== null && toAccelerator(parsed, mac) === accelerator;
  });
}

/**
 * Turns one key press in the recorder into the next step. A shortcut needs ⌘, ⌃ or ⌥ (Ctrl, Alt
 * or the Windows key elsewhere) unless the key is a function key; Shift alone would swallow
 * capital letters everywhere.
 */
export function recordKey(press: KeyPress, mac: boolean): RecordResult {
  const mods: Modifiers = {
    ctrl: press.ctrl,
    alt: press.alt,
    shift: press.shift,
    meta: press.meta,
  };
  if (MODIFIER_CODES.has(press.code)) return { kind: "pending", mods };
  const plain = !mods.ctrl && !mods.alt && !mods.shift && !mods.meta;
  if (plain && press.code === "Escape") return { kind: "cancel" };
  // Tab and Shift+Tab keep moving focus, so the recorder never traps the keyboard.
  if (press.code === "Tab" && !mods.ctrl && !mods.alt && !mods.meta) return { kind: "pass" };
  const code = supportedCode(press.code);
  if (code === null) return { kind: "rejected", reason: "unsupported_key" };
  const combo: Combo = { mods, code };
  if (!F_KEY.test(code) && !mods.ctrl && !mods.alt && !mods.meta) {
    return { kind: "rejected", reason: "needs_modifier" };
  }
  if (reserved(combo, mac)) return { kind: "rejected", reason: "reserved" };
  return { kind: "ok", accelerator: toAccelerator(combo, mac) };
}

function keyLabel(code: string, mac: boolean, labels: KeyLabels): string {
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  if (code.startsWith("Numpad") && /\d$/.test(code)) return `Num ${code.slice(6)}`;
  const named = NAMED[code];
  if (named === undefined) return code;
  const text = mac ? named.mac : named.other;
  if (text === "space") return labels.space;
  if (text === "delete") return labels.delete;
  return text;
}

/**
 * Display tokens, one per key cap: macOS symbols in Apple's order ⌃⌥⇧⌘, elsewhere localized
 * names in the order Win, Ctrl, Alt, Shift. Modifiers alone (while recording) give no key token.
 */
export function displayTokens(
  mods: Modifiers,
  code: string | null,
  mac: boolean,
  labels: KeyLabels,
): string[] {
  const tokens: string[] = [];
  if (mac) {
    if (mods.ctrl) tokens.push("⌃");
    if (mods.alt) tokens.push("⌥");
    if (mods.shift) tokens.push("⇧");
    if (mods.meta) tokens.push("⌘");
  } else {
    if (mods.meta) tokens.push(labels.meta);
    if (mods.ctrl) tokens.push(labels.ctrl);
    if (mods.alt) tokens.push(labels.alt);
    if (mods.shift) tokens.push(labels.shift);
  }
  if (code !== null) tokens.push(keyLabel(code, mac, labels));
  return tokens;
}

/** One-line text: `⌘⇧G` on macOS, `Ctrl+Shift+G` elsewhere; the raw string if unparsable. */
export function formatShortcut(accelerator: string, mac: boolean, labels: KeyLabels): string {
  const combo = parseAccelerator(accelerator, mac);
  if (combo === null) return accelerator;
  return displayTokens(combo.mods, combo.code, mac, labels).join(mac ? "" : "+");
}

/** True on macOS (WebKit reports `MacIntel` even on Apple silicon). */
export function isMacPlatform(platform: string): boolean {
  return platform.toLowerCase().includes("mac");
}
