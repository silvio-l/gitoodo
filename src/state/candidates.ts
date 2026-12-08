// Picker candidates from the forge (#728): loads the lists of one catalog for one or more
// account/repo scopes through the core (which caches them), merges them into picker options and
// runs the user search. The forge is only ever reached from the Rust core.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  forgeCandidates,
  type CandidateCatalog,
  type CandidateSource,
  type Candidates,
} from "../core/api";
import type { SnapshotEvent } from "../core/types";
import { t } from "../i18n";
import { useSync } from "./sync";
import { uniqueOptions, type PickerGroup, type PickerOption } from "../ui/pickerModel";

export interface CandidateScope {
  readonly account: string;
  /** `owner/name`; `null` for account-wide lists. */
  readonly repo: string | null;
}

export interface CandidateState {
  readonly options: readonly PickerOption[];
  readonly loading: boolean;
  /** Every scope failed to load. */
  readonly failed: boolean;
  /** A source the token may not read, as a sentence for the popup. */
  readonly notice: string | null;
  /** Searches the forge's users (people only); `undefined` for other catalogs. */
  readonly search: ((query: string) => void) | undefined;
  readonly searching: boolean;
}

const FORGE_GROUP: Readonly<Record<CandidateCatalog, PickerGroup>> = {
  people: "recent",
  owners: "owners",
  labels: "labels",
  milestones: "milestones",
  branches: "branches",
  teams: "members",
};

/** Stable default, so the options are not rebuilt on every render. */
const NO_EXTRA: readonly PickerOption[] = [];
const NO_LISTS: readonly Candidates[] = [];

/** Picker group of a candidate: by source for people, by catalog for the forge's lists. */
export function groupOf(catalog: CandidateCatalog, source: CandidateSource): PickerGroup {
  switch (source) {
    case "account":
      return "account";
    case "collaborators":
      return "collaborators";
    case "members":
      return "members";
    case "recent":
      return "recent";
    case "search":
      return "search";
    case "forge":
      return FORGE_GROUP[catalog];
  }
}

/** Candidate lists to picker options, duplicates dropped. */
export function optionsOf(catalog: CandidateCatalog, lists: readonly Candidates[]): PickerOption[] {
  return uniqueOptions(
    lists.flatMap((list) =>
      list.items.map((c) => ({
        value: c.value,
        name: c.name,
        color: c.color,
        group: groupOf(catalog, c.source),
      })),
    ),
  );
}

/** The missing-scope sentence for the lists that reported a refused source. */
export function noticeOf(lists: readonly Candidates[]): string | null {
  const limited = lists.find((l) => l.limited.length > 0);
  if (limited === undefined) return null;
  return limited.missing_scope === null
    ? t("picker.limitedPlain")
    : t("picker.limited", { scope: limited.missing_scope });
}

/**
 * Options of `catalog` for `scopes`, with `extra` (app-known values such as trusted people or
 * recommended labels) listed first. An empty scope list loads nothing.
 */
export function useCandidates(
  scopes: readonly CandidateScope[],
  catalog: CandidateCatalog,
  extra: readonly PickerOption[] = NO_EXTRA,
): CandidateState {
  const key = JSON.stringify(scopes.map((s) => [s.account, s.repo]));
  // What the last load for `(key, catalog)` returned; a stale result counts as loading.
  const [loaded, setLoaded] = useState<{
    readonly of: string;
    readonly lists: readonly Candidates[];
    readonly failed: boolean;
  } | null>(null);
  const [found, setFound] = useState<readonly Candidates[]>([]);
  const [searching, setSearching] = useState(false);
  const turn = useRef(0);
  const of = `${catalog}:${key}`;

  useEffect(() => {
    const wanted = JSON.parse(key) as [string, string | null][];
    let live = true;
    void Promise.allSettled(
      wanted.map(([account, repo]) => forgeCandidates(account, repo, catalog)),
    ).then((results) => {
      if (!live) return;
      const ok = results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
      setLoaded({
        of: `${catalog}:${key}`,
        lists: ok,
        failed: wanted.length > 0 && ok.length === 0,
      });
    });
    return () => {
      live = false;
    };
  }, [key, catalog]);

  const current = loaded?.of === of ? loaded : null;
  const lists = current?.lists ?? NO_LISTS;
  const loading = current === null && scopes.length > 0;
  const failed = current?.failed ?? false;

  const search = useCallback(
    (query: string) => {
      const accounts = [...new Set((JSON.parse(key) as [string, unknown][]).map(([a]) => a))];
      if (accounts.length === 0) return;
      const mine = ++turn.current;
      setSearching(true);
      void Promise.allSettled(accounts.map((a) => forgeCandidates(a, null, "people", query))).then(
        (results) => {
          if (mine !== turn.current) return;
          setFound(results.flatMap((r) => (r.status === "fulfilled" ? [r.value] : [])));
          setSearching(false);
        },
      );
    },
    [key],
  );

  const options = useMemo(
    () => uniqueOptions([...extra, ...optionsOf(catalog, lists), ...optionsOf(catalog, found)]),
    [extra, catalog, lists, found],
  );

  return {
    options,
    loading,
    failed,
    notice: noticeOf(lists),
    search: catalog === "people" ? search : undefined,
    searching,
  };
}

/** Repos whose labels a global label field offers: a few enabled repos per account. */
const LABEL_REPOS_PER_ACCOUNT = 4;
const LABEL_REPOS_TOTAL = 8;

/** Label scopes for `accounts` (all when `null`), from the enabled repos of the last sync. */
export function labelScopes(
  snapshots: readonly SnapshotEvent[],
  accounts: readonly string[] | null,
): CandidateScope[] {
  return snapshots
    .filter((s) => accounts === null || accounts.includes(s.account))
    .flatMap((s) =>
      (s.repos ?? [])
        .slice(0, LABEL_REPOS_PER_ACCOUNT)
        .map((repo) => ({ account: s.account, repo })),
    )
    .slice(0, LABEL_REPOS_TOTAL);
}

/**
 * Labels for a field that is not bound to one repo (views, overview mapping): the labels of the
 * enabled repos of `accounts` (all when `null`), `extra` first.
 */
export function useKnownLabels(
  accounts: readonly string[] | null,
  extra: readonly PickerOption[] = NO_EXTRA,
): CandidateState {
  const { snapshots } = useSync();
  const wanted = accounts === null ? null : accounts.join("\n");
  const scopesKey = JSON.stringify(
    labelScopes(snapshots, wanted === null ? null : wanted.split("\n")),
  );
  const scopes = useMemo(() => JSON.parse(scopesKey) as CandidateScope[], [scopesKey]);
  return useCandidates(scopes, "labels", extra);
}
