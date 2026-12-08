import { describe, expect, it } from "vitest";
import {
  APP_TOGGLE,
  chordCaps,
  filterSheet,
  shortcutSheet,
  type SheetKeyLabels,
  type SheetText,
} from "../views/shortcuts/model";
import {
  BINDINGS,
  chordsOf,
  matchShortcut,
  setSingleKeyShortcuts,
  SHORTCUT_IDS,
  SHORTCUTS,
  type Chord,
  type KeyInput,
  type Scope,
  type ShortcutId,
} from "./shortcuts";

const SCOPES = Object.keys(BINDINGS) as Scope[];

function press(key: string, mods: Partial<KeyInput> = {}): KeyInput {
  return { key, code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods };
}

/** The event a chord produces on the given platform. */
function eventFor(chord: Chord, mac: boolean): KeyInput {
  return press(chord.key, {
    code: chord.code ?? "",
    metaKey: chord.mod === "meta" || (chord.mod === "mod" && mac),
    ctrlKey: chord.mod === "mod" && !mac,
    shiftKey: chord.shift === true,
  });
}

const KEYS: SheetKeyLabels = {
  ctrl: "Ctrl",
  alt: "Alt",
  shift: "Shift",
  meta: "Win",
  space: "Space",
  delete: "Del",
  enter: "Enter",
  escape: "Esc",
  home: "Home",
  end: "End",
};

const TEXT: SheetText = { group: (group) => `G:${group}`, row: (id) => `R:${id}`, keys: KEYS };

function sheetIds(input: {
  mac: boolean;
  orchestrator: boolean;
  globalShortcut: string | null;
  singleKeys?: boolean;
}) {
  return shortcutSheet({ singleKeys: true, ...input, text: TEXT }).flatMap((group) =>
    group.rows.map((row) => row.id),
  );
}

describe("shortcut registry", () => {
  it("binds every listed shortcut and lists every bound one", () => {
    const bound = new Set<ShortcutId>(SCOPES.flatMap((scope) => [...BINDINGS[scope]]));
    expect([...bound].sort()).toEqual([...SHORTCUT_IDS].sort());
    for (const mac of [true, false]) {
      expect(new Set(sheetIds({ mac, orchestrator: true, globalShortcut: null }))).toEqual(
        new Set(SHORTCUT_IDS),
      );
    }
  });

  it("matches every chord to its id in each scope that binds it, on both platforms", () => {
    for (const mac of [true, false]) {
      for (const scope of SCOPES) {
        for (const id of BINDINGS[scope]) {
          for (const chord of chordsOf(id, mac)) {
            const typing = chord.typing === true;
            expect(matchShortcut(eventFor(chord, mac), scope, { mac, typing })).toBe(id);
          }
        }
      }
    }
  });

  it("keeps the old key rules of the search, the help menu and the window mode", () => {
    const ctx = (typing: boolean, mac = false) => ({ mac, typing });
    // Search: "/" outside fields, Cmd/Ctrl+F everywhere, never with Shift or Alt.
    expect(matchShortcut(press("/"), "search", ctx(false))).toBe("search.focus");
    expect(matchShortcut(press("/"), "search", ctx(true))).toBeNull();
    expect(matchShortcut(press("f", { metaKey: true }), "search", ctx(true))).toBe("search.focus");
    expect(matchShortcut(press("F", { ctrlKey: true }), "search", ctx(false))).toBe("search.focus");
    expect(matchShortcut(press("f", { ctrlKey: true, shiftKey: true }), "search", ctx(false))).toBe(
      null,
    );
    expect(matchShortcut(press("f", { metaKey: true, altKey: true }), "search", ctx(false))).toBe(
      null,
    );
    // Help menu: Cmd-? on macOS, F1 elsewhere, also while typing.
    expect(matchShortcut(press("?", { metaKey: true }), "help", ctx(true, true))).toBe("help.menu");
    expect(matchShortcut(press("?", { ctrlKey: true }), "help", ctx(false, true))).toBeNull();
    expect(matchShortcut(press("F1"), "help", ctx(false, true))).toBeNull();
    expect(matchShortcut(press("F1"), "help", ctx(true))).toBe("help.menu");
    expect(matchShortcut(press("F1", { ctrlKey: true }), "help", ctx(false))).toBeNull();
    // Window mode: the physical D key with Cmd/Ctrl+Shift, whatever the layout types.
    const detach = { code: "KeyD", shiftKey: true };
    expect(matchShortcut(press("∂", { ...detach, metaKey: true }), "shell", ctx(true))).toBe(
      "window.detach",
    );
    expect(matchShortcut(press("D", { ...detach, ctrlKey: true }), "shell", ctx(false))).toBe(
      "window.detach",
    );
    expect(matchShortcut(press("d", { code: "KeyD", metaKey: true }), "shell", ctx(false))).toBe(
      null,
    );
  });

  it("leaves plain keys to text fields and modified keys to the system", () => {
    const ctx = { mac: false, typing: false };
    expect(matchShortcut(press("1"), "shell", { ...ctx, typing: true })).toBeNull();
    expect(matchShortcut(press("1", { metaKey: true }), "shell", ctx)).toBeNull();
    expect(matchShortcut(press("j", { altKey: true }), "list", ctx)).toBeNull();
    expect(matchShortcut(press("J", { shiftKey: true }), "list", ctx)).toBeNull();
    expect(matchShortcut(press("?"), "sheet", { ...ctx, typing: true })).toBeNull();
    expect(matchShortcut(press("?", { shiftKey: true }), "sheet", ctx)).toBe("help.sheet");
    expect(matchShortcut(press("r"), "detail", { ...ctx, typing: true })).toBeNull();
    expect(matchShortcut(press("Escape"), "detail", { ...ctx, typing: true })).toBe("detail.back");
    expect(
      matchShortcut(press("Enter", { ctrlKey: true }), "detail", { ...ctx, typing: true }),
    ).toBe("detail.send");
    expect(matchShortcut(press("Enter"), "detail", ctx)).toBeNull();
  });

  it("never gives two shortcuts of one scope the same chord", () => {
    for (const mac of [true, false]) {
      for (const scope of SCOPES) {
        const seen = new Map<string, ShortcutId>();
        for (const id of BINDINGS[scope]) {
          for (const chord of chordsOf(id, mac)) {
            const key = JSON.stringify([chord.key, chord.code, chord.mod, chord.shift]);
            expect(seen.get(key) ?? id).toBe(id);
            seen.set(key, id);
          }
        }
      }
    }
  });
});

