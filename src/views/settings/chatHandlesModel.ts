// Forge login to chat handle (#706): who a team-chat message mentions. Not a secret; it lives in
// the settings file. The core drops unusable entries again (`ChatConfig::normalize`).

import type { ChatKind } from "../../core/types";
import type { MessageKey } from "../../i18n";
import { cleanLogin } from "../questions/forwardModel";

/** As `MAX_HANDLES` and `MAX_HANDLE_CHARS` in crates/core/src/chat. */
export const MAX_HANDLES = 200;
const MAX_HANDLE_CHARS = 128;

export interface HandleRow {
  readonly key: number;
  readonly login: string;
  readonly handle: string;
}

export function handleRows(
  handles: Readonly<Record<string, string>> | undefined,
): readonly HandleRow[] {
  return Object.entries(handles ?? {}).map(([login, handle], key) => ({ key, login, handle }));
}

export function addHandleRow(rows: readonly HandleRow[]): readonly HandleRow[] {
  if (rows.length >= MAX_HANDLES) return rows;
  const key = rows.reduce((max, r) => Math.max(max, r.key), -1) + 1;
  return [...rows, { key, login: "", handle: "" }];
}

/** A handle the core accepts: no blanks, control characters or markup. */
export function cleanHandle(text: string): string | null {
  const handle = text.trim();
  if (handle === "" || Array.from(handle).length > MAX_HANDLE_CHARS) return null;
  // eslint-disable-next-line no-control-regex -- control characters are what is refused
  if (/[\s\u0000-\u001f\u007f<>&"|]/u.test(handle)) return null;
  return handle;
}

export interface HandleProblem {
  readonly key: number;
  readonly field: "login" | "handle";
  readonly message: MessageKey;
}

/** The mapping to store, or the first row that cannot be stored. Blank rows are dropped. */
export function handlesOf(
  rows: readonly HandleRow[],
): { readonly handles: Readonly<Record<string, string>> } | { readonly problem: HandleProblem } {
  const handles: Record<string, string> = {};
  const seen = new Set<string>();
  for (const row of rows) {
    if (row.login.trim() === "" && row.handle.trim() === "") continue;
    const login = cleanLogin(row.login);
    if (login === null) {
      return { problem: { key: row.key, field: "login", message: "settings.chatHandleBadLogin" } };
    }
    if (seen.has(login.toLowerCase())) {
      return { problem: { key: row.key, field: "login", message: "settings.chatHandleTwice" } };
    }
    const handle = cleanHandle(row.handle);
    if (handle === null) {
      return { problem: { key: row.key, field: "handle", message: "settings.chatHandleBad" } };
    }
    seen.add(login.toLowerCase());
    handles[login] = handle;
  }
  return { handles };
}

/** Whether the rows would store the saved mapping (order and blanks ignored). */
export function sameHandles(
  rows: readonly HandleRow[],
  saved: Readonly<Record<string, string>> | undefined,
): boolean {
  const result = handlesOf(rows);
  if (!("handles" in result)) return false;
  const a = Object.entries(result.handles).sort(([x], [y]) => x.localeCompare(y));
  const b = Object.entries(saved ?? {}).sort(([x], [y]) => x.localeCompare(y));
  return a.length === b.length && a.every(([l, h], i) => l === b[i]?.[0] && h === b[i][1]);
}

/** What a handle looks like on the chosen service. */
export function handleHint(kind: ChatKind): MessageKey {
  switch (kind) {
    case "slack":
      return "settings.chatHandleHintSlack";
    case "teams":
      return "settings.chatHandleHintTeams";
    case "matrix":
      return "settings.chatHandleHintMatrix";
  }
}
