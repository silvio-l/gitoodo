// A paused idea interview (#2062): the person can leave the sheet and come back to the same point
// later, per repository, next to the new-task draft (`taskDraft.ts`) and in the same style. The
// whole sheet is plain data (turns, draft, rounds, the round's questions and answers), so it is
// stored as it is. Files live in memory while the app runs; across a restart text files are kept
// within a budget and images only by name, and the resumed sheet says which ones are missing. A
// round that was running when the person left is sent again from the stored turns: rounds are
// stateless in the core. The stored shape carries a version; other versions and broken data are
// dropped without a word.

import type { InterviewQuestion, InterviewScope, InterviewTurn } from "../../core/api";
import type { DraftStorage } from "./taskDraft";
import {
  asked,
  type InterviewAnswer,
  type Phase,
  type Sheet,
  type Stopped,
} from "./interviewModel";
import type { TaskFile } from "./taskFiles";

/** The version of the stored shape; anything else is dropped. */
export const INTERVIEW_STORE_VERSION = 1;

/** How much file content (base64 characters) goes into the storage; the rest is kept by name. */
export const STORED_FILE_BUDGET = 1_000_000;

export interface PausedInterview {
  readonly scope: InterviewScope;
  readonly idea: string;
  readonly sheet: Sheet;
  readonly files: readonly TaskFile[];
  /** Files that could not be kept (images after a restart): their names. */
  readonly lost: readonly string[];
  /** When it was last changed or left, in ms since the epoch. */
  readonly pausedAt: number;
}

const memory = new Map<string, PausedInterview>();
const listeners = new Set<() => void>();

function storageKey(account: string, repo: string): string {
  return `gitoodo.ideaInterview.${account}/${repo}`;
}

function browserStorage(): DraftStorage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function notify(): void {
  for (const listener of listeners) listener();
}