describe("shortcut sheet", () => {
  it("shows the chat tab only in orchestrator mode and the global shortcut only when set", () => {
    const direct = sheetIds({ mac: true, orchestrator: false, globalShortcut: null });
    expect(direct).not.toContain("tab.chat");
    expect(direct).not.toContain(APP_TOGGLE);
    const withGlobal = sheetIds({ mac: true, orchestrator: false, globalShortcut: "Alt+Space" });
    expect(withGlobal[0]).toBe(APP_TOGGLE);
    expect(sheetIds({ mac: true, orchestrator: false, globalShortcut: "nonsense+" })).not.toContain(
      APP_TOGGLE,
    );
  });

  it("groups in a fixed order", () => {
    const groups = shortcutSheet({
      mac: false,
      orchestrator: true,
      globalShortcut: null,
      singleKeys: true,
      text: TEXT,
    });
    expect(groups.map((group) => group.id)).toEqual([
      "general",
      "tabs",
      "lists",
      "sidebar",
      "search",
      "question",
      "session",
    ]);
  });

  it("uses symbols on macOS and key names elsewhere", () => {
    const detach = chordsOf("window.detach", true)[0];
    const send = chordsOf("detail.send", false)[0];
    expect(detach && chordCaps(detach, true, KEYS)).toEqual(["⇧", "⌘", "D"]);
    expect(detach && chordCaps(detach, false, KEYS)).toEqual(["Ctrl", "Shift", "D"]);
    expect(send && chordCaps(send, true, KEYS)).toEqual(["⌘", "↩"]);
    expect(send && chordCaps(send, false, KEYS)).toEqual(["Ctrl", "Enter"]);
    expect(chordCaps({ key: "ArrowDown" }, false, KEYS)).toEqual(["↓"]);
    expect(chordCaps({ key: "j" }, true, KEYS)).toEqual(["j"]);
    const help = (mac: boolean) =>
      shortcutSheet({
        mac,
        orchestrator: false,
        globalShortcut: null,
        singleKeys: true,
        text: TEXT,
      })
        .flatMap((group) => group.rows)
        .find((row) => row.id === "help.menu")?.combos;
    expect(help(true)).toEqual([["⌘", "?"]]);
    expect(help(false)).toEqual([["F1"]]);
  });

  it("filters live by label, group or key, every word, ignoring case and accents", () => {
    const text: SheetText = {
      ...TEXT,
      row: (id) => (id === "detail.send" ? "Antwort senden" : `R:${id}`),
      group: (group) => (group === "question" ? "Frage" : `G:${group}`),
    };
    const groups = shortcutSheet({
      mac: true,
      orchestrator: false,
      globalShortcut: null,
      singleKeys: true,
      text,
    });
    const ids = (query: string) =>
      filterSheet(groups, query).flatMap((group) => group.rows.map((row) => row.id));
    expect(ids("")).toHaveLength(groups.flatMap((group) => group.rows).length);
    expect(ids("ANTWORT")).toEqual(["detail.send"]);
    expect(ids("frage ↩")).toEqual(["detail.send"]);
    expect(ids("fráge senden")).toEqual(["detail.send"]);
    expect(ids("zzz")).toEqual([]);
    expect(filterSheet(groups, "antwort").map((group) => group.id)).toEqual(["question"]);
  });
});

