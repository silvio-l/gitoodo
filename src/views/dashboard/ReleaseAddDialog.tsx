// "Issues hinzufügen" (spec 10, #1439): the open issues outside every release, each with what a
// decision needs at a glance (state, priority, type, size, what it needs and what waits for it,
// age) and its labels and text on request; search, filters and sorting; a suggestion; a
// selection that takes along what the picked issues need, with its count and size sum. The
// release they go to is chosen too: the next one first, a later one or a new one (#1683). An
// opened row can close its issue or change its priority right there (#1818).

import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  assignRelease,
  issueThread,
  openUrl,
  setReleaseMembership,
  type IssueTarget,
  type PriorityStep,
} from "../../core/api";
import { canStep, priorityOf, type PriorityNames } from "../../core/priority";
import type { IssueModel, PlannedRelease, ReleaseItem } from "../../core/types";
import { formatDate, formatList, t, tp, useLanguage, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { searchInputProps } from "../../ui/searchInput";
import { closeFromApp, isClosing, useClosing } from "../../state/closing";
import {
  issueWithPending,
  priorityKey,
  stepPriority,
  usePendingPriorities,
  usePriorityNames,
} from "../../state/priority";
import { useNow } from "../../state/sync";
import { errorText } from "../detail/errors";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import {
  addChoice,
  addChoices,
  CANDIDATE_LIMIT,
  type ReleaseChoiceKey,
  type ReleaseChoiceOption,
} from "./releaseEdit";
import {
  ageUnit,
  allState,
  filtered,
  narrowed,
  NO_FILTER,
  addedVia,
  needsElsewhere,
  openMembers,
  openNeeds,
  pickFacts,
  pickList,
  pickOptions,
  pickRange,
  plainExcerpt,
  sizeSum,
  suggestion,
  selectable,
  toggleAll,
  withNeeds,
  type IssueType,
  type PickFacts,
  type PickFilter,
  type PickSort,
  type PickState,
  PICK_SORTS,
} from "./releasePick";
import "./LabelDialog.css";
import "./ReleaseView.css";
import "./ReleaseAddDialog.css";

const TYPE_TEXT: Readonly<Record<IssueType, MessageKey>> = {
  bug: "releasePick.typeBug",
  feature: "releasePick.typeFeature",
  chore: "releasePick.typeChore",
  docs: "releasePick.typeDocs",
  question: "releasePick.typeQuestion",
  report: "releasePick.typeReport",
};

const STATE_TEXT: Readonly<Record<PickState, MessageKey>> = {
  ready: "releasePick.stateReady",
  blocked: "releasePick.stateBlocked",
  you: "releasePick.stateYou",
  running: "releasePick.stateRunning",
  held: "releasePick.stateHeld",
};

const SORT_TEXT: Readonly<Record<PickSort, MessageKey>> = {
  score: "releasePick.sortScore",
  priority: "releasePick.sortPriority",
  oldest: "releasePick.sortOldest",
  newest: "releasePick.sortNewest",
};

const refs = (numbers: readonly number[]) => formatList(numbers.map((n) => `#${String(n)}`));

/** The short age of an issue ("3 T.", "4 Mon.", "2 J."). */
function ageText(ms: number, locale: string): string {
  const { value, unit } = ageUnit(ms);
  return new Intl.NumberFormat(locale, { style: "unit", unit, unitDisplay: "narrow" }).format(
    value,
  );
}

type Body =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly text: string };

/** The next release, should the repo's list be gone while saving. */
const NEXT: ReleaseChoiceOption = {
  key: "next",
  destination: { kind: "next" },
  title: null,
  next: true,
};

/** The release choice's value for "Neues Release …": not a release, it opens the name dialog. */
const NEW_RELEASE = "new";

