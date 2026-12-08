// The detail page's text and history (#2114): the pages the desktop sends (`item`, from its own
// list, never the forge) put together, and what the page shows of them. A desktop without the
// `history` capability gives only the list item's latest comments.

import { blockExplanation, taskToDo } from "../views/detail/explain";
import type { ItemPage, MobileItem, PageComment } from "./client";

/** The history the page has so far. */
export interface History {
  readonly body: string;
  /** The desktop cut the text; the forge has the rest. */
  readonly bodyCut: boolean;
  /** Oldest first, without repeats. */
  readonly comments: readonly PageComment[];
  /** Comments the desktop still has before `comments`; "Show older" fetches them. */
  readonly older: number;
  /** Only the list item's latest comments: the desktop sends no history (or failed to). */
  readonly partial: boolean;
}

/** Comments a long history shows at first; "Show older" adds the next ones. */
export const FIRST_SHOWN = 5;
export const MORE_SHOWN = 10;

/** A text longer than this (or of more lines) starts folded at the top of the page. */
const FOLD_CHARS = 700;
const FOLD_LINES = 12;

/** Whether the item's text starts folded: only a long one, so a short text is never hidden. */
export function textFolds(text: string): boolean {
  return text.length > FOLD_CHARS || text.split("\n").length > FOLD_LINES;
}

/** The history of a desktop that sends none: the item's text and its latest comments. */
export function fromItem(item: MobileItem): History {
  return {
    body: item.body,
    bodyCut: false,
    comments: item.comments,
    older: 0,
    partial: true,
  };
}

/**
 * The history after `page` arrived: the first page (with the text) replaces what the page had
 * but keeps the older comments already fetched (a new comment does not fold them away again),
 * an older page goes in front.
 */
export function withPage(previous: History | null, page: ItemPage): History {
  const first = page.body !== undefined;
  const body = first ? page.body : (previous?.body ?? "");
  const bodyCut = first ? page.body_cut === true : (previous?.bodyCut ?? false);
  const kept = previous === null || previous.partial ? [] : previous.comments;
  const byId = new Map<number, PageComment>();
  for (const comment of [...kept, ...page.comments]) byId.set(comment.id, comment);
  const comments = [...byId.values()].sort((a, b) => a.id - b.id);
  const oldest = page.comments[0]?.id;
  // The page's count holds for its own oldest comment; one kept from before that is older still
  // came from an older page, whose count was lower.
  const keptOlder = kept.length > 0 && oldest !== undefined && (kept[0]?.id ?? oldest) < oldest;
  const older = keptOlder && previous !== null ? previous.older : page.older;
  return { body, bodyCut, comments, older, partial: false };
}

/** What the page shows: the newest `shown` comments and how many it can still show before them. */
export function visible(
  history: History,
  shown: number,
): { readonly comments: readonly PageComment[]; readonly hidden: number } {
  const start = Math.max(0, history.comments.length - shown);
  return { comments: history.comments.slice(start), hidden: start + history.older };
}

/** The oldest comment the page has, for the next older page; `null` when it has none. */
export function oldestId(history: History): number | null {
  return history.comments[0]?.id ?? null;
}

/**
 * When the page asks for the first page again: whenever the item in the list changed (a new
 * comment, an edited text), not on every check of the list.
 */
export function historyKey(item: MobileItem): string {
  return [
    item.account,
    item.repo,
    String(item.number),
    item.waiting_since,
    JSON.stringify(item.comments),
    item.body,
  ].join("\u0000");
}

/**
 * The writer's explanation around the question block `id` (#949), as the desktop's card shows it:
 * from the history when it holds the block's comment, else from the list item.
 */
export function explanationFor(
  item: MobileItem,
  history: History | null,
  id: string,
): string | null {
  const fromHistory =
    history === null
      ? null
      : blockExplanation({ body: history.body, comments: history.comments }, id);
  return fromHistory ?? blockExplanation(item, id);
}

/** What a task asks the human to do, as the desktop's task card names it (#949). */
export function toDoFor(item: MobileItem, history: History | null): string | null {
  return (
    (history === null ? null : taskToDo({ body: history.body, comments: history.comments })) ??
    taskToDo(item)
  );
}
