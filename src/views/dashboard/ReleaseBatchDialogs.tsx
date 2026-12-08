// The dialogs of the release view's batch edit (#1707): the labels of the selected issues as
// tri-state boxes, the release they move to, and the question before a batch above ten issues.

import { useEffect, useId, useMemo, useState } from "react";
import { getIssueLabels, type LabelChange } from "../../core/api";
import type { PriorityNames } from "../../core/priority";
import { formatList, t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { searchInputProps } from "../../ui/searchInput";
import { Sheet } from "./ReleaseDialogs";
import {
  batchLabelChange,
  batchReleaseChoices,
  editableLabel,
  labelStates,
  nextLabelState,
  type BatchReleaseOption,
  type LabelState,
  type RepoBatch,
} from "./releaseBatch";

/** The labels each repo of the selection has (lower case), to add a label only where it exists. */
export type RepoLabels = ReadonlyMap<string, ReadonlySet<string>>;

type LabelRead =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly names: readonly string[]; readonly repos: RepoLabels };

/** Every label of the selection's repos, read once per repo through one of its issues. */
function useRepoLabels(batches: readonly RepoBatch[]): LabelRead {
  const [read, setRead] = useState<LabelRead>({ state: "loading" });
  useEffect(() => {
    let live = true;
    Promise.all(
      batches.map(async ({ repo, items }) => {
        const first = items[0];
        if (first === undefined) return [repo.key, []] as const;
        const labels = await getIssueLabels({
          account: repo.accountId,
          repo: repo.fullName,
          number: first.number,
          kind: "issue",
        });
        return [repo.key, labels.available.map((l) => l.name)] as const;
      }),
    ).then(
      (perRepo) => {
        if (!live) return;
        const names = new Map<string, string>();
        for (const [, list] of perRepo) {
          for (const name of list)
            if (!names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
        }
        setRead({
          state: "ready",
          names: [...names.values()],
          repos: new Map(
            perRepo.map(([key, list]) => [key, new Set(list.map((l) => l.toLowerCase()))]),
          ),
        });
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [batches]);
  return read;
}

/**
 * "Labels …" (#1707): every label of the selection's repos with a box that shows whether all,
 * some or none of the selected issues carry it; only the boxes changed are applied.
 */
export function BatchLabelDialog({
  batches,
  current: selection,
  names: priorityNames,
  onApply,
  onClose,
}: {
  readonly batches: readonly RepoBatch[];
  /** The labels each selected issue shows now. */
  readonly current: readonly (readonly string[])[];
  readonly names: PriorityNames;
  readonly onApply: (change: LabelChange, repos: RepoLabels) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const read = useRepoLabels(batches);
  const count = batches.reduce((n, b) => n + b.items.length, 0);
  const list = useMemo(() => {
    if (read.state !== "ready") return [];
    const all = new Map<string, string>();
    for (const name of [...read.names, ...selection.flat()]) {
      if (editableLabel(name, priorityNames) && !all.has(name.toLowerCase())) {
        all.set(name.toLowerCase(), name);
      }
    }
    return [...all.values()].sort((a, b) => a.localeCompare(b));
  }, [read, selection, priorityNames]);
  const was = useMemo(() => labelStates(list, selection), [list, selection]);
  const [now, setNow] = useState<ReadonlyMap<string, LabelState>>(() => new Map());
  const [query, setQuery] = useState("");
  const stateOf = (name: string): LabelState => now.get(name) ?? was.get(name) ?? "none";
  const change = batchLabelChange(was, new Map([...was].map(([k, v]) => [k, now.get(k) ?? v])));
  const empty = change.add.length === 0 && change.remove.length === 0;
  const words = query.trim().toLowerCase();
  const shown = words === "" ? list : list.filter((n) => n.toLowerCase().includes(words));

  return (
    <Sheet testId="release-batch-labels" busy={false} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (read.state === "ready" && !empty) onApply(change, read.repos);
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {tp("releaseBatch.labelsTitle", count)}
        </h2>
        <p className="label-dialog__hint">{t("releaseBatch.labelsHint")}</p>
        {read.state === "loading" && (
          <p
            className="label-dialog__hint"
            role="status"
            data-testid="release-batch-labels-loading"
          >
            {t("releaseBatch.labelsLoading")}
          </p>
        )}
        {read.state === "failed" && (
          <ErrorBar message={t("releaseBatch.labelsFailed")} testId="release-batch-labels-error" />
        )}
        {read.state === "ready" && list.length === 0 && (
          <p className="label-dialog__hint" data-testid="release-batch-labels-empty">
            {t("releaseBatch.labelsEmpty")}
          </p>
        )}
        {list.length > 8 && (
          <Input
            type="search"
            {...searchInputProps}
            aria-label={t("releaseBatch.labelsFilter")}
            placeholder={t("releaseBatch.labelsFilter")}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
            }}
            data-testid="release-batch-labels-filter"
          />
        )}
        {list.length > 0 && (
          <fieldset className="release-batch__labels">
            <legend className="visually-hidden">{tp("releaseBatch.labelsTitle", count)}</legend>
            {shown.map((name) => {
              const state = stateOf(name);
              return (
                <label key={name} className="release-batch__label">
                  <input
                    type="checkbox"
                    checked={state === "all"}
                    ref={(el) => {
                      if (el !== null) el.indeterminate = state === "some";
                    }}
                    onChange={() => {
                      setNow((m) =>
                        new Map(m).set(name, nextLabelState(state, was.get(name) ?? "none")),
                      );
                    }}
                    data-testid={`release-batch-label-${name}`}
                  />
                  <bdi>{name}</bdi>
                </label>
              );
            })}
          </fieldset>
        )}
        {!empty && (
          <p className="release-batch__change" data-testid="release-batch-labels-change">
            {changeText(change)}
          </p>
        )}
        <div className="label-dialog__actions">
          <Button variant="secondary" onClick={onClose} data-testid="release-batch-labels-cancel">
            {t("releasePlan.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            disabled={read.state !== "ready" || empty}
            data-testid="release-batch-labels-submit"
          >
            {tp("releaseBatch.apply", count)}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

/** "+ ui, docs · − old": what a label change does. */
export function changeText(change: LabelChange): string {
  const parts: string[] = [];
  if (change.add.length > 0) parts.push(`+ ${formatList(change.add)}`);
  if (change.remove.length > 0) {
    parts.push(`− ${formatList(change.remove)}`);
  }
  return parts.join(" · ");
}

/** The name of a batch release option. */
export function releaseOptionText(option: BatchReleaseOption): string {
  return option.title ?? t(option.key === "none" ? "releasePlan.moveNone" : "releasePlan.moveNext");
}

/** "Release …" (#1707): the place every selected issue moves to. */
export function BatchReleaseDialog({
  batches,
  onApply,
  onClose,
}: {
  readonly batches: readonly RepoBatch[];
  readonly onApply: (option: BatchReleaseOption) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const count = batches.reduce((n, b) => n + b.items.length, 0);
  const options = batchReleaseChoices(batches.map((b) => b.repo.releases ?? []));
  const [picked, setPicked] = useState<string | null>(null);
  const option = options.find((o) => o.key === picked);
  return (
    <Sheet testId="release-batch-release" busy={false} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (option !== undefined) onApply(option);
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {tp("releaseBatch.releaseTitle", count)}
        </h2>
        {batches.length > 1 && (
          <p className="label-dialog__hint">{t("releaseBatch.releaseShared")}</p>
        )}
        <fieldset className="release-choice">
          <legend className="visually-hidden">{tp("releaseBatch.releaseTitle", count)}</legend>
          {options.map((o) => (
            <label key={o.key} className="release-choice__option">
              <input
                type="radio"
                name={`${ids}-release`}
                checked={picked === o.key}
                onChange={() => {
                  setPicked(o.key);
                }}
                data-testid={`release-batch-choice-${o.key.replace(":", "-")}`}
              />
              <span className="release-choice__name">
                <bdi>{releaseOptionText(o)}</bdi>
              </span>
            </label>
          ))}
        </fieldset>
        <div className="label-dialog__actions">
          <Button variant="secondary" onClick={onClose} data-testid="release-batch-release-cancel">
            {t("releasePlan.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            disabled={option === undefined}
            data-testid="release-batch-release-submit"
          >
            {tp("releaseBatch.apply", count)}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

/** The question before a batch above ten issues (#1707): what changes, where, and how many. */
export function BatchConfirmDialog({
  count,
  text,
  repos,
  onConfirm,
  onClose,
}: {
  readonly count: number;
  readonly text: string;
  readonly repos: readonly string[];
  readonly onConfirm: () => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  return (
    <Sheet testId="release-batch-confirm" busy={false} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          onConfirm();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {tp("releaseBatch.confirmTitle", count)}
        </h2>
        <p className="label-dialog__hint">{text}</p>
        <p className="label-dialog__hint">
          {t("releaseBatch.confirmRepos", { list: formatList(repos) })}
        </p>
        <div className="label-dialog__actions">
          <Button variant="secondary" onClick={onClose} data-testid="release-batch-confirm-cancel">
            {t("releasePlan.cancel")}
          </Button>
          <Button variant="primary" type="submit" data-testid="release-batch-confirm-submit">
            {tp("releaseBatch.apply", count)}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}
