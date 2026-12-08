// Shortcut sheet (#204): the registry of src/ui/shortcuts.ts as grouped rows of key caps, plus
// the live search. Pure, so the tests need no DOM; texts come in through `SheetText`.

import {
  chordActive,
  chordsOf,
  orchestratorOnly,
  SHORTCUT_IDS,
  SHORTCUTS,
  type Chord,
  type ShortcutGroup,
  type ShortcutId,
} from "../../ui/shortcuts";
import { displayTokens, parseAccelerator, type KeyLabels } from "../settings/shortcut";

/** The global shortcut from the settings: bound by the operating system, not by a key handler. */
export const APP_TOGGLE = "app.toggle";

export type SheetRowId = ShortcutId | typeof APP_TOGGLE;

/** Localized key names for Windows and Linux; macOS uses symbols. */
export interface SheetKeyLabels extends KeyLabels {
  readonly enter: string;
  readonly escape: string;
  readonly home: string;
  readonly end: string;
}

export interface SheetText {
  readonly group: (group: ShortcutGroup) => string;
  readonly row: (id: SheetRowId) => string;
  readonly keys: SheetKeyLabels;
}

interface SheetRow {
  readonly id: SheetRowId;
  readonly label: string;
  /** Alternatives; each one is the caps pressed together. */
  readonly combos: readonly (readonly string[])[];
}

export interface SheetGroup {
  readonly id: ShortcutGroup;
  readonly title: string;
  readonly rows: readonly SheetRow[];
}

export interface SheetInput {
  readonly mac: boolean;
  /** Orchestrator mode shows the chat tab and its digit. */
  readonly orchestrator: boolean;
  /** Accelerator of the global shortcut, `null` when none is set. */
  readonly globalShortcut: string | null;
  /** Setting "Single-key shortcuts" (#1045): off drops the plain keys it switches off. */
  readonly singleKeys: boolean;
  readonly text: SheetText;
}

const GROUP_ORDER: readonly ShortcutGroup[] = [
  "general",
  "tabs",
  "lists",
  "sidebar",
  "search",
  "question",
  "session",
];

const ARROWS: Readonly<Record<string, string>> = {
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
};

function keyCap(chord: Chord, mac: boolean, keys: SheetKeyLabels): string {
  const arrow = ARROWS[chord.key];
  if (arrow !== undefined) return arrow;
  switch (chord.key) {
    case "Enter":
      return mac ? "↩" : keys.enter;
    case "Escape":
      return mac ? "esc" : keys.escape;
    case "Home":
      return keys.home;
    case "End":
      return keys.end;
  }
  // Letters as printed on the key once a modifier is involved; alone they are typed lower case.
  return chord.mod === undefined ? chord.key : chord.key.toUpperCase();
}

/** Caps of one chord: `⇧ ⌘ D` on macOS, `Ctrl Shift D` elsewhere. */
export function chordCaps(chord: Chord, mac: boolean, keys: SheetKeyLabels): string[] {
  const caps: string[] = [];
  const mod = chord.mod !== undefined;
  if (mac) {
    if (chord.shift === true) caps.push("⇧");
    if (mod) caps.push("⌘");
  } else {
    if (mod) caps.push(keys.ctrl);
    if (chord.shift === true) caps.push(keys.shift);
  }
  caps.push(keyCap(chord, mac, keys));
  return caps;
}

function globalRow(input: SheetInput): SheetRow | null {
  if (input.globalShortcut === null) return null;
  const combo = parseAccelerator(input.globalShortcut, input.mac);
  if (combo === null) return null;
  return {
    id: APP_TOGGLE,
    label: input.text.row(APP_TOGGLE),
    combos: [displayTokens(combo.mods, combo.code, input.mac, input.text.keys)],
  };
}

/** Every registered shortcut that is active in this mode and setting, grouped in a fixed order. */
export function shortcutSheet(input: SheetInput): SheetGroup[] {
  const { mac, text } = input;
  const visible = SHORTCUT_IDS.filter((id) => input.orchestrator || !orchestratorOnly(id));
  const global = globalRow(input);
  return GROUP_ORDER.map((group) => {
    const rows: SheetRow[] = visible
      .filter((id) => SHORTCUTS[id].group === group)
      .map((id) => ({
        id,
        label: text.row(id),
        combos: chordsOf(id, mac)
          .filter((chord) => chordActive(chord, input.singleKeys))
          .map((chord) => chordCaps(chord, mac, text.keys)),
      }))
      .filter((row) => row.combos.length > 0);
    if (group === "general" && global !== null) rows.unshift(global);
    return { id: group, title: text.group(group), rows };
  }).filter((group) => group.rows.length > 0);
}

function fold(text: string): string {
  return text.toLocaleLowerCase().normalize("NFKD").replace(/\p{M}/gu, "");
}

/**
 * Rows whose label, group or keys contain every word of `query` (case and accents ignored);
 * groups without a match drop out. An empty query keeps everything.
 */
export function filterSheet(groups: readonly SheetGroup[], query: string): SheetGroup[] {
  const words = fold(query)
    .split(/\s+/)
    .filter((word) => word !== "");
  if (words.length === 0) return [...groups];
  return groups
    .map((group) => ({
      ...group,
      rows: group.rows.filter((row) => {
        const haystack = fold(
          [group.title, row.label, ...row.combos.map((caps) => caps.join(" "))].join(" "),
        );
        return words.every((word) => haystack.includes(word));
      }),
    }))
    .filter((group) => group.rows.length > 0);
}
