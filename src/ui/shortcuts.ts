// Keyboard shortcuts of the app (#204): one registry that the key handlers match against and the
// shortcut sheet lists. A handler asks `matchShortcut` for the ids of its scope; the sheet shows
// every registered id. shortcuts.test.ts keeps both sides equal.

/** One key combination. */
export interface Chord {
  /** `KeyboardEvent.key`; letters lower case. */
  readonly key: string;
  /** Matches `KeyboardEvent.code` instead of `key`: the physical key, independent of the layout. */
  readonly code?: string;
  /** "mod": ⌘ on macOS or Ctrl (either is accepted); "meta": ⌘ only. Omitted: neither held. */
  readonly mod?: "mod" | "meta";
  /** true: Shift held, false: Shift not held, omitted: either (layouts need it for "?" or "/"). */
  readonly shift?: boolean;
  /** Also fires while a text field has focus. */
  readonly typing?: boolean;
  /**
   * A plain key that acts beyond the focused control (a view, the search field, the open
   * question): the setting "Single-key shortcuts" switches all of them off (#1045, WCAG 2.1.4).
   * Keys that only act on the focused list or row stay.
   */
  readonly singleKey?: true;
}

type Chords =
  readonly Chord[] | { readonly mac: readonly Chord[]; readonly other: readonly Chord[] };

export type ShortcutGroup =
  "general" | "tabs" | "lists" | "sidebar" | "search" | "question" | "session";

interface ShortcutDef {
  readonly group: ShortcutGroup;
  readonly chords: Chords;
  /** Only shown (and only active) in orchestrator mode. */
  readonly orchestrator?: true;
}

const ESC: Chord = { key: "Escape" };