export function ReleaseAddDialog({
  targets,
  initial,
  issuesOf,
  membersOf,
  releasesOf,
  initialRelease = null,
  onCreate,
  onDone,
  onClose,
}: {
  /** Repos with planning on; more than one shows a picker. */
  readonly targets: readonly ReleaseTarget[];
  readonly initial: string;
  /** Open issues of a repo from the board's read model; `null` while it loads. */
  readonly issuesOf: (key: string) => readonly IssueModel[] | null;
  readonly membersOf: (key: string) => ReadonlySet<number>;
  /** The repo's open releases, the next one first (`ReleaseModel.releases`). */
  readonly releasesOf: (key: string) => readonly PlannedRelease[];
  /** The release to start at (a later release's "+"); `null` for the next one. */
  readonly initialRelease?: number | null;
  /** "Neues Release …": the name dialog takes over, the new release comes back preselected. */
  readonly onCreate: (target: ReleaseTarget) => void;
  readonly onDone: (
    target: ReleaseTarget,
    items: readonly ReleaseItem[],
    release: ReleaseChoiceOption,
    /** The save; the issues show at once and go again when it fails (#1817). */
    saving: Promise<unknown>,
  ) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const language = useLanguage();
  const now = useNow(60_000);
  const [key, setKey] = useState(initial);
  const [filter, setFilter] = useState<PickFilter>(NO_FILTER);
  const [sort, setSort] = useState<PickSort>("score");
  /** What the user picked; what those need comes along on its own. */
  const [chosen, setChosen] = useState<ReadonlySet<number>>(() => new Set());
  /** The row clicked last: a shift-click picks the rows from there (#1546). */
  const [anchor, setAnchor] = useState<number | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [bodies, setBodies] = useState<ReadonlyMap<number, Body>>(() => new Map());
  const [busy, setBusy] = useState(false);
  const target = targets.find((r) => r.key === key) ?? targets[0];
  const releases = useMemo(
    () => addChoices(target === undefined ? [] : releasesOf(target.key)),
    [releasesOf, target],
  );
  const [choice, setChoice] = useState<ReleaseChoiceKey>(() => addChoice(releases, initialRelease));
  const release = releases.find((o) => o.key === choice) ?? releases[0];
  const names = usePriorityNames();
  const steps = usePendingPriorities();
  const closing = useClosing();
  /** What a quick action just did or why it failed (#1818); read out once. */
  const [quick, setQuick] = useState<{ readonly text: string; readonly failed: boolean } | null>(
    null,
  );
  const listed = target === undefined ? null : issuesOf(target.key);
  // The board's open issues with what was just done here (#1818): a closed one is gone, a
  // changed priority shows (and sorts) at once, both until the read model has them.
  const issues = useMemo(() => {
    if (listed === null || target === undefined) return null;
    const keyOf = (n: number) => priorityKey(target.accountId, target.fullName, n);
    const at = Date.now();
    return listed
      .filter((i) => !isClosing(keyOf(i.number), closing, at))
      .map((i) => issueWithPending(keyOf(i.number), i, steps, names, at));
  }, [listed, target, closing, steps, names]);
  const members = useMemo(
    () => (target === undefined ? new Set<number>() : membersOf(target.key)),
    [membersOf, target],
  );
  // The open issues of the release the dialog adds to: what they need comes with the
  // suggestion too. A later release lists its own; the next one without a version is the scope.
  const inRelease = useMemo(() => {
    if (target === undefined) return [];
    const to = release?.destination;
    const planned =
      to?.kind === "release" ? releasesOf(target.key).find((r) => r.id === to.id) : undefined;
    return planned === undefined ? [...members] : openMembers(planned.items);
  }, [target, release, releasesOf, members]);
  const facts = useMemo(
    () =>
      issues === null || target === undefined ? null : pickFacts(issues, target.fullName, names),
    [issues, target, names],
  );
  const list = facts === null ? null : pickList(facts, members, filter, sort, CANDIDATE_LIMIT);
  const options = facts === null ? null : pickOptions(facts, members);
  const along = facts === null ? new Map<number, number>() : openNeeds(facts, members, chosen);
  const picked = facts === null ? chosen : withNeeds(facts, members, chosen);
  const sum = facts === null ? null : sizeSum(facts, picked);
  const suggested = facts === null ? new Set<number>() : suggestion(facts, members, inRelease);
  /** Issues the release's own issues need, by number, the member that needs it. */
  const forRelease =
    facts === null ? new Map<number, number>() : openNeeds(facts, members, inRelease);
  /** What the selection needs from other repositories: it never comes along, so it is named. */
  const elsewhere = facts === null ? [] : needsElsewhere(facts, members, picked);

  /** Opens or closes an issue's details; its text is read once from the forge (untrusted, plain). */
  const toggleDetails = (number: number) => {
    if (open === number) {
      setOpen(null);
      return;
    }
    setOpen(number);
    const known = bodies.get(number);
    if (target === undefined || (known !== undefined && known.state !== "failed")) return;
    setBodies((m) => new Map(m).set(number, { state: "loading" }));
    issueThread({ account: target.accountId, repo: target.fullName, number, kind: "issue" }).then(
      (thread) => {
        setBodies((m) =>
          new Map(m).set(number, { state: "ready", text: plainExcerpt(thread.issue.body) }),
        );
      },
      () => {
        setBodies((m) => new Map(m).set(number, { state: "failed" }));
      },
    );
  };

  const save = () => {
    if (busy || target === undefined || issues === null || picked.size === 0) return;
    setBusy(true);
    const numbers = [...picked];
    // Into the next release as before (#1439); into a later one by its milestone (#1683).
    const saving =
      release === undefined || release.next
        ? setReleaseMembership(target.accountId, target.fullName, numbers, true)
        : assignRelease(target.accountId, target.fullName, numbers, release.destination);
    const placed = facts === null ? new Map<number, number>() : addedVia(facts, picked);
    const items = issues
      .filter((i) => picked.has(i.number))
      .map((i): ReleaseItem => ({
        number: i.number,
        title: i.title,
        html_url: i.html_url,
        state:
          i.readiness === "in-progress" || i.readiness === "in-review" ? "in-progress" : "open",
        reason: release === undefined || release.next ? "label" : "milestone",
        ...(i.labels.length === 0 ? {} : { labels: i.labels }),
        // Below the issue that needs it at once, as the core lists it after its poll (#1824).
        ...withVia(placed.get(i.number)),
      }));
    // The release view shows them at once and takes them back when the save fails (#1817).
    onDone(target, items, release ?? releases[0] ?? NEXT, saving);
  };

  const targetOf = (number: number): IssueTarget | null =>
    target === undefined
      ? null
      : { account: target.accountId, repo: target.fullName, number, kind: "issue" };

  /** One priority step from an opened row (#1818): shown at once, taken back on a refusal. */
  const stepIssue = (issue: IssueModel, step: PriorityStep) => {
    const to = targetOf(issue.number);
    if (to === null || !canStep(priorityOf(issue.labels, names), step)) return;
    setQuick(null);
    stepPriority(to, issue.labels, step, names).then(
      (now) => {
        if (now === null) return;
        const name = `P${String(priorityOf(now, names))}`;
        setQuick({
          text: t("repoItems.priorityMoved", { number: issue.number, name }),
          failed: false,
        });
      },
      (err: unknown) => {
        setQuick({
          text: t("repoItems.priorityFailed", { number: issue.number, reason: errorText(err) }),
          failed: true,
        });
      },
    );
  };

  /** Closes an issue from an opened row (#1818), confirmed there: it leaves list and selection. */
  const closeOne = (number: number) => {
    const to = targetOf(number);
    if (to === null) return;
    setQuick(null);
    setOpen(null);
    const without = (all: ReadonlySet<number>) => new Set([...all].filter((n) => n !== number));
    setChosen(without);
    closeFromApp(to).then(
      () => {
        setQuick({ text: t("releasePick.closeDone", { number }), failed: false });
      },
      (err: unknown) => {
        setQuick({
          text: t("releasePick.closeFailed", { number, reason: errorText(err) }),
          failed: true,
        });
      },
    );
  };

  const toggle = (number: number, on: boolean, range: boolean) => {
    const order = list?.shown.map((f) => f.issue.number) ?? [];
    setChosen(pickRange(chosen, order, range ? anchor : null, number, on));
    setAnchor(number);
  };
  // Locked rows (they only come along) are no part of "select all" (#1541).
  const pickable = list === null ? [] : selectable(list.hits, along);
  const all = allState(pickable, picked);

  const sizeText =
    sum === null || sum.bySize.size === 0
      ? null
      : t("releasePick.sizes", {
          list: formatList([...sum.bySize].map(([s, n]) => `${String(n)} × ${s.toUpperCase()}`)),
        });

  const select = <V extends string>(
    id: string,
    label: MessageKey,
    value: V,
    values: readonly { readonly value: V; readonly text: string }[],
    onChange: (value: V) => void,
  ) => (
    <label className="release-pick__filter" htmlFor={`${ids}-${id}`}>
      <span className="release-pick__filter-name">{t(label)}</span>
      <select
        id={`${ids}-${id}`}
        className="input release-pick__select"
        value={value}
        disabled={busy}
        onChange={(event) => {
          onChange(event.target.value as V);
        }}
        data-testid={`release-add-${id}`}
      >
        {values.map((v) => (
          <option key={v.value} value={v.value}>
            {v.text}
          </option>
        ))}
      </select>
    </label>
  );

  return (
    <Sheet testId="release-add-dialog" busy={busy} titleId={`${ids}-title`} wide onClose={onClose}>
      <form
        className="release-pick"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {release === undefined || release.next || release.title === null
            ? t("releasePlan.addTitle")
            : t("releasePlan.addTitleTo", { title: release.title })}
        </h2>
        <p className="label-dialog__hint">
          {release === undefined || release.next || release.title === null
            ? t("releasePick.lead")
            : t("releasePick.leadTo", { title: release.title })}
        </p>
        {targets.length > 1 ? (
          <>
            <label className="label-dialog__field" htmlFor={`${ids}-repo`}>
              {t("releasePlan.addRepo")}
            </label>
            <select
              id={`${ids}-repo`}
              className="input release-dialog__select"
              value={target?.key ?? ""}
              disabled={busy}
              onChange={(event) => {
                setKey(event.target.value);
                setChoice(addChoice(addChoices(releasesOf(event.target.value)), null));
                setChosen(new Set());
                setFilter(NO_FILTER);
                setOpen(null);
              }}
              data-testid="release-add-repo"
            >
              {targets.map((r) => (
                <option key={r.key} value={r.key}>
                  {r.fullName}
                </option>
              ))}
            </select>
          </>
        ) : (
          <p className="release-dialog__repo" data-testid="release-add-repo-name">
            {target?.fullName}
          </p>
        )}
        <label className="label-dialog__field" htmlFor={`${ids}-release`}>
          {t("releasePlan.addRelease")}
        </label>
        <select
          id={`${ids}-release`}
          className="input release-dialog__select"
          value={release?.key ?? ""}
          disabled={busy || target === undefined}
          onChange={(event) => {
            if (event.target.value === NEW_RELEASE) {
              if (target !== undefined) onCreate(target);
              return;
            }
            setChoice(event.target.value as ReleaseChoiceKey);
          }}
          data-testid="release-add-release"
        >
          {releases.map((o) => (
            <option key={o.key} value={o.key}>
              {o.title === null
                ? t("releasePlan.moveNext")
                : o.next
                  ? `${o.title} (${t("releasePlan.moveIsNext")})`
                  : o.title}
            </option>
          ))}
          <option value={NEW_RELEASE}>{t("releasePlan.addNewRelease")}</option>
        </select>
        <label className="visually-hidden" htmlFor={`${ids}-search`}>
          {t("releasePlan.addSearch")}
        </label>
        <Input
          id={`${ids}-search`}
          type="search"
          {...searchInputProps}
          value={filter.query}
          placeholder={`${t("releasePlan.addSearch")}: ${t("releasePlan.addSearchHint")}`}
          disabled={busy}
          onChange={(event) => {
            setFilter({ ...filter, query: event.target.value });
          }}
          data-testid="release-add-search"
        />
        {options !== null && (
          <div className="release-pick__filters">
            {options.priorities.length > 1 &&
              select(
                "priority",
                "releasePick.filterPriority",
                filter.priority === null ? "" : String(filter.priority),
                [
                  { value: "", text: t("releasePick.filterAll") },
                  ...options.priorities.map((p) => ({
                    value: String(p),
                    text:
                      p === "none"
                        ? t("releasePick.priorityNone")
                        : t("releasePick.priorityHint", { n: p }),
                  })),
                ],
                (v) => {
                  setFilter({
                    ...filter,
                    priority: v === "" ? null : v === "none" ? "none" : Number(v),
                  });
                },
              )}
            {options.types.length > 1 &&
              select(
                "type",
                "releasePick.filterType",
                filter.type ?? "",
                [
                  { value: "", text: t("releasePick.filterAll") },
                  ...options.types.map((ty) => ({
                    value: ty,
                    text: ty === "none" ? t("releasePick.typeNone") : t(TYPE_TEXT[ty]),
                  })),
                ],
                (v) => {
                  setFilter({ ...filter, type: v === "" ? null : v });
                },
              )}
            {options.topics.length > 0 &&
              select(
                "topic",
                "releasePick.filterTopic",
                filter.topic ?? "",
                [
                  { value: "", text: t("releasePick.filterAll") },
                  ...options.topics.map((topic) => ({ value: topic, text: topic })),
                ],
                (v) => {
                  setFilter({ ...filter, topic: v === "" ? null : v });
                },
              )}
            {select(
              "sort",
              "releasePick.sort",
              sort,
              PICK_SORTS.map((s) => ({ value: s, text: t(SORT_TEXT[s]) })),
              setSort,
            )}
          </div>
        )}
        {list !== null && facts !== null && list.total > 0 && (
          <div className="release-pick__bar">
            {list.hits.length > 0 && (
              <label className="release-pick__all" data-testid="release-add-all-label">
                <input
                  type="checkbox"
                  // Every found one only comes along: all are in, nothing to click.
                  checked={all === "all" || pickable.length === 0}
                  // Some picked: the box shows a dash and says "mixed" (#1546).
                  ref={(el) => {
                    if (el !== null) el.indeterminate = all === "some";
                  }}
                  disabled={busy || pickable.length === 0}
                  onChange={() => {
                    setChosen(toggleAll(chosen, picked, pickable));
                  }}
                  data-testid="release-add-all"
                />
                <span>
                  {narrowed(filter)
                    ? tp("releasePick.selectFound", pickable.length || list.hits.length)
                    : tp("releasePick.selectAll", pickable.length || list.hits.length)}
                </span>
              </label>
            )}
            <span className="release-pick__count" data-testid="release-add-shown">
              {t("releasePick.shownOf", {
                shown: list.shown.length + list.more,
                total: list.total,
              })}
            </span>
            {filtered(filter) && (
              <button
                type="button"
                className="release-pick__link"
                disabled={busy}
                onClick={() => {
                  setFilter({ ...NO_FILTER, query: filter.query });
                }}
                data-testid="release-add-reset"
              >
                {t("releasePick.filterReset")}
              </button>
            )}
            <button
              type="button"
              className="release-pick__link release-pick__suggest"
              // Nothing to suggest (no p1 and nothing ready): no button that does nothing.
              disabled={busy || suggested.size === 0}
              title={t("releasePick.suggestHint")}
              aria-describedby={`${ids}-suggest`}
              onClick={() => {
                setChosen(suggested);
              }}
              data-testid="release-add-suggest"
            >
              {t("releasePick.suggest")}
            </button>
            <span className="visually-hidden" id={`${ids}-suggest`}>
              {t("releasePick.suggestHint")}
            </span>
          </div>
        )}
        {list === null || facts === null ? (
          <p className="label-dialog__hint" role="status" data-testid="release-add-loading">
            {t("releasePlan.addLoading")}
          </p>
        ) : list.shown.length === 0 ? (
          <p className="label-dialog__hint" role="status" data-testid="release-add-none">
            {list.total === 0 ? t("releasePlan.addNone") : t("releasePick.noMatch")}
          </p>
        ) : (
          // The scroll box is a div: a fieldset's scrolling content still lengthens the sheet
          // (#1807).
          <div className="release-pick__list" data-testid="release-add-list">
            <fieldset className="release-pick__group" disabled={busy}>
              <legend className="visually-hidden">{t("releasePlan.addTitle")}</legend>
              <ul className="release-pick__items">
                {list.shown.map((f) => (
                  <Candidate
                    key={f.issue.number}
                    facts={f}
                    ids={ids}
                    language={language}
                    now={now}
                    picked={picked.has(f.issue.number)}
                    along={along.get(f.issue.number)}
                    forRelease={forRelease.get(f.issue.number)}
                    open={open === f.issue.number}
                    body={bodies.get(f.issue.number)}
                    onToggle={(on, range) => {
                      toggle(f.issue.number, on, range);
                    }}
                    onOpen={() => {
                      toggleDetails(f.issue.number);
                    }}
                    names={names}
                    onStep={(step) => {
                      stepIssue(f.issue, step);
                    }}
                    onCloseIssue={() => {
                      closeOne(f.issue.number);
                    }}
                  />
                ))}
              </ul>
              {list.more > 0 && (
                <p className="label-dialog__hint" data-testid="release-add-more">
                  {tp("releasePlan.addMore", list.more)}
                </p>
              )}
            </fieldset>
          </div>
        )}
        {quick?.failed === true && (
          <ErrorBar message={quick.text} testId="release-add-quick-error" />
        )}
        <p className="visually-hidden" role="status" data-testid="release-add-quick">
          {quick?.failed === false ? quick.text : ""}
        </p>
        <p className="visually-hidden" role="status">
          {busy ? t("releasePlan.addBusy") : ""}
        </p>
        <div className="label-dialog__actions release-pick__actions">
          <p className="release-pick__summary" aria-live="polite" data-testid="release-add-summary">
            {picked.size > 0 && (
              <>
                <span>{tp("releasePick.selected", picked.size)}</span>
                {along.size > 0 && (
                  <span data-testid="release-add-joining">
                    {tp("releaseMembers.joining", along.size)}
                  </span>
                )}
                {elsewhere.length > 0 && (
                  <span className="release-pick__elsewhere" data-testid="release-add-elsewhere">
                    {t("releasePick.elsewhere", { list: formatList(elsewhere) })}
                  </span>
                )}
                {sizeText !== null && <span>{sizeText}</span>}
                {sum !== null && sum.unsized > 0 && sum.unsized < picked.size && (
                  <span>{tp("releasePick.unsized", sum.unsized)}</span>
                )}
                <button
                  type="button"
                  className="release-pick__link"
                  disabled={busy}
                  onClick={() => {
                    setChosen(new Set());
                    setAnchor(null);
                  }}
                  data-testid="release-add-clear"
                >
                  {t("releasePick.clear")}
                </button>
              </>
            )}
          </p>
          {/* The buttons stay together at the end; a narrow sheet puts the summary above them. */}
          <div className="release-pick__buttons">
            <Button
              variant="secondary"
              busy={busy}
              onClick={onClose}
              data-testid="release-add-cancel"
            >
              {t("releasePlan.cancel")}
            </Button>
            <Button
              variant="primary"
              type="submit"
              busy={busy}
              disabled={picked.size === 0}
              data-testid="release-add-submit"
            >
              {busy
                ? t("releasePlan.addBusy")
                : picked.size === 0
                  ? t("releasePlan.add")
                  : tp("releasePlan.addSubmit", picked.size)}
            </Button>
          </div>
        </div>
      </form>
    </Sheet>
  );
}

/** One candidate: checkbox, title and number, the facts in one quiet line, details on request. */
function Candidate({
  facts: f,
  ids,
  language,
  now,
  picked,
  along,
  forRelease,
  open,
  body,
  onToggle,
  onOpen,
  names,
  onStep,
  onCloseIssue,
}: {
  readonly facts: PickFacts;
  readonly ids: string;
  readonly language: string;
  readonly now: number;
  readonly picked: boolean;
  /** The picked issue it comes along for, if it is not picked itself. */
  readonly along: number | undefined;
  /** The issue of the release it is needed for, shown while it is picked. */
  readonly forRelease: number | undefined;
  readonly open: boolean;
  readonly body: Body | undefined;
  /** `range`: shift held, the rows from the last clicked one change too. */
  readonly onToggle: (on: boolean, range: boolean) => void;
  readonly onOpen: () => void;
  readonly names: PriorityNames;
  /** Raise or lower its priority (#1818). */
  readonly onStep: (step: PriorityStep) => void;
  /** Close it, after the row's own confirmation (#1818). */
  readonly onCloseIssue: () => void;
}) {
  const n = String(f.issue.number);
  const [asking, setAsking] = useState(false);
  const closeButton = useRef<HTMLButtonElement>(null);
  const yesButton = useRef<HTMLButtonElement>(null);
  // The confirmation takes the focus, so Enter confirms; "Abbrechen" gives it back.
  useEffect(() => {
    if (asking) yesButton.current?.focus();
  }, [asking]);
  const priority = priorityOf(f.issue.labels, names);
  const detailsId = `${ids}-details-${n}`;
  const factsId = `${ids}-facts-${n}`;

  const elsewhere = f.needsElsewhere;
  // Picked for an issue of the release: that one is named once, as "nötig für #n im Release".
  const forShown = along === undefined && picked ? forRelease : undefined;
  const waiting = f.waiting.filter((w) => w !== forShown);
  return (
    <li
      className="release-pick__item"
      data-picked={picked || undefined}
      data-testid={`release-add-row-${n}`}
    >
      <div className="release-pick__head">
        <input
          type="checkbox"
          id={`${ids}-pick-${n}`}
          checked={picked}
          disabled={along !== undefined}
          aria-describedby={factsId}
          data-testid={`release-add-issue-${n}`}
          onChange={(event) => {
            const native = event.nativeEvent;
            onToggle(event.target.checked, native instanceof MouseEvent && native.shiftKey);
          }}
        />
        {/* A long title ends in "…"; the tooltip has all of it (#1541). */}
        <label className="release-pick__title" htmlFor={`${ids}-pick-${n}`} title={f.issue.title}>
          <bdi>{f.issue.title}</bdi>
        </label>
        <span className="release-row__number">#{n}</span>
        <button
          type="button"
          className="board-icon-button release-pick__more"
          aria-expanded={open}
          aria-controls={detailsId}
          aria-label={t("releasePick.details", { number: n })}
          title={t("releasePick.details", { number: n })}
          onClick={onOpen}
          data-testid={`release-add-details-${n}`}
        >
          <Icon name={open ? "down" : "chevron"} />
        </button>
      </div>
      <p className="release-pick__facts" id={factsId}>
        <span className={`release-pick__state release-pick__state--${f.state}`}>
          {t(STATE_TEXT[f.state])}
        </span>
        {f.priority !== null && (
          <span
            className={`release-pick__chip release-pick__chip--p${String(f.priority)}`}
            title={t("releasePick.priorityHint", { n: f.priority })}
          >
            <span aria-hidden="true">P{f.priority}</span>
            <span className="visually-hidden">
              {t("releasePick.priorityHint", { n: f.priority })}
            </span>
          </span>
        )}
        {f.type !== null && <span className="release-pick__chip">{t(TYPE_TEXT[f.type])}</span>}
        {f.size !== null && (
          <span
            className="release-pick__chip"
            title={t("releasePick.sizeHint", { size: f.size.toUpperCase() })}
          >
            <span aria-hidden="true">{f.size.toUpperCase()}</span>
            <span className="visually-hidden">
              {t("releasePick.sizeHint", { size: f.size.toUpperCase() })}
            </span>
          </span>
        )}
        {(f.needs.length > 0 || elsewhere.length > 0) && (
          <span className="release-pick__dep" data-testid={`release-add-needs-${n}`}>
            {t("releasePick.needs", {
              list: formatList([...f.needs.map((d) => `#${String(d)}`), ...elsewhere]),
            })}
          </span>
        )}
        {waiting.length > 0 && (
          <span className="release-pick__dep" data-testid={`release-add-waiting-${n}`}>
            {t("releasePick.neededBy", { list: refs(waiting) })}
          </span>
        )}
        {along !== undefined && (
          <span className="release-pick__along" data-testid={`release-add-along-${n}`}>
            {t("releasePick.along", { number: String(along) })}
          </span>
        )}
        {forShown !== undefined && (
          <span className="release-pick__along" data-testid={`release-add-for-release-${n}`}>
            {t("releasePick.forRelease", { number: String(forShown) })}
          </span>
        )}
        {f.openedAt !== null && (
          <span
            className="release-pick__age"
            title={t("releasePick.age", { date: formatDate(new Date(f.openedAt)) })}
          >
            <span aria-hidden="true">{ageText(now - f.openedAt, language)}</span>
            <span className="visually-hidden">
              {t("releasePick.age", { date: formatDate(new Date(f.openedAt)) })}
            </span>
          </span>
        )}
      </p>
      {open && (
        <div className="release-pick__details" id={detailsId} data-testid={`release-add-body-${n}`}>
          {f.topics.length > 0 && (
            <p className="release-pick__topics">
              <span className="visually-hidden">{t("releasePick.labels")}: </span>
              {f.topics.map((topic) => (
                <span key={topic} className="release-pick__chip release-pick__chip--topic">
                  <bdi>{topic}</bdi>
                </span>
              ))}
            </p>
          )}
          <p className="release-pick__body" aria-live="polite">
            {body === undefined || body.state === "loading" ? (
              t("releasePick.detailsLoading")
            ) : body.state === "failed" ? (
              t("releasePick.detailsFailed")
            ) : body.text === "" ? (
              t("releasePick.detailsEmpty")
            ) : (
              <bdi>{body.text}</bdi>
            )}
          </p>
          <div className="release-pick__quick">
            {f.issue.html_url !== "" && (
              <button
                type="button"
                className="release-pick__link"
                onClick={() => void openUrl(f.issue.html_url)}
                data-testid={`release-add-forge-${n}`}
              >
                {t("releasePick.openForge")}
              </button>
            )}
            <span className="release-pick__priority" data-testid={`release-add-priority-${n}`}>
              <span>{t("releasePick.quickPriority", { name: `P${String(priority)}` })}</span>
              {(["up", "down"] as const).map((step) => {
                const can = canStep(priority, step);
                const label = t(
                  step === "up" ? "repoItems.priorityRaise" : "repoItems.priorityLower",
                  { number: n },
                );
                return (
                  <button
                    key={step}
                    type="button"
                    className="board-icon-button release-pick__step"
                    aria-label={label}
                    aria-disabled={!can}
                    title={
                      can
                        ? label
                        : t(
                            step === "up"
                              ? "repoItems.priorityAtTop"
                              : "repoItems.priorityAtBottom",
                          )
                    }
                    onClick={() => {
                      if (can) onStep(step);
                    }}
                    data-testid={`release-add-priority-${n}-${step}`}
                  >
                    <Icon name={step} />
                  </button>
                );
              })}
            </span>
            {asking ? (
              <span
                className="release-pick__ask"
                role="group"
                aria-label={t("releasePick.closeAsk", { number: n })}
              >
                <span>{t("releasePick.closeAsk", { number: n })}</span>
                <button
                  type="button"
                  className="release-pick__link release-pick__danger"
                  ref={yesButton}
                  onClick={onCloseIssue}
                  data-testid={`release-add-close-yes-${n}`}
                >
                  {t("releasePick.closeYes")}
                </button>
                <button
                  type="button"
                  className="release-pick__link"
                  onClick={() => {
                    setAsking(false);
                    closeButton.current?.focus();
                  }}
                  data-testid={`release-add-close-no-${n}`}
                >
                  {t("releasePick.closeNo")}
                </button>
              </span>
            ) : (
              <button
                type="button"
                ref={closeButton}
                className="release-pick__link"
                onClick={() => {
                  setAsking(true);
                }}
                data-testid={`release-add-close-${n}`}
              >
                {t("releasePick.closeIssue")}
              </button>
            )}
          </div>
        </div>
      )}
    </li>
  );
}

/** The `via` of an added item that sits below `top` (#1824); none for an item at the top. */
function withVia(top: number | undefined): { readonly via?: number } {
  return top === undefined ? {} : { via: top };
}
