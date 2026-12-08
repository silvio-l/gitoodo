import { describe, expect, it } from "vitest";
import type { InterviewRound } from "../../core/api";
import { START, sheetStep, type Sheet } from "./interviewModel";
import {
  INTERVIEW_STORE_VERSION,
  STORED_FILE_BUDGET,
  clearInterview,
  leaving,
  loadInterview,
  pausedCount,
  resumeRound,
  saveInterview,
  subscribeInterviews,
  worthKeeping,
  type PausedInterview,
} from "./interviewPause";
import type { DraftStorage } from "./taskDraft";
import type { TaskFile } from "./taskFiles";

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

const round: InterviewRound = {
  questions: [
    { text: "Who uses it?", why: "No audience yet.", options: ["Teams", "Solo"], recommended: 0 },
    { text: "Offline?", why: "", options: [], recommended: null },
  ],
  done: false,
  description: "",
  imagesUnseen: false,
};

/** An interview in its second round, one answer changed. */
function asking(): Sheet {
  let sheet = sheetStep(START, { type: "send", turns: [], finish: false });
  sheet = sheetStep(sheet, { type: "round", round });
  sheet = sheetStep(sheet, {
    type: "send",
    turns: [{ question: "Q", answer: "A" }],
    finish: false,
  });
  sheet = sheetStep(sheet, { type: "round", round });
  return sheetStep(sheet, { type: "answer", at: 1, change: { text: "Yes, it must" } });
}

const text: TaskFile = {
  id: "t1",
  name: "notes.md",
  size: 4,
  kind: "text",
  data: "aGkK",
  preview: null,
};
const image: TaskFile = {
  id: "i1",
  name: "sketch.png",
  size: 3,
  kind: "png",
  data: "AAAA",
  preview: "data:image/png;base64,AAAA",
};

function paused(sheet: Sheet, files: readonly TaskFile[] = []): PausedInterview {
  return { scope: "feature", idea: "A dark mode", sheet, files, lost: [], pausedAt: 1_700_000 };
}

let accounts = 0;
/** A fresh account per test: the store keeps entries in memory across calls. */
function account(): string {
  accounts += 1;
  return `acc${String(accounts)}`;
}

/** What a restart reads: the same storage, nothing in memory. */
function afterRestart(acc: string, s: DraftStorage): PausedInterview | null {
  const raw = s.getItem(`gitoodo.ideaInterview.${acc}/o/r`);
  clearInterview(acc, "o/r", null);
  if (raw !== null) s.setItem(`gitoodo.ideaInterview.${acc}/o/r`, raw);
  return loadInterview(acc, "o/r", s);
}

describe("paused interview storage", () => {
  it("keeps the sheet, the idea, the round's questions and answers across a restart", () => {
    const s = store();
    const acc = account();
    const sheet = asking();
    saveInterview(acc, "o/r", paused(sheet), s);
    const back = afterRestart(acc, s);
    expect(back).not.toBeNull();
    expect(back?.idea).toBe("A dark mode");
    expect(back?.scope).toBe("feature");
    expect(back?.pausedAt).toBe(1_700_000);
    expect(back?.sheet).toEqual(sheet);
    expect(back?.sheet.rounds).toBe(2);
    expect(pausedCount(sheet)).toBe(3);
  });

  it("keeps every file while the app runs, and text files but not images across a restart", () => {
    const s = store();
    const acc = account();
    saveInterview(acc, "o/r", paused(asking(), [text, image]), s);
    expect(loadInterview(acc, "o/r", s)?.files).toEqual([text, image]);
    const back = afterRestart(acc, s);
    expect(back?.files).toEqual([text]);
    expect(back?.lost).toEqual(["sketch.png"]);
  });

  it("keeps text files only within the budget and names the rest", () => {
    const s = store();
    const acc = account();
    const big: TaskFile = {
      ...text,
      id: "t2",
      name: "big.log",
      data: "x".repeat(STORED_FILE_BUDGET),
    };
    saveInterview(acc, "o/r", paused(asking(), [text, big]), s);
    const back = afterRestart(acc, s);
    expect(back?.files.map((f) => f.name)).toEqual(["notes.md"]);
    expect(back?.lost).toEqual(["big.log"]);
  });

  it("drops another version and broken data without a word, and removes it", () => {
    const s = store();
    const acc = account();
    const key = `gitoodo.ideaInterview.${acc}/o/r`;
    saveInterview(acc, "o/r", paused(asking()), s);
    const raw = JSON.parse(s.data.get(key) ?? "{}") as { v: unknown; sheet: object };
    expect(raw.v).toBe(INTERVIEW_STORE_VERSION);
    for (const bad of [
      JSON.stringify({ ...raw, v: INTERVIEW_STORE_VERSION + 1 }),
      JSON.stringify({ ...raw, v: undefined }),
      JSON.stringify({ ...raw, sheet: { ...raw.sheet, phase: { kind: "lost" } } }),
      JSON.stringify({ ...raw, sheet: { ...raw.sheet, turns: [{ question: 1 }] } }),
      "{not json",
      "null",
    ]) {
      clearInterview(acc, "o/r", null);
      s.data.set(key, bad);
      expect(loadInterview(acc, "o/r", s)).toBeNull();
      expect(s.data.has(key)).toBe(false);
    }
  });

  it("drops an asking phase whose answers do not match its questions", () => {
    const s = store();
    const acc = account();
    const key = `gitoodo.ideaInterview.${acc}/o/r`;
    saveInterview(acc, "o/r", paused(asking()), s);
    const raw = JSON.parse(s.data.get(key) ?? "{}") as { sheet: { phase: { answers: unknown[] } } };
    raw.sheet.phase.answers.pop();
    clearInterview(acc, "o/r", null);
    s.data.set(key, JSON.stringify(raw));
    expect(loadInterview(acc, "o/r", s)).toBeNull();
  });

  it("is kept per repository and gone after clearing", () => {
    const s = store();
    const acc = account();
    saveInterview(acc, "o/r", paused(asking()), s);
    expect(loadInterview(acc, "o/other", s)).toBeNull();
    clearInterview(acc, "o/r", s);
    expect(loadInterview(acc, "o/r", s)).toBeNull();
    expect(s.data.size).toBe(0);
  });

  it("tells listeners about saving and clearing", () => {
    const s = store();
    const acc = account();
    let calls = 0;
    const off = subscribeInterviews(() => {
      calls += 1;
    });
    saveInterview(acc, "o/r", paused(asking()), s);
    clearInterview(acc, "o/r", s);
    off();
    saveInterview(acc, "o/r", paused(asking()), s);
    expect(calls).toBe(2);
  });

  it("returns the same object until it changes (a stable snapshot)", () => {
    const s = store();
    const acc = account();
    saveInterview(acc, "o/r", paused(asking()), s);
    afterRestart(acc, s);
    expect(loadInterview(acc, "o/r", s)).toBe(loadInterview(acc, "o/r", s));
  });
});

