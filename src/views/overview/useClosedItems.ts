// Done items of the repo page (#492): closed issues and merged or closed pulls, one forge page
// (50) at a time. The first page loads once per visit of the repo, for the "done" chip's count
// and the search; further pages only on "load more", and the sync's refreshes never load them
// again. When an open item leaves the list (`refresh`), the first page is read once more so the
// item shows up as done.

import { useCallback, useEffect, useState } from "react";
import { closedItems } from "../../core/api";
import type { IssuePage } from "../../core/types";
import { appendPage, closedItem, prependPage } from "./itemThread";
import type { RepoItem } from "./repoItems";

export interface ClosedItems {
  readonly items: readonly RepoItem[];
  /** The forge has a further page. */
  readonly more: boolean;
  /** Done items in all: the forge's count, else those loaded (more may follow). */
  readonly total: number;
  /** Whether `total` is the forge's count. */
  readonly exact: boolean;
  readonly loading: boolean;
  /** The failed request's error (a `CmdError`), until the next attempt. */
  readonly error: unknown;
  /** Loads the next page, or retries the failed one. */
  readonly loadMore: () => void;
  /** Reads the first page again and puts what is new on top (an item was just closed). */
  readonly refresh: () => void;
}

export interface ClosedState {
  readonly key: string;
  readonly items: readonly RepoItem[];
  /** Pages loaded so far. */
  readonly pages: number;
  readonly more: boolean;
  /** The forge's count, once a first page brought it. */
  readonly total: number | null;
  readonly loading: boolean;
  readonly error: unknown;
}

export const freshClosed = (key: string): ClosedState => ({
  key,
  items: [],
  pages: 0,
  more: true,
  total: null,
  loading: false,
  error: null,
});

/** `state` with page `page` of the forge's reply taken in. */
export function takePage(
  state: ClosedState,
  page: number,
  reply: IssuePage,
  account: string,
): ClosedState {
  const rows = reply.items.map((i) => closedItem(account, i));
  // A first page read again (`refresh`) keeps the later pages already loaded.
  const again = page === 1 && state.pages > 1;
  return {
    ...state,
    items: again ? prependPage(state.items, rows) : appendPage(state.items, rows),
    pages: again ? state.pages : page,
    more: again ? state.more : reply.more,
    total: reply.total ?? (page === 1 ? null : state.total),
    loading: false,
  };
}

export function useClosedItems(account: string, repo: string, enabled: boolean): ClosedItems {
  const key = `${account}\u0000${repo}`;
  const [state, setState] = useState<ClosedState>(() => freshClosed(key));
  // Another repo starts empty.
  const current = state.key === key ? state : freshClosed(key);
  if (state.key !== key) setState(current);

  const apply = useCallback(
    (page: number, reply: IssuePage) => {
      setState((s) => (s.key !== key ? s : takePage(s, page, reply, account)));
    },
    [account, key],
  );
  const fail = useCallback(
    (error: unknown) => {
      setState((s) => (s.key === key ? { ...s, loading: false, error } : s));
    },
    [key],
  );

  const fetchPage = useCallback(
    (page: number) => {
      setState((s) => (s.key === key ? { ...s, loading: true, error: null } : s));
      closedItems(account, repo, page).then((reply) => {
        apply(page, reply);
      }, fail);
    },
    [account, repo, key, apply, fail],
  );

  // The first page loads with the visit; a later answer for a repo left meanwhile is dropped.
  const needsFirst = enabled && current.pages === 0 && !current.loading && current.error === null;
  useEffect(() => {
    if (!needsFirst) return;
    let live = true;
    closedItems(account, repo, 1).then(
      (reply) => {
        if (live) apply(1, reply);
      },
      (error: unknown) => {
        if (live) fail(error);
      },
    );
    return () => {
      live = false;
    };
  }, [needsFirst, account, repo, apply, fail]);

  const { pages, loading } = current;
  const loadMore = useCallback(() => {
    if (!loading) fetchPage(pages + 1);
  }, [fetchPage, pages, loading]);
  const refresh = useCallback(() => {
    if (!loading && pages > 0) fetchPage(1);
  }, [fetchPage, pages, loading]);

  return {
    items: current.items,
    more: current.more,
    total: current.total ?? current.items.length,
    exact: current.total !== null,
    loading: current.loading || needsFirst,
    error: current.error,
    loadMore,
    refresh,
  };
}