/** Called whenever a paused interview is saved or cleared. */
export function subscribeInterviews(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Whether the interview holds anything worth keeping: it has started, or files or an idea of its
 * own were added before it started (`opened`: the idea it opened with, the task's description).
 */
export function worthKeeping(
  paused: Pick<PausedInterview, "idea" | "sheet" | "files">,
  opened: string,
): boolean {
  if (paused.sheet.phase.kind !== "start" || paused.sheet.rounds > 0) return true;
  if (paused.files.length > 0) return true;
  const idea = paused.idea.trim();
  return idea !== "" && idea !== opened.trim();
}

/** How the person leaves the sheet. */
export type Leave = "pause" | "escape" | "cancel";

/**
 * What leaving does: "keep" stores the interview and closes, "confirm" asks once before the work
 * goes, "close" closes with nothing to keep. Only "cancel" ever discards, and only after asking.
 */
export function leaving(how: Leave, worth: boolean): "keep" | "confirm" | "close" {
  if (!worth) return "close";
  return how === "cancel" ? "confirm" : "keep";
}

/** The round to send again on resume: the one that was running when the person left. */
export function resumeRound(
  sheet: Sheet,
): { readonly turns: readonly InterviewTurn[]; readonly finish: boolean } | null {
  return sheet.phase.kind === "busy" ? { turns: sheet.turns, finish: sheet.phase.finish } : null;
}

// --- Reading stored data back: every field is checked, anything off drops the whole entry. ---

const isString = (v: unknown): v is string => typeof v === "string";
/** The fields the stored shape uses, every one still unchecked. */
type Fields = Partial<
  Record<
    | "v"
    | "scope"
    | "idea"
    | "sheet"
    | "files"
    | "lost"
    | "pausedAt"
    | "turns"
    | "draft"
    | "rounds"
    | "imagesUnseen"
    | "phase"
    | "kind"
    | "finish"
    | "questions"
    | "answers"
    | "stopped"
    | "description"
    | "addition"
    | "question"
    | "answer"
    | "text"
    | "why"
    | "options"
    | "recommended"
    | "choice"
    | "id"
    | "name"
    | "size"
    | "data",
    unknown
  >
>;

const isRecord = (v: unknown): v is Fields =>
  typeof v === "object" && v !== null && !Array.isArray(v);

function storedList<T>(value: unknown, item: (v: unknown) => T | null): T[] | null {
  if (!Array.isArray(value)) return null;
  const out: T[] = [];
  for (const v of value as unknown[]) {
    const parsed = item(v);
    if (parsed === null) return null;
    out.push(parsed);
  }
  return out;
}

function storedTurn(v: unknown): InterviewTurn | null {
  return isRecord(v) && isString(v.question) && isString(v.answer)
    ? { question: v.question, answer: v.answer }
    : null;
}

function storedIndex(v: unknown): number | null | undefined {
  if (v === null) return null;
  return typeof v === "number" && Number.isInteger(v) && v >= 0 ? v : undefined;
}

function storedQuestion(v: unknown): InterviewQuestion | null {
  if (!isRecord(v) || !isString(v.text) || !isString(v.why)) return null;
  const options = storedList(v.options, (o) => (isString(o) ? o : null));
  const recommended = storedIndex(v.recommended);
  if (options === null || recommended === undefined) return null;
  return { text: v.text, why: v.why, options, recommended };
}

function storedAnswer(v: unknown): InterviewAnswer | null {
  if (!isRecord(v) || !isString(v.text)) return null;
  const choice = storedIndex(v.choice);
  return choice === undefined ? null : { choice, text: v.text };
}

const STOPPED: readonly Stopped[] = ["ai", "person", "limit"];

function storedPhase(v: unknown): Phase | null {
  if (!isRecord(v)) return null;
  switch (v.kind) {
    case "start":
    case "check":
      return { kind: v.kind };
    case "busy":
    case "failed":
      return typeof v.finish === "boolean" ? { kind: v.kind, finish: v.finish } : null;
    case "asking": {
      const questions = storedList(v.questions, storedQuestion);
      const answers = storedList(v.answers, storedAnswer);
      if (questions === null || answers?.length !== questions.length) {
        return null;
      }
      return { kind: "asking", questions, answers };
    }
    case "review": {
      const stopped = STOPPED.find((s) => s === v.stopped);
      if (stopped === undefined || !isString(v.description) || !isString(v.addition)) return null;
      return { kind: "review", description: v.description, stopped, addition: v.addition };
    }
    default:
      return null;
  }
}

function storedSheet(v: unknown): Sheet | null {
  if (!isRecord(v) || !isString(v.draft) || typeof v.imagesUnseen !== "boolean") return null;
  const turns = storedList(v.turns, storedTurn);
  const phase = storedPhase(v.phase);
  const rounds = v.rounds;
  if (turns === null || phase === null) return null;
  if (typeof rounds !== "number" || !Number.isInteger(rounds) || rounds < 0) return null;
  return { turns, draft: v.draft, rounds, imagesUnseen: v.imagesUnseen, phase };
}

/** Only text files are stored with their content. */
function storedFile(v: unknown): TaskFile | null {
  if (!isRecord(v) || !isString(v.id) || !isString(v.name) || !isString(v.data)) return null;
  const size = v.size;
  if (v.kind !== "text" || typeof size !== "number" || size < 0) return null;
  return { id: v.id, name: v.name, size, kind: "text", data: v.data, preview: null };
}

/** The entry as it goes into the storage: text files within the budget, the rest by name. */
function stored(paused: PausedInterview): Record<string, unknown> {
  let room = STORED_FILE_BUDGET;
  const files: Record<string, unknown>[] = [];
  const lost = [...paused.lost];
  for (const f of paused.files) {
    if (f.kind === "text" && f.data.length <= room) {
      room -= f.data.length;
      files.push({ id: f.id, name: f.name, size: f.size, kind: f.kind, data: f.data });
    } else {
      lost.push(f.name);
    }
  }
  return {
    v: INTERVIEW_STORE_VERSION,
    scope: paused.scope,
    idea: paused.idea,
    sheet: paused.sheet,
    files,
    lost,
    pausedAt: paused.pausedAt,
  };
}

function parsed(raw: string): PausedInterview | null {
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isRecord(value) || value.v !== INTERVIEW_STORE_VERSION) return null;
  const scope = value.scope === "product" || value.scope === "feature" ? value.scope : null;
  const sheet = storedSheet(value.sheet);
  const files = storedList(value.files, storedFile);
  const lost = storedList(value.lost, (n) => (isString(n) ? n : null));
  const at = value.pausedAt;
  if (scope === null || sheet === null || files === null || lost === null) return null;
  if (!isString(value.idea) || typeof at !== "number" || !Number.isFinite(at)) return null;
  return { scope, idea: value.idea, sheet, files, lost, pausedAt: at };
}

/** The paused interview of `repo`, or `null`; broken or older data is removed on the way. */
export function loadInterview(
  account: string,
  repo: string,
  storage: DraftStorage | null = browserStorage(),
): PausedInterview | null {
  const key = storageKey(account, repo);
  const held = memory.get(key);
  if (held !== undefined) return held;
  let raw: string | null;
  try {
    raw = storage?.getItem(key) ?? null;
  } catch {
    return null;
  }
  if (raw === null) return null;
  const paused = parsed(raw);
  if (paused === null) {
    try {
      storage?.removeItem(key);
    } catch {
      // Nothing to do.
    }
    return null;
  }
  // Read once: the same object comes back until it changes (a stable snapshot for React).
  memory.set(key, paused);
  return paused;
}

export function saveInterview(
  account: string,
  repo: string,
  paused: PausedInterview,
  storage: DraftStorage | null = browserStorage(),
): void {
  const key = storageKey(account, repo);
  memory.set(key, paused);
  try {
    storage?.setItem(key, JSON.stringify(stored(paused)));
  } catch {
    // Full or blocked storage: the interview still lives until the app quits.
  }
  notify();
}

export function clearInterview(
  account: string,
  repo: string,
  storage: DraftStorage | null = browserStorage(),
): void {
  const key = storageKey(account, repo);
  memory.delete(key);
  try {
    storage?.removeItem(key);
  } catch {
    // Nothing to do.
  }
  notify();
}

/** Questions asked so far, the ones on screen included (what the sheet's counter shows). */
export function pausedCount(sheet: Sheet): number {
  return asked(sheet.turns) + (sheet.phase.kind === "asking" ? sheet.phase.questions.length : 0);
}
