// What the last listings found on the forge: repos created there or no longer listed.
// The header names it once a sync is through ("1 neues Repo"), then it fades after a while.

import type { RepoListEvent } from "../core/types";
import { tp } from "../i18n";

/** How long the header keeps the note after the last change. */
export const REPO_NEWS_MS = 12_000;

export interface RepoNews {
  readonly added: number;
  readonly removed: number;
}

/** `news` with the changes of one listing; `null` stays `null` while nothing changed. */
export function withListing(news: RepoNews | null, event: RepoListEvent): RepoNews | null {
  if (event.added.length === 0 && event.removed.length === 0) return news;
  return {
    added: (news?.added ?? 0) + event.added.length,
    removed: (news?.removed ?? 0) + event.removed.length,
  };
}

/** The header's note, or `null` when nothing changed. New repos come first. */
export function repoNewsText(news: RepoNews | null): string | null {
  if (news === null) return null;
  const parts: string[] = [];
  if (news.added > 0) parts.push(tp("shell.reposAdded", news.added));
  if (news.removed > 0) parts.push(tp("shell.reposGone", news.removed));
  return parts.length === 0 ? null : parts.join(" · ");
}
