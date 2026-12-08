import { describe, expect, it } from "vitest";
import { matchShortcut } from "../../ui/shortcuts";
import {
  gridFor,
  holdKeysInTerminal,
  optionKeyBytes,
  type OptionContext,
  type OptionSide,
  MIN_COLS,
  MIN_ROWS,
  terminalKeyAction,
  terminalKeyBytes,
  type TerminalKeyInput,
} from "./terminal";

function key(k: string, mods: Partial<TerminalKeyInput> = {}): TerminalKeyInput {
  return { key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods };
}

const both = [true, false];

describe("terminal key bytes", () => {
  it("leaves Esc, Tab, Shift-Tab, the Ctrl keys, arrows and paging to the terminal", () => {
    for (const mac of both) {
      const plain = ["Escape", "Tab", "Backspace", "Enter", "ArrowUp", "ArrowDown", "Home", "End"];
      for (const k of [...plain, "PageUp", "PageDown"]) {
        expect(terminalKeyAction(key(k), mac, false)).toBe("agent");
        expect(terminalKeyBytes(key(k), mac)).toBeNull();
      }
      expect(terminalKeyBytes(key("Tab", { shiftKey: true }), mac)).toBeNull();
      for (const k of ["c", "d", "r", "l", "t", "o", "j"]) {
        expect(terminalKeyAction(key(k, { ctrlKey: true }), mac, false)).toBe("agent");
        expect(terminalKeyBytes(key(k, { ctrlKey: true }), mac)).toBeNull();
      }
      expect(terminalKeyAction(key("Enter", { altKey: true }), mac, false)).toBe("agent");
    }
    // Alt-Enter and Alt-Backspace on Windows/Linux: the terminal sends ESC CR and ESC DEL itself.
    expect(terminalKeyBytes(key("Enter", { altKey: true }), false)).toBeNull();
    expect(terminalKeyBytes(key("Backspace", { altKey: true }), false)).toBeNull();
  });

  it("sends Shift-Enter as a new line in the prompt (ESC CR)", () => {
    for (const mac of both) {
      expect(terminalKeyAction(key("Enter", { shiftKey: true }), mac, false)).toBe("agent");
      expect(terminalKeyBytes(key("Enter", { shiftKey: true }), mac)).toBe("\x1b\r");
    }
  });

  it("macOS: Cmd and Option chords edit the line the way the agents know", () => {
    expect(terminalKeyBytes(key("Backspace", { metaKey: true }), true)).toBe("\x15");
    expect(terminalKeyBytes(key("Delete", { metaKey: true }), true)).toBe("\x0b");
    expect(terminalKeyBytes(key("ArrowLeft", { metaKey: true }), true)).toBe("\x01");
    expect(terminalKeyBytes(key("ArrowRight", { metaKey: true }), true)).toBe("\x05");
    expect(terminalKeyBytes(key("ArrowLeft", { altKey: true }), true)).toBe("\x1bb");
    expect(terminalKeyBytes(key("ArrowRight", { altKey: true }), true)).toBe("\x1bf");
    expect(terminalKeyBytes(key("Delete", { altKey: true }), true)).toBe("\x1bd");
    expect(terminalKeyBytes(key("Backspace", { altKey: true }), true)).toBe("\x1b\x7f");
    expect(terminalKeyBytes(key("Enter", { altKey: true }), true)).toBe("\x1b\r");
    expect(terminalKeyBytes(key("Enter", { altKey: true, shiftKey: true }), true)).toBe("\x1b\r");
    // The Windows chord means nothing special on macOS.
    expect(terminalKeyBytes(key("Backspace", { ctrlKey: true }), true)).toBeNull();
  });

  it("Windows/Linux: Ctrl-Backspace deletes a word, the macOS chords do not apply", () => {
    expect(terminalKeyBytes(key("Backspace", { ctrlKey: true }), false)).toBe("\x17");
    expect(terminalKeyBytes(key("Backspace", { metaKey: true }), false)).toBeNull();
    expect(terminalKeyBytes(key("ArrowLeft", { altKey: true }), false)).toBeNull();
  });

  it("no app shortcut but leave, maximize and the clipboard takes a key from the agent", () => {
    for (const mac of both) {
      for (const k of ["k", "p", ",", "1", "f", "n", "w", "/"]) {
        for (const mods of [
          { ctrlKey: true },
          { altKey: true },
          { ctrlKey: true, shiftKey: true },
        ]) {
          expect(terminalKeyAction(key(k, mods), mac, false)).toBe("agent");
        }
      }
      expect(terminalKeyAction(key("Escape"), mac, false)).toBe("agent");
    }
  });
});