describe("resuming a running round", () => {
  it("sends the round again from the stored turns", () => {
    const s = store();
    const acc = account();
    const turns = [
      { question: "Who uses it?", answer: "Teams" },
      { question: "Offline?", answer: "" },
    ];
    const running = sheetStep(asking(), { type: "send", turns, finish: true });
    saveInterview(acc, "o/r", paused(running), s);
    const back = afterRestart(acc, s);
    expect(back?.sheet.phase).toEqual({ kind: "busy", finish: true });
    expect(resumeRound(back?.sheet ?? START)).toEqual({ turns, finish: true });
    // The answer to the resent round lands as if it had never stopped.
    const after = sheetStep(back?.sheet ?? START, { type: "round", round });
    expect(after.phase.kind).toBe("asking");
    expect(after.turns).toEqual(turns);
  });

  it("sends nothing for a sheet that waits for the person", () => {
    expect(resumeRound(asking())).toBeNull();
    expect(resumeRound(START)).toBeNull();
    expect(resumeRound({ ...START, phase: { kind: "failed", finish: false } })).toBeNull();
  });
});

describe("pausing and discarding", () => {
  it("keeps nothing before the interview started, unless something of its own was added", () => {
    expect(worthKeeping({ idea: "A dark mode", sheet: START, files: [] }, "A dark mode")).toBe(
      false,
    );
    expect(worthKeeping({ idea: "", sheet: START, files: [] }, "")).toBe(false);
    expect(worthKeeping({ idea: "Another idea", sheet: START, files: [] }, "A dark mode")).toBe(
      true,
    );
    expect(worthKeeping({ idea: "", sheet: START, files: [text] }, "")).toBe(true);
    expect(worthKeeping({ idea: "x", sheet: asking(), files: [] }, "x")).toBe(true);
  });

  it("keeps on pause and on Escape, asks once on cancel, never discards unasked", () => {
    expect(leaving("pause", true)).toBe("keep");
    expect(leaving("escape", true)).toBe("keep");
    expect(leaving("cancel", true)).toBe("confirm");
    for (const how of ["pause", "escape", "cancel"] as const) {
      expect(leaving(how, false)).toBe("close");
    }
  });

  it("pause keeps the interview where it was; a confirmed discard removes it", () => {
    const s = store();
    const acc = account();
    const sheet = asking();
    const now = paused(sheet);
    // Pause: the sheet saved what it held and closes.
    expect(leaving("pause", worthKeeping(now, ""))).toBe("keep");
    saveInterview(acc, "o/r", now, s);
    expect(afterRestart(acc, s)?.sheet).toEqual(sheet);
    // Cancel: asks first; only the confirmed discard clears it.
    expect(leaving("cancel", worthKeeping(now, ""))).toBe("confirm");
    expect(loadInterview(acc, "o/r", s)).not.toBeNull();
    clearInterview(acc, "o/r", s);
    expect(afterRestart(acc, s)).toBeNull();
  });
});
