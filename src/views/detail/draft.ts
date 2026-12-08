// Unsent answers per issue, kept in localStorage so closing the popover loses nothing.
// Only the user's own text and choices; never anything from the forge or the token.

import { OPTION_KEYS, type AnswerValue } from "../../question/types";
import type { ItemRef } from "../../state/router";
import type { Selection } from "./model";

export interface Draft {
  readonly selection: Selection;
  /** "Ergänzung" below the card. */
  readonly extra: string;
  /** Free answer for issues without a parseable question block. */
  readonly free: string;
}

const EMPTY_DRAFT: Draft = { selection: {}, extra: "", free: "" };

function storageKey(item: ItemRef): string {
  return `gitoodo.draft.${item.account}/${item.repo}#${String(item.number)}`;
}

interface StoredValue {
  readonly kind?: unknown;
  readonly keys?: unknown;
  readonly value?: unknown;
  readonly text?: unknown;
  readonly note?: unknown;
}

interface StoredDraft {
  readonly selection?: unknown;
  readonly extra?: unknown;
  readonly free?: unknown;
}

function isAnswerValue(value: unknown): value is AnswerValue {
  if (typeof value !== "object" || value === null) return false;
  const v = value as StoredValue;
  switch (v.kind) {
    case "choice":
      return (
        Array.isArray(v.keys) &&
        v.keys.every((k) => (OPTION_KEYS as readonly unknown[]).includes(k))
      );
    case "yesno":
      return v.value === "yes" || v.value === "no";
    case "text":
      return typeof v.text === "string";
    case "explain":
      return typeof v.note === "string";
    case "other":
      return typeof v.text === "string";
    default:
      return false;
  }
}

export function loadDraft(item: ItemRef): Draft {
  try {
    const raw = window.localStorage.getItem(storageKey(item));
    if (raw === null) return EMPTY_DRAFT;
    const data = JSON.parse(raw) as StoredDraft;
    const selection: Record<number, AnswerValue> = {};
    if (typeof data.selection === "object" && data.selection !== null) {
      for (const [n, value] of Object.entries(data.selection)) {
        if (/^\d+$/.test(n) && isAnswerValue(value)) selection[Number(n)] = value;
      }
    }
    return {
      selection,
      extra: typeof data.extra === "string" ? data.extra : "",
      free: typeof data.free === "string" ? data.free : "",
    };
  } catch {
    return EMPTY_DRAFT;
  }
}

export function saveDraft(item: ItemRef, draft: Draft): void {
  try {
    const empty =
      Object.keys(draft.selection).length === 0 &&
      draft.extra.trim() === "" &&
      draft.free.trim() === "";
    if (empty) window.localStorage.removeItem(storageKey(item));
    else window.localStorage.setItem(storageKey(item), JSON.stringify(draft));
  } catch {
    // Storage full or blocked: the draft then lives only as long as the view.
  }
}

export function clearDraft(item: ItemRef): void {
  try {
    window.localStorage.removeItem(storageKey(item));
  } catch {
    // Nothing stored, nothing to clear.
  }
}