/** A keydown event as the browser dispatches it (real `Event`, real `stopPropagation`). */
function keydown(k: string, mods: Partial<TerminalKeyInput> = {}): Event {
  const event = new Event("keydown", { bubbles: true, cancelable: true });
  const code = /^[a-z]$/i.test(k) ? `Key${k.toUpperCase()}` : "";
  Object.assign(event, { ...key(k, mods), code });
  return event;
}

/**
 * The terminal's text field with the key guard, and what reaches the page above it: the shell's
 * window handler (detach, settings, halt, tabs) and the session view's own keys.
 */
function terminalOnPage(mac: boolean) {
  const input = new EventTarget();
  const reached: string[] = [];
  const release = holdKeysInTerminal(input, mac, () => false);
  // Registered after the guard: the event leaves the text field here, unless it was stopped.
  input.addEventListener("keydown", (event) => {
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- the DOM's record of stopPropagation, read where bubbling goes on
    if (event.cancelBubble) return;
    const keyEvent = event as unknown as KeyboardEvent;
    const shell = matchShortcut(keyEvent, "shell", { mac, typing: true });
    const view = matchShortcut(keyEvent, "terminal", { mac, typing: true });
    reached.push(shell ?? view ?? "page");
  });
  return {
    press: (k: string, mods: Partial<TerminalKeyInput> = {}) => {
      reached.length = 0;
      input.dispatchEvent(keydown(k, mods));
      return [...reached];
    },
    release,
  };
}

describe("terminal key guard", () => {
  it("Windows/Linux: no app shortcut fires from inside the terminal", () => {
    const page = terminalOnPage(false);
    expect(
      matchShortcut(
        keydown("d", { ctrlKey: true, shiftKey: true }) as unknown as KeyboardEvent,
        "shell",
        { mac: false, typing: true },
      ),
    ).toBe("window.detach");
    for (const [k, mods] of [
      ["d", { ctrlKey: true, shiftKey: true }],
      ["a", { ctrlKey: true, shiftKey: true }],
      ["h", { ctrlKey: true, shiftKey: true }],
      [",", { ctrlKey: true }],
      ["c", { ctrlKey: true }],
      ["F1", {}],
      ["Escape", {}],
      ["1", {}],
    ] as const) {
      expect(page.press(k, mods)).toEqual([]);
    }
    expect(page.press("Escape", { shiftKey: true })).toEqual(["terminal.leave"]);
    expect(page.press("m", { ctrlKey: true, shiftKey: true })).toEqual(["terminal.maximize"]);
  });

  it("macOS: Ctrl chords are the agent's, Cmd chords stay the app's", () => {
    const page = terminalOnPage(true);
    expect(page.press("d", { ctrlKey: true, shiftKey: true })).toEqual([]);
    expect(page.press("c", { ctrlKey: true })).toEqual([]);
    expect(page.press("Escape")).toEqual([]);
    expect(page.press("d", { metaKey: true, shiftKey: true })).toEqual(["window.detach"]);
    expect(page.press(",", { metaKey: true })).toEqual(["settings.open"]);
    expect(page.press("Escape", { shiftKey: true })).toEqual(["terminal.leave"]);
    expect(page.press("m", { metaKey: true, shiftKey: true })).toEqual(["terminal.maximize"]);
  });

  it("lets every key through again once released", () => {
    const page = terminalOnPage(false);
    page.release();
    expect(page.press("d", { ctrlKey: true, shiftKey: true })).toEqual(["window.detach"]);
  });
});

/** Option plus the key at `code` that types `typed` on the layout (macOS). */
function option(typed: string, code: string, mods: Partial<TerminalKeyInput> = {}) {
  return { ...key(typed, { altKey: true, ...mods }), code };
}

/** A layout as the view learns it: the unmodified character per physical key. */
function layout(keys: Record<string, string>, side: OptionSide = "left"): OptionContext {
  return { base: (code) => keys[code], side };
}

