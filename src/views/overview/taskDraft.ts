// The new-task draft (#1461): what the dialog held when it closed without creating, per repo.
// Files stay in memory only (they can be megabytes); text, type, priority, release and an issue a
// failed upload left behind also survive a restart. There is no title: the core writes it from
// the text (#2045). A restored text drops links to files
// it no longer has. A bug report (#1852) keeps its fields beside them, and which form was open.

import type { ReleaseDestination, TaskExtras, TaskKind } from "../../core/api";
import { taskChoice, type ReleaseChoiceOption } from "../dashboard/releaseEdit";
import {
  EMPTY_BUG,
  bugReport,
  hasBugContent,
  storedBug,
  type BugDraft,
  type TaskMode,
} from "./bugReport";
import { LINK_SCHEME, withoutReference, type TaskFile } from "./taskFiles";

export interface TaskDraft {
  readonly body: string;
  readonly files: readonly TaskFile[];
  /** `ReleaseChoiceKey`; `next` (the default) for the next release, `none` for no release. */
  readonly release: string;
  /** The issue a failed create left not ready; the next create continues it. */
  readonly resume: number | null;
  /** Chosen type (#1635); `null` for none. */
  readonly kind: TaskKind | null;
  /** Chosen priority 0 to 3; `null` lets the type decide. */
  readonly priority: number | null;
  /** The form open (#1852); a bug's "What happened?" is `body`. */
  readonly mode: TaskMode;
  /** The bug form's other fields, kept while the task form is open. */
  readonly bug: BugDraft;
}

const KINDS: readonly TaskKind[] = ["bug", "feature", "chore"];

function storedKind(value: unknown): TaskKind | null {
  return KINDS.find((k) => k === value) ?? null;
}

function storedPriority(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= 3
    ? value
    : null;
}

export const EMPTY_DRAFT: TaskDraft = {
  body: "",
  files: [],
  release: "next",
  resume: null,
  kind: null,
  priority: null,
  mode: "task",
  bug: EMPTY_BUG,
};

/** Where drafts are written; `localStorage` in the app, a map in tests. */
export interface DraftStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const memory = new Map<string, TaskDraft>();

function storageKey(account: string, repo: string): string {
  return `gitoodo.taskDraft.${account}/${repo}`;
}

function browserStorage(): DraftStorage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** Whether there is anything worth keeping. */
function hasContent(draft: TaskDraft): boolean {
  return (
    draft.body.trim() !== "" ||
    draft.files.length > 0 ||
    draft.resume !== null ||
    hasBugContent(draft.bug)
  );
}

/** `body` without links to files the draft does not hold. */
export function heldLinksOnly(body: string, files: readonly Pick<TaskFile, "id">[]): string {
  const held = new Set(files.map((f) => f.id));
  const ids = [...body.matchAll(new RegExp(`\\]\\(${LINK_SCHEME}([\\w-]+)\\)`, "g"))]
    .map((m) => m[1] ?? "")
    .filter((id) => id !== "" && !held.has(id));
  return [...new Set(ids)].reduce((text, id) => withoutReference(text, id), body);
}

export function loadDraft(
  account: string,
  repo: string,
  storage: DraftStorage | null = browserStorage(),
): TaskDraft | null {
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
  try {
    const value = JSON.parse(raw) as Partial<Record<keyof TaskDraft, unknown>>;
    const draft: TaskDraft = {
      body: typeof value.body === "string" ? heldLinksOnly(value.body, []) : "",
      files: [],
      release: typeof value.release === "string" ? value.release : "next",
      resume: typeof value.resume === "number" ? value.resume : null,
      kind: storedKind(value.kind),
      priority: storedPriority(value.priority),
      mode: value.mode === "bug" ? "bug" : "task",
      bug: storedBug(value.bug),
    };
    return hasContent(draft) ? draft : null;
  } catch {
    return null;
  }
}

export function saveDraft(
  account: string,
  repo: string,
  draft: TaskDraft,
  storage: DraftStorage | null = browserStorage(),
): void {
  if (!hasContent(draft)) {
    clearDraft(account, repo, storage);
    return;
  }
  const key = storageKey(account, repo);
  memory.set(key, draft);
  const { body, release, resume, kind, priority, mode, bug } = draft;
  try {
    storage?.setItem(key, JSON.stringify({ body, release, resume, kind, priority, mode, bug }));
  } catch {
    // Full or blocked storage: the draft still lives until the app quits.
  }
}

export function clearDraft(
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
}

/** What creating `draft` sends: the create call's extras and the release to assign afterwards. */
export interface TaskRequest {
  readonly extras: TaskExtras;
  /** `null`: no release, nothing to assign. */
  readonly release: ReleaseDestination | null;
}

/**
 * The request for `draft` with the release `options` offered now (#1825): every field the dialog
 * shows reaches the issue, no title (the core writes it, #2045), type and priority as chosen, the release as the field shows it. A bug report (#1852) sends its fields and
 * is always a bug; the core writes the body from them.
 */
export function taskRequest(
  draft: TaskDraft,
  options: readonly ReleaseChoiceOption[],
): TaskRequest {
  const key = taskChoice(options, draft.release);
  const option = options.find((o) => o.key === key);
  return {
    extras: {
      files: draft.files.map((f) => ({ id: f.id, name: f.name, data: f.data })),
      ...(draft.resume === null ? {} : { resume: draft.resume }),
      ...(draft.mode === "bug"
        ? { kind: "bug" as const, bug: bugReport(draft.body, draft.bug) }
        : draft.kind === null
          ? {}
          : { kind: draft.kind }),
      ...(draft.priority === null ? {} : { priority: draft.priority }),
    },
    release: option === undefined || option.key === "none" ? null : option.destination,
  };
}
