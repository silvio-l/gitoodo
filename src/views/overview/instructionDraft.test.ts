import { describe, expect, it } from "vitest";
import {
  clearInstructionDraft,
  loadInstructionDraft,
  saveInstructionDraft,
} from "./instructionDraft";
import type { DraftStorage } from "./taskDraft";

function store(): DraftStorage & { readonly data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => {
      data.set(k, v);
    },
    removeItem: (k) => {
      data.delete(k);
    },
  };
}

describe("instruction draft", () => {
  it("keeps the text per repo until it is cleared", () => {
    const s = store();
    saveInstructionDraft("a", "o/r1", "Rebase first", s);
    expect(loadInstructionDraft("a", "o/r1", s)).toBe("Rebase first");
    expect(loadInstructionDraft("a", "o/other", s)).toBeNull();
    clearInstructionDraft("a", "o/r1", s);
    expect(loadInstructionDraft("a", "o/r1", s)).toBeNull();
    expect(s.data.size).toBe(0);
  });

  it("survives a restart through storage", () => {
    const s = store();
    s.data.set("gitoodo.instructionDraft.a/o/r2", "Stop and ask");
    expect(loadInstructionDraft("a", "o/r2", s)).toBe("Stop and ask");
  });

  it("keeps no blank text", () => {
    const s = store();
    saveInstructionDraft("a", "o/r3", "Old", s);
    saveInstructionDraft("a", "o/r3", "  \n", s);
    expect(loadInstructionDraft("a", "o/r3", s)).toBeNull();
    expect(s.data.size).toBe(0);
  });

  it("still keeps the text when storage refuses it", () => {
    const s: DraftStorage = {
      getItem: () => null,
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => undefined,
    };
    saveInstructionDraft("a", "o/r4", "Keep me", s);
    expect(loadInstructionDraft("a", "o/r4", s)).toBe("Keep me");
    clearInstructionDraft("a", "o/r4", s);
  });
});