describe("single-key shortcuts setting (#1045, WCAG 2.1.4)", () => {
  const off = (fn: () => void) => {
    setSingleKeyShortcuts(false);
    try {
      fn();
    } finally {
      setSingleKeyShortcuts(undefined);
    }
  };
  const context = { mac: true, typing: false };

  it("marks exactly the plain keys that act beyond the focused control", () => {
    const marked = SHORTCUT_IDS.flatMap((id) =>
      chordsOf(id, true)
        .filter((chord) => chord.singleKey === true)
        .map((chord) => `${id}:${chord.key}`),
    );
    expect(marked.sort()).toEqual(
      [
        "help.sheet:?",
        "tab.home:1",
        "tab.dashboard:2",
        "tab.questions:3",
        "tab.chat:4",
        "search.focus:/",
        "detail.reply:r",
        "detail.open:o",
        "detail.copyPrompt:k",
      ].sort(),
    );
    for (const id of SHORTCUT_IDS) {
      for (const chord of chordsOf(id, false)) {
        if (chord.singleKey === true) expect(chord.mod, id).toBeUndefined();
      }
    }
    expect(SHORTCUTS["help.sheet"].group).toBe("general");
  });

  it("switched off, ?, the digits, / and r/o/k do nothing", () => {
    off(() => {
      expect(matchShortcut(press("?", { shiftKey: true }), "sheet", context)).toBeNull();
      for (const key of ["1", "2", "3", "4"]) {
        expect(matchShortcut(press(key), "shell", context)).toBeNull();
      }
      expect(matchShortcut(press("/"), "search", context)).toBeNull();
      for (const key of ["r", "o", "k"]) {
        expect(matchShortcut(press(key), "detail", context)).toBeNull();
      }
    });
    expect(matchShortcut(press("2"), "shell", context)).toBe("tab.dashboard");
    expect(matchShortcut(press("o"), "detail", context)).toBe("detail.open");
  });

  it("switched off, list navigation and the shortcuts with a modifier stay", () => {
    off(() => {
      expect(matchShortcut(press("j"), "list", context)).toBe("list.next");
      expect(matchShortcut(press("k"), "list", context)).toBe("list.prev");
      expect(matchShortcut(press("ArrowDown"), "grid", context)).toBe("list.next");
      expect(matchShortcut(press("f", { code: "KeyF" }), "sidebar", context)).toBe(
        "sidebar.favorite",
      );
      expect(matchShortcut(press("f", { metaKey: true }), "search", context)).toBe("search.focus");
      expect(matchShortcut(press("Escape"), "detail", context)).toBe("detail.back");
      expect(matchShortcut(press("?", { metaKey: true }), "help", context)).toBe("help.menu");
    });
  });

  it("the sheet drops the keys it switched off and keeps the rest", () => {
    const ids = sheetIds({
      mac: true,
      orchestrator: true,
      globalShortcut: null,
      singleKeys: false,
    });
    for (const id of ["help.sheet", "tab.home", "tab.chat", "detail.reply", "detail.open"]) {
      expect(ids).not.toContain(id);
    }
    expect(ids).toContain("list.next");
    const search = shortcutSheet({
      mac: true,
      orchestrator: false,
      globalShortcut: null,
      singleKeys: false,
      text: TEXT,
    })
      .flatMap((group) => group.rows)
      .find((row) => row.id === "search.focus")?.combos;
    expect(search).toEqual([["⌘", "F"]]);
  });
});