// German: Y and Z swap places; Option types @ [ ] | { } \ there, ~ through a dead key.
const GERMAN = layout({ KeyY: "z", KeyZ: "y", KeyL: "l", KeyP: "p", Digit5: "5" });
const US = layout({ KeyP: "p", KeyB: "b", KeyT: "t" });

describe("Option on macOS", () => {
  it("is Meta for the agents' Option chords (US and German)", () => {
    for (const ctx of [US, GERMAN, undefined]) {
      expect(terminalKeyBytes(option("π", "KeyP"), true, ctx)).toBe("\x1bp");
      expect(terminalKeyBytes(option("†", "KeyT"), true, ctx)).toBe("\x1bt");
      expect(terminalKeyBytes(option("µ", "KeyM"), true, ctx)).toBe("\x1bm");
      expect(terminalKeyBytes(option("∫", "KeyB"), true, ctx)).toBe("\x1bb");
      expect(terminalKeyBytes(option("∏", "KeyP", { shiftKey: true }), true, ctx)).toBe("\x1bP");
    }
    // The key's own character on this layout: Option-Z on German is Meta-z (the key says Z).
    expect(terminalKeyBytes(option("Ω", "KeyY"), true, GERMAN)).toBe("\x1bz");
    expect(terminalKeyBytes(option("¥", "KeyY"), true, US)).toBe("\x1by");
  });

  it("types the layout's ASCII characters that need Option (German)", () => {
    expect(terminalKeyBytes(option("@", "KeyL"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("[", "Digit5"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("]", "Digit6"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("|", "Digit7"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("{", "Digit8"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("\\", "Digit7", { shiftKey: true }), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("}", "Digit9"), true, GERMAN)).toBeNull();
    // ~ is a dead key there (Option-N, then Space); a layout with a plain ~ chord types it.
    expect(terminalKeyBytes(option("Dead", "KeyN"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("~", "KeyN"), true, GERMAN)).toBeNull();
  });

  it("leaves dead keys, input methods and the right Option key alone", () => {
    expect(terminalKeyBytes(option("Dead", "KeyE"), true, US)).toBeNull();
    expect(terminalKeyBytes(option("Dead", "KeyU"), true, GERMAN)).toBeNull();
    expect(terminalKeyBytes(option("Process", "KeyP"), true, US)).toBeNull();
    // The right Option key types π, as in any text field.
    expect(terminalKeyBytes(option("π", "KeyP"), true, layout({}, "right"))).toBeNull();
    // ESC [ would start a control sequence: Option-[ keeps its character.
    expect(terminalKeyBytes(option("“", "BracketLeft"), true, US)).toBeNull();
    // Not a character key, or not macOS.
    expect(terminalKeyBytes(option("F5", "F5"), true, US)).toBeNull();
    expect(terminalKeyBytes(option("p", "KeyP"), false, US)).toBeNull();
    expect(optionKeyBytes(key("π", { altKey: true }), US)).toBeNull();
  });
});

describe("terminal grid", () => {
  const cell = { width: 7.8, height: 15 };

  it("fits whole cells, leaving room for the scroll bar", () => {
    expect(gridFor(800, 600, cell, 14)).toEqual({ cols: 100, rows: 40 });
    expect(gridFor(800, 600, cell, 0)).toEqual({ cols: 102, rows: 40 });
  });

  it("does not lose a column to layout rounding", () => {
    // 100 cells of 7.8 px are 780 px; a box of 780.4 px still takes all 100.
    expect(gridFor(780.4 + 14, 150.2, cell, 14)).toEqual({ cols: 100, rows: 10 });
    expect(gridFor(779 + 14, 149, cell, 14)).toEqual({ cols: 99, rows: 9 });
  });

  it("has no grid for a hidden, collapsed or unmeasured box", () => {
    expect(gridFor(0, 0, cell, 14)).toBeNull();
    expect(gridFor(MIN_COLS * cell.width + 14 - 1, 600, cell, 14)).toBeNull();
    expect(gridFor(800, MIN_ROWS * cell.height - 1, cell, 14)).toBeNull();
    expect(gridFor(800, 600, { width: 0, height: 15 }, 14)).toBeNull();
    expect(gridFor(800, 600, { width: Number.NaN, height: 15 }, 14)).toBeNull();
    expect(gridFor(MIN_COLS * cell.width + 14, MIN_ROWS * cell.height, cell, 14)).toEqual({
      cols: MIN_COLS,
      rows: MIN_ROWS,
    });
  });
});