export const SHORTCUTS = {
  "help.sheet": { group: "general", chords: [{ key: "?", singleKey: true }] },
  "help.menu": {
    group: "general",
    chords: {
      mac: [{ key: "?", mod: "meta", typing: true }],
      other: [{ key: "F1", typing: true }],
    },
  },
  // Jump palette (#1570): one field over repos, sessions, issues, questions, settings and actions.
  // On macOS only with ⌘; elsewhere a focused terminal keeps Ctrl+K for the agent (#944).
  "palette.open": {
    group: "general",
    chords: {
      mac: [{ key: "k", code: "KeyK", mod: "meta", typing: true }],
      other: [{ key: "k", code: "KeyK", mod: "mod", typing: true }],
    },
  },
  "window.detach": {
    group: "general",
    chords: [{ key: "d", code: "KeyD", mod: "mod", shift: true, typing: true }],
  },
  "agent.session": {
    group: "general",
    chords: [{ key: "a", code: "KeyA", mod: "mod", shift: true, typing: true }],
  },
  // The emergency stop: halts or resumes all orchestration.
  "halt.toggle": {
    group: "general",
    chords: [{ key: "h", code: "KeyH", mod: "mod", shift: true, typing: true }],
    orchestrator: true,
  },
  // Same action as "Settings…" (Cmd+,) in the macOS app menu, which takes the key first there.
  "settings.open": {
    group: "general",
    chords: {
      mac: [{ key: ",", mod: "meta", typing: true }],
      other: [{ key: ",", mod: "mod", typing: true }],
    },
  },
  "settings.back": { group: "general", chords: [ESC] },
  // Text size (#1079, WCAG 1.4.4): steps through the setting under Appearance, everywhere in the
  // app, the onboarding included. "=" and "+" both enlarge: layouts put "+" on its own key or on
  // Shift-"=". On macOS only with ⌘: Ctrl keys inside the terminal stay the agent's.
  "text.larger": {
    group: "general",
    chords: {
      mac: [
        { key: "=", mod: "meta", typing: true },
        { key: "+", mod: "meta", typing: true },
      ],
      other: [
        { key: "=", mod: "mod", typing: true },
        { key: "+", mod: "mod", typing: true },
      ],
    },
  },
  "text.smaller": {
    group: "general",
    chords: {
      mac: [{ key: "-", mod: "meta", typing: true }],
      other: [{ key: "-", mod: "mod", typing: true }],
    },
  },
  "text.reset": {
    group: "general",
    chords: {
      mac: [{ key: "0", mod: "meta", typing: true }],
      other: [{ key: "0", mod: "mod", typing: true }],
    },
  },
  "tab.home": { group: "tabs", chords: [{ key: "1", singleKey: true }] },
  "tab.dashboard": { group: "tabs", chords: [{ key: "2", singleKey: true }] },
  "tab.questions": { group: "tabs", chords: [{ key: "3", singleKey: true }] },
  "tab.chat": { group: "tabs", chords: [{ key: "4", singleKey: true }], orchestrator: true },
  // The board's subpages (#729) keep a history like a browser: back and forward through it.
  "board.back": { group: "tabs", chords: [{ key: "[", code: "BracketLeft", mod: "mod" }] },
  "board.forward": { group: "tabs", chords: [{ key: "]", code: "BracketRight", mod: "mod" }] },
  "list.next": { group: "lists", chords: [{ key: "ArrowDown" }, { key: "j" }] },
  "list.prev": { group: "lists", chords: [{ key: "ArrowUp" }, { key: "k" }] },
  "grid.right": { group: "lists", chords: [{ key: "ArrowRight" }, { key: "l" }] },
  "grid.left": { group: "lists", chords: [{ key: "ArrowLeft" }, { key: "h" }] },
  "list.first": { group: "lists", chords: [{ key: "Home" }] },
  "list.last": { group: "lists", chords: [{ key: "End" }] },
  // The focused issue in the queue, the issue list or its detail moves one priority up or down.
  "priority.raise": { group: "lists", chords: [{ key: "+" }], orchestrator: true },
  "priority.lower": { group: "lists", chords: [{ key: "-" }], orchestrator: true },
  // Repository sidebar (#758): keys on the focused row of the tree.
  "sidebar.favorite": { group: "sidebar", chords: [{ key: "f", code: "KeyF" }] },
  "sidebar.move": { group: "sidebar", chords: [{ key: "m", code: "KeyM" }] },
  "sidebar.rename": { group: "sidebar", chords: [{ key: "F2" }] },
  "sidebar.expandLevel": { group: "sidebar", chords: [{ key: "*" }] },
  "search.focus": {
    group: "search",
    chords: [
      { key: "f", mod: "mod", shift: false, typing: true },
      { key: "/", singleKey: true },
    ],
  },
  "search.clear": { group: "search", chords: [{ key: "Escape", typing: true }] },
  "detail.reply": { group: "question", chords: [{ key: "r", singleKey: true }] },
  "detail.send": { group: "question", chords: [{ key: "Enter", mod: "mod", typing: true }] },
  "detail.open": { group: "question", chords: [{ key: "o", singleKey: true }] },
  "detail.copyPrompt": { group: "question", chords: [{ key: "k", singleKey: true }] },
  "detail.back": { group: "question", chords: [{ key: "Escape", typing: true }] },
  // Session view (#944): inside the live terminal every key is the agent's, Shift-Esc leaves it;
  // outside it Esc goes back to all sessions.
  "terminal.leave": { group: "session", chords: [{ key: "Escape", shift: true, typing: true }] },
  "terminal.back": { group: "session", chords: [{ key: "Escape", shift: false }] },
  // Maximize (the terminal takes the window but a slim title bar); the same chord restores, also
  // from inside the terminal, where every other key is the agent's.
  "terminal.maximize": {
    group: "session",
    chords: [{ key: "m", code: "KeyM", mod: "mod", shift: true, typing: true }],
  },
} as const satisfies Readonly<Record<string, ShortcutDef>>;

export type ShortcutId = keyof typeof SHORTCUTS;

export const SHORTCUT_IDS = Object.keys(SHORTCUTS) as ShortcutId[];

/** The ids each key handler binds, in the order it checks them. */
export const BINDINGS = {
  /** Shell: window mode, tabs, opening and leaving the settings. */
  shell: [
    "window.detach",
    "halt.toggle",
    "settings.open",
    "tab.home",
    "tab.dashboard",
    "tab.questions",
    "tab.chat",
    "settings.back",
  ],
  /** Text size, installed once for the whole page (`textSize.ts`). */
  textSize: ["text.larger", "text.smaller", "text.reset"],
  /** Board: back and forward through the visited subpages (#729). */
  board: ["board.back", "board.forward"],
  /** Footer help menu. */
  help: ["help.menu"],
  /** Shortcut sheet provider. */
  sheet: ["help.sheet"],
  /** Jump palette provider (#1570). */
  palette: ["palette.open"],
  /** Lists of rows (questions). */
  list: ["list.next", "list.prev", "list.first", "list.last"],
  /** Grids of buttons (overview table). */
  grid: ["list.next", "list.prev", "list.first", "list.last", "grid.right", "grid.left"],
  /** An issue row of the queue or the issue list, and the issue's detail. */
  priority: ["priority.raise", "priority.lower"],
  /** Repository sidebar: the focused row (#758). */
  sidebar: ["sidebar.favorite", "sidebar.move", "sidebar.rename", "sidebar.expandLevel"],
  /** Overview: focus the search field. */
  search: ["search.focus"],
  /** Inside the search field. */
  searchField: ["search.clear"],
  /** Question detail. */
  detail: ["detail.send", "detail.back", "detail.reply", "detail.open", "detail.copyPrompt"],
  /** Agent session host: opens the session of the focused repo (#433). */
  agentSession: ["agent.session"],
  /** Detail of a question that is gone. */
  detailMissing: ["detail.back"],
  /** Comment field of the repo page's item view (#492): the same send chord as the detail. */
  composer: ["detail.send"],
  /** Session view with the live terminal (#944). */
  terminal: ["terminal.leave", "terminal.maximize", "terminal.back"],
} as const satisfies Readonly<Record<string, readonly ShortcutId[]>>;

export type Scope = keyof typeof BINDINGS;

/** Subset of `KeyboardEvent` the matcher reads. */
export type KeyInput = Pick<
  KeyboardEvent,
  "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey"
>;

export function chordsOf(id: ShortcutId, mac: boolean): readonly Chord[] {
  const chords: Chords = SHORTCUTS[id].chords;
  if ("mac" in chords) return mac ? chords.mac : chords.other;
  return chords;
}

/** Whether `id` only exists in orchestrator mode (the chat tab). */
export function orchestratorOnly(id: ShortcutId): boolean {
  const def: ShortcutDef = SHORTCUTS[id];
  return def.orchestrator === true;
}

// Setting "Single-key shortcuts" (#1045): on unless the stored settings say otherwise.
let singleKeys = true;
const listeners = new Set<() => void>();

/** Applies the stored setting; `undefined` (older settings file) means on. */
export function setSingleKeyShortcuts(on: boolean | undefined): void {
  const next = on !== false;
  if (next === singleKeys) return;
  singleKeys = next;
  for (const listener of listeners) listener();
}

/** Whether the plain keys marked `singleKey` are active. */
export function singleKeyShortcuts(): boolean {
  return singleKeys;
}

/** Calls `listener` whenever the setting changes; returns the unsubscribe. */
export function subscribeSingleKeyShortcuts(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether `chord` is active under the setting "Single-key shortcuts". */
export function chordActive(chord: Chord, singleKeysOn: boolean): boolean {
  return singleKeysOn || chord.singleKey !== true;
}

/** Whether `event` presses `chord`. Alt never matches: it types characters on many layouts. */
function chordMatches(chord: Chord, event: KeyInput, typing: boolean): boolean {
  if (event.altKey) return false;
  if (!chordActive(chord, singleKeys)) return false;
  if (typing && chord.typing !== true) return false;
  const { metaKey: meta, ctrlKey: ctrl } = event;
  if (chord.mod === undefined) {
    if (meta || ctrl) return false;
  } else if (chord.mod === "meta") {
    if (!meta || ctrl) return false;
  } else if (!meta && !ctrl) return false;
  if (chord.shift !== undefined && chord.shift !== event.shiftKey) return false;
  if (chord.code !== undefined) return event.code === chord.code;
  // With ⌘/Ctrl, Caps Lock may report an upper-case letter.
  return chord.mod === undefined
    ? event.key === chord.key
    : event.key.toLowerCase() === chord.key.toLowerCase();
}

export interface MatchContext {
  readonly mac: boolean;
  /** Whether a text field has focus (see `isTypingTarget`). */
  readonly typing: boolean;
}

/** The first id of `scope` that `event` presses, or `null`. */
export function matchShortcut<S extends Scope>(
  event: KeyInput,
  scope: S,
  context: MatchContext,
): (typeof BINDINGS)[S][number] | null {
  const ids: readonly (typeof BINDINGS)[S][number][] = BINDINGS[scope];
  for (const id of ids) {
    if (chordsOf(id, context.mac).some((chord) => chordMatches(chord, event, context.typing))) {
      return id;
    }
  }
  return null;
}

/** Whether keys pressed in `target` type text, so plain letters must not act as shortcuts. */
export function isTypingTarget(target: EventTarget | null): boolean {
  if (typeof HTMLElement === "undefined" || !(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

/** Digit shortcuts follow the tab order: the id that shows `tab`. */
export const TAB_SHORTCUTS = {
  // The overview leads; "All repositories" (#880) keeps the board's id.
  "tab.home": "home",
  "tab.dashboard": "dashboard",
  "tab.questions": "questions",
  "tab.chat": "chat",
} as const satisfies Partial<Record<ShortcutId, string>>;
