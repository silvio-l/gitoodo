// Filter and sort bar of the list views (#61): a filter menu and a sort menu (both small popovers
// that close on Escape, outside click or when focus leaves the menu, #1068), one chip per active
// group and the "n of m" counter. The rules live in ./filterBarModel.ts, the filtering in core/listFilter.ts.

import { searchInputProps } from "./searchInput";
import { useEffect, useId, useRef, useState } from "react";
import { fitPanel } from "./panelFit";
import type { ReactNode } from "react";
import {
  VIEW_CAPS,
  type ListFilter,
  type ListPrefs,
  type ListViewId,
  type Period,
  type SortKey,
} from "../core/listFilter";
import type { AccountConfig, RepoRef } from "../core/types";
import { t, tp, type MessageKey } from "../i18n";
import {
  activeGroups,
  clearAll,
  clearGroup,
  closesOnFocusMove,
  filterCount,
  firstBadDate,
  readDateInput,
  REPO_SEARCH_FROM,
  sameRepoRef,
  searchRepos,
  toggle,
  toggleRepo,
  visibleGroups,
  type FilterGroup,
  type FocusTarget,
  type RepoOption,
} from "./filterBarModel";
import { focusLost } from "./focusRescue";
import { Notice } from "./Notice";
import { Button } from "./Button";
import "./FilterBar.css";

type CustomPeriod = Extract<Period, { kind: "custom" }>;
type DateEnd = "from" | "to";

/**
 * The two ends of a custom period (#1370): an incomplete or impossible date in a native date field
 * is named at the field (inline text, `aria-invalid`) and leaves that end open, so the period never
 * looks applied while it filters nothing. The marks reset when the fields leave the menu.
 */
function PeriodDates({
  idBase,
  prefix,
  period,
  onChange,
}: {
  idBase: string;
  prefix: string;
  period: CustomPeriod;
  onChange: (period: CustomPeriod) => void;
}) {
  const [invalid, setInvalid] = useState<Record<DateEnd, boolean>>({ from: false, to: false });

  const check = (end: DateEnd, input: HTMLInputElement, commit: boolean) => {
    const entry = readDateInput(input);
    setInvalid((prev) => (prev[end] === entry.invalid ? prev : { ...prev, [end]: entry.invalid }));
    if (commit && entry.value !== period[end]) onChange({ ...period, [end]: entry.value });
  };

  const errorId = (end: DateEnd) => `${idBase}-${end}-error`;
  const field = (end: DateEnd) => (
    <label className="filter-date">
      <span>{t(end === "from" ? "filter.periodFrom" : "filter.periodTo")}</span>
      <input
        type="date"
        value={period[end] ?? ""}
        max={end === "from" ? (period.to ?? undefined) : undefined}
        min={end === "to" ? (period.from ?? undefined) : undefined}
        aria-invalid={invalid[end] ? true : undefined}
        aria-describedby={invalid[end] ? errorId(end) : undefined}
        onChange={(event) => {
          check(end, event.currentTarget, true);
        }}
        onBlur={(event) => {
          check(end, event.currentTarget, false);
        }}
        data-testid={`${prefix}-period-${end}`}
      />
    </label>
  );
  const error = (end: DateEnd) =>
    invalid[end] && (
      <span
        className="filter-date-error"
        id={errorId(end)}
        role="alert"
        data-testid={`${prefix}-period-${end}-error`}
      >
        {t(end === "from" ? "filter.periodInvalidFrom" : "filter.periodInvalidTo")}
      </span>
    );

  return (
    <>
      <div className="filter-dates">
        {field("from")}
        {field("to")}
      </div>
      {error("from")}
      {error("to")}
    </>
  );
}

export interface FilterOption {
  readonly value: string;
  readonly label: string;
}

/** Accounts as filter options, labelled as in the settings. */
export function accountOptions(accounts: readonly AccountConfig[]): FilterOption[] {
  return accounts.map((a) => ({ value: a.id, label: a.label }));
}

interface FilterBarProps {
  readonly view: ListViewId;
  /** The choice with stale repos and accounts already dropped. */
  readonly prefs: ListPrefs;
  readonly onChange: (prefs: ListPrefs) => void;
  /** Every known repo with its item count, busy ones first (`repoOptions`). */
  readonly repos: readonly RepoOption[];
  readonly accounts: readonly FilterOption[];
  /** Bar counter; leave out when the view head already shows "n of m" (#109). */
  readonly count?: { readonly shown: number; readonly total: number };
}

const GROUP_TEXT: Readonly<Record<FilterGroup, MessageKey>> = {
  repos: "filter.groupRepos",
  accounts: "filter.groupAccounts",
  period: "filter.groupPeriod",
  status: "filter.groupStatus",
  questionKind: "filter.groupQuestionKind",
  deadline: "filter.groupDeadline",
  subject: "filter.groupSubject",
};

const SORT_TEXT: Readonly<Record<SortKey, MessageKey>> = {
  newest: "filter.sortNewest",
  oldest: "filter.sortOldest",
  project: "filter.sortProject",
  urgency: "filter.sortUrgency",
};

/** Fixed order rules a view applies on top of the chosen sort, named in the sort menu (#1066). */
const SORT_RULES: Readonly<Partial<Record<ListViewId, MessageKey>>> = {
  questions: "filter.sortRulesQuestions",
};

const STATUS_TEXT: Readonly<Record<ListViewId, Readonly<Record<string, MessageKey>>>> = {
  questions: { open: "filter.statusOpenQuestion", answered: "filter.statusAnswered" },
  dashboard: {},
};

const FIXED_OPTIONS = {
  questionKind: [
    { value: "format", label: "filter.kindFormat" },
    { value: "free", label: "filter.kindFree" },
  ],
  deadline: [
    { value: "overdue", label: "filter.deadlineOverdue" },
    { value: "week", label: "filter.deadlineWeek" },
    { value: "none", label: "filter.deadlineNone" },
  ],
  subject: [
    { value: "issue", label: "filter.subjectIssue" },
    { value: "pull", label: "filter.subjectPull" },
  ],
} as const satisfies Record<string, readonly { value: string; label: MessageKey }[]>;

type PeriodChoice = "any" | "today" | "days-7" | "days-30" | "custom";

const PERIOD_CHOICES: readonly { value: PeriodChoice; label: MessageKey }[] = [
  { value: "any", label: "filter.periodAny" },
  { value: "today", label: "filter.periodToday" },
  { value: "days-7", label: "filter.periodDays7" },
  { value: "days-30", label: "filter.periodDays30" },
  { value: "custom", label: "filter.periodCustom" },
];

function periodChoice(period: Period): PeriodChoice {
  return period.kind === "days" ? `days-${String(period.days) as "7" | "30"}` : period.kind;
}

function periodOf(choice: PeriodChoice, current: Period): Period {
  switch (choice) {
    case "any":
    case "today":
      return { kind: choice };
    case "days-7":
      return { kind: "days", days: 7 };
    case "days-30":
      return { kind: "days", days: 30 };
    case "custom":
      return current.kind === "custom" ? current : { kind: "custom", from: null, to: null };
  }
}

/** Ids may only carry letters, digits, `-` and `_`. */
function idPart(value: string): string {
  return value.replace(/[^A-Za-z0-9_-]/g, "-");
}

function repoId(repo: RepoRef): string {
  return idPart(`${repo.account_id}-${repo.full_name}`);
}

/** A few values in full, the rest as "+n", so a chip stays one line. */
function listText(values: readonly string[]): string {
  if (values.length <= 2) return values.join(", ");
  return `${values.slice(0, 2).join(", ")} +${String(values.length - 2)}`;
}

function Check({
  testId,
  checked,
  label,
  onChange,
  type = "checkbox",
  name,
  meta,
}: {
  readonly testId: string;
  readonly checked: boolean;
  readonly label: string;
  readonly onChange: () => void;
  readonly type?: "checkbox" | "radio";
  readonly name?: string;
  /** Trailing detail after the label (the item count of a repo). */
  readonly meta?: ReactNode;
}) {
  return (
    <label className="filter-option">
      <input type={type} name={name} checked={checked} onChange={onChange} data-testid={testId} />
      <span className="filter-option__label">{label}</span>
      {meta}
    </label>
  );
}

/**
 * Repo group (#134): every known repo, busy ones first with their item count, quiet ones after
 * under a small heading. Long lists get a search field on top; the query lives only while the
 * menu is open.
 */
function RepoGroup({
  legend,
  prefix,
  options,
  chosen,
  label,
  onToggle,
}: {
  readonly legend: string;
  readonly prefix: string;
  readonly options: readonly RepoOption[];
  readonly chosen: readonly RepoRef[];
  readonly label: (repo: RepoRef) => string;
  readonly onToggle: (repo: RepoRef) => void;
}) {
  const [query, setQuery] = useState("");
  const searchId = useId();
  const withSearch = options.length >= REPO_SEARCH_FROM;
  const shown = withSearch ? searchRepos(options, query, label) : options;
  const firstQuiet = shown.findIndex((o) => o.count <= 0);
  const showQuietHead = firstQuiet > 0;

  return (
    <fieldset className="filter-group" data-testid={`${prefix}-repos`}>
      <legend className="filter-group__legend">{legend}</legend>
      {withSearch && (
        <div className="filter-search">
          <label htmlFor={searchId} className="visually-hidden">
            {t("filter.repoSearchLabel")}
          </label>
          <input
            id={searchId}
            type="search"
            {...searchInputProps}
            className="filter-search__input"
            value={query}
            placeholder={t("filter.repoSearch")}
            onChange={(event) => {
              setQuery(event.target.value);
            }}
            onKeyDown={(event) => {
              // Escape first empties the field; only an empty field lets it close the menu.
              if (event.key === "Escape" && query !== "") {
                event.preventDefault();
                event.stopPropagation();
                setQuery("");
              }
            }}
            data-testid={`${prefix}-repos-search`}
          />
        </div>
      )}
      {shown.length === 0 && (
        <p className="filter-group__note" role="status" data-testid={`${prefix}-repos-no-match`}>
          {t("filter.repoNoMatch")}
        </p>
      )}
      {shown.map((option, index) => (
        <div key={repoId(option.repo)} className="filter-group__item">
          {showQuietHead && index === firstQuiet && (
            <p className="filter-group__sub" aria-hidden="true">
              {t("filter.repoQuiet")}
            </p>
          )}
          <Check
            testId={`${prefix}-repos-${repoId(option.repo)}`}
            checked={chosen.some((r) => sameRepoRef(r, option.repo))}
            label={label(option.repo)}
            onChange={() => {
              onToggle(option.repo);
            }}
            meta={
              <span
                className="filter-option__count"
                data-testid={`${prefix}-repos-${repoId(option.repo)}-count`}
              >
                <span aria-hidden="true">{option.count > 0 ? String(option.count) : ""}</span>
                <span className="visually-hidden">{tp("filter.repoItems", option.count)}</span>
              </span>
            }
          />
        </div>
      ))}
    </fieldset>
  );
}

function Group({ legend, children }: { readonly legend: string; readonly children: ReactNode }) {
  return (
    <fieldset className="filter-group">
      <legend className="filter-group__legend">{legend}</legend>
      {children}
    </fieldset>
  );
}

function CloseIcon() {
  return (
    <svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true">
      <path
        d="M4 4l8 8M12 4l-8 8"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
      />
    </svg>
  );
}

type Menu = "filter" | "sort";

export function FilterBar({ view, prefs, onChange, repos, accounts, count }: FilterBarProps) {
  const [open, setOpen] = useState<Menu | null>(null);
  const wrapRef = useRef<HTMLElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const filterToggle = useRef<HTMLButtonElement>(null);
  const sortToggle = useRef<HTMLButtonElement>(null);
  const baseId = useId();
  const caps = VIEW_CAPS[view];
  const { filter } = prefs;
  const p = `${view}-filter`;

  const setFilter = (next: ListFilter) => {
    onChange({ ...prefs, filter: next });
  };

  const close = (refocus: boolean) => {
    const which = open;
    setOpen(null);
    if (refocus) (which === "sort" ? sortToggle : filterToggle).current?.focus();
  };

  // Opening a menu moves the focus into it: to the chosen sort, or the first control of the
  // filter menu (the repo search when there is one).
  useEffect(() => {
    if (open === null) return;
    const panel = panelRef.current;
    if (panel) fitPanel(panel);
    const target =
      (open === "sort" ? panel?.querySelector<HTMLElement>("input:checked[type=radio]") : null) ??
      panel?.querySelector<HTMLElement>("input, button");
    if (open === "sort" || target?.closest(".filter-group") !== null) target?.focus();
  }, [open]);

  // A press outside the bar closes the menu without taking the focus.
  useEffect(() => {
    if (open === null) return;
    const onDown = (event: PointerEvent) => {
      if (!(event.target instanceof Node) || wrapRef.current?.contains(event.target) !== true) {
        setOpen(null);
      }
    };
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("pointerdown", onDown);
    };
  }, [open]);

  const accountLabel = (id: string) => accounts.find((a) => a.value === id)?.label ?? id;
  const ambiguous = (repo: RepoRef) =>
    repos.some(({ repo: r }) => r.full_name === repo.full_name && r.account_id !== repo.account_id);
  const repoLabel = (repo: RepoRef) =>
    ambiguous(repo) ? `${repo.full_name} (${accountLabel(repo.account_id)})` : repo.full_name;
  const statusLabel = (value: string) => {
    const key = STATUS_TEXT[view][value];
    return key === undefined ? value : t(key);
  };
  const fixedLabel = (group: keyof typeof FIXED_OPTIONS, value: string) => {
    const option = FIXED_OPTIONS[group].find((o) => o.value === value);
    return option === undefined ? value : t(option.label);
  };

  const periodText = (period: Period): string => {
    if (period.kind !== "custom") {
      const choice = PERIOD_CHOICES.find((c) => c.value === periodChoice(period));
      return choice === undefined ? "" : t(choice.label);
    }
    const open = t("filter.periodOpenEnd");
    return t("filter.periodRange", { from: period.from ?? open, to: period.to ?? open });
  };

  const valueText = (group: FilterGroup): string => {
    switch (group) {
      case "repos":
        return listText(filter.repos.map(repoLabel));
      case "accounts":
        return listText(filter.accounts.map(accountLabel));
      case "period":
        return periodText(filter.period);
      case "status":
        return listText(filter.status.map(statusLabel));
      case "questionKind":
      case "deadline":
      case "subject":
        return listText(filter[group].map((v) => fixedLabel(group, v)));
    }
  };

  const counts = { repos: repos.length, accounts: accounts.length };
  const groups = visibleGroups(view, counts, filter);
  const active = activeGroups(view, filter);
  const counter = count === undefined ? null : filterCount(count.shown, count.total, active.length);
  const canSort = caps.sorts.length > 1;
  const rules = SORT_RULES[view];
  const panelId = `${baseId}-panel`;

  const renderGroup = (group: FilterGroup) => {
    const legend = t(GROUP_TEXT[group]);
    switch (group) {
      case "repos":
        return (
          <RepoGroup
            key={group}
            legend={legend}
            prefix={p}
            options={repos}
            chosen={filter.repos}
            label={repoLabel}
            onToggle={(repo) => {
              setFilter({ ...filter, repos: toggleRepo(filter.repos, repo) });
            }}
          />
        );
      case "accounts":
        return (
          <Group key={group} legend={legend}>
            {accounts.map((account) => (
              <Check
                key={account.value}
                testId={`${p}-accounts-${idPart(account.value)}`}
                checked={filter.accounts.includes(account.value)}
                label={account.label}
                onChange={() => {
                  setFilter({ ...filter, accounts: toggle(filter.accounts, account.value) });
                }}
              />
            ))}
          </Group>
        );
      case "period": {
        const current = filter.period;
        return (
          <Group key={group} legend={legend}>
            {PERIOD_CHOICES.map((choice) => (
              <Check
                key={choice.value}
                type="radio"
                name={`${baseId}-period`}
                testId={`${p}-period-${choice.value}`}
                checked={periodChoice(current) === choice.value}
                label={t(choice.label)}
                onChange={() => {
                  setFilter({ ...filter, period: periodOf(choice.value, current) });
                }}
              />
            ))}
            {current.kind === "custom" && (
              <PeriodDates
                idBase={`${baseId}-period`}
                prefix={p}
                period={current}
                onChange={(period) => {
                  setFilter({ ...filter, period });
                }}
              />
            )}
          </Group>
        );
      }
      case "status":
        return (
          <Group key={group} legend={legend}>
            {caps.status.map((value) => (
              <Check
                key={value}
                testId={`${p}-status-${value}`}
                checked={filter.status.includes(value)}
                label={statusLabel(value)}
                onChange={() => {
                  setFilter({ ...filter, status: toggle(filter.status, value) });
                }}
              />
            ))}
          </Group>
        );
      case "questionKind":
        return (
          <Group key={group} legend={legend}>
            {FIXED_OPTIONS.questionKind.map((o) => (
              <Check
                key={o.value}
                testId={`${p}-questionKind-${o.value}`}
                checked={filter.questionKind.includes(o.value)}
                label={t(o.label)}
                onChange={() => {
                  setFilter({ ...filter, questionKind: toggle(filter.questionKind, o.value) });
                }}
              />
            ))}
          </Group>
        );
      case "deadline":
        return (
          <Group key={group} legend={legend}>
            {FIXED_OPTIONS.deadline.map((o) => (
              <Check
                key={o.value}
                testId={`${p}-deadline-${o.value}`}
                checked={filter.deadline.includes(o.value)}
                label={t(o.label)}
                onChange={() => {
                  setFilter({ ...filter, deadline: toggle(filter.deadline, o.value) });
                }}
              />
            ))}
          </Group>
        );
      case "subject":
        return (
          <Group key={group} legend={legend}>
            {FIXED_OPTIONS.subject.map((o) => (
              <Check
                key={o.value}
                testId={`${p}-subject-${o.value}`}
                checked={filter.subject.includes(o.value)}
                label={t(o.label)}
                onChange={() => {
                  setFilter({ ...filter, subject: toggle(filter.subject, o.value) });
                }}
              />
            ))}
          </Group>
        );
    }
  };

  // Without a real choice (one repo, one account on the dashboard) the bar would be empty.
  if (groups.length === 0 && !canSort) return null;

  return (
    <section
      ref={wrapRef}
      className="filter-bar"
      aria-label={t("filter.barLabel")}
      onKeyDown={(event) => {
        if (event.key === "Escape" && open !== null) {
          event.preventDefault();
          close(true);
        }
      }}
      onBlur={(event) => {
        if (open === null) return;
        const next = event.relatedTarget;
        const toggle = (open === "sort" ? sortToggle : filterToggle).current;
        const where: FocusTarget = !(next instanceof Node)
          ? "unknown"
          : panelRef.current?.contains(next) === true
            ? "panel"
            : next === toggle
              ? "toggle"
              : "elsewhere";
        if (closesOnFocusMove(where)) setOpen(null);
      }}
      data-testid={`${p}-bar`}
    >
      <div className="filter-bar__row">
        {groups.length > 0 && (
          <Button
            ref={filterToggle}
            variant="secondary"
            className={`filter-bar__toggle${
              active.length > 0 ? " filter-bar__toggle--active" : ""
            }`}
            aria-expanded={open === "filter"}
            aria-controls={open === "filter" ? panelId : undefined}
            onClick={() => {
              setOpen((m) => (m === "filter" ? null : "filter"));
            }}
            data-testid={`${p}-toggle`}
          >
            {active.length > 0
              ? t("filter.filterActive", { count: active.length })
              : t("filter.filter")}
          </Button>
        )}
        {canSort && (
          <Button
            ref={sortToggle}
            variant="secondary"
            className="filter-bar__toggle filter-bar__sort"
            aria-expanded={open === "sort"}
            aria-controls={open === "sort" ? panelId : undefined}
            onClick={() => {
              setOpen((m) => (m === "sort" ? null : "sort"));
            }}
            data-testid={`${view}-sort-toggle`}
          >
            {t("filter.sort", { sort: t(SORT_TEXT[prefs.sort]) })}
          </Button>
        )}
        <span className="filter-bar__count" aria-live="polite" data-testid={`${p}-count`}>
          {counter !== null && (
            <>
              <span aria-hidden="true">{t("filter.count", counter)}</span>
              <span className="visually-hidden">{t("filter.countLabel", counter)}</span>
            </>
          )}
        </span>

        {open === "filter" && (
          <div
            ref={panelRef}
            id={panelId}
            className="filter-panel"
            role="dialog"
            aria-label={t("filter.panelLabel")}
            data-testid={`${p}-panel`}
          >
            {groups.map(renderGroup)}
            <div className="filter-panel__footer">
              <Button
                variant="primary"
                onClick={() => {
                  // "Done" does not close over a refused date (#1370): the field keeps its mark
                  // (set on leaving it) and gets the focus back, so the entry is not lost silently.
                  const dates =
                    panelRef.current?.querySelectorAll<HTMLInputElement>('input[type="date"]');
                  const bad = firstBadDate(dates === undefined ? [] : Array.from(dates));
                  if (bad !== undefined) {
                    bad.focus();
                    return;
                  }
                  close(true);
                }}
                data-testid={`${p}-close`}
              >
                {t("filter.close")}
              </Button>
            </div>
          </div>
        )}
        {open === "sort" && (
          <div
            ref={panelRef}
            id={panelId}
            className="filter-panel filter-panel--sort"
            role="dialog"
            aria-label={t("filter.sortPanelLabel")}
            data-testid={`${view}-sort-panel`}
          >
            <fieldset
              className="filter-group"
              aria-describedby={rules === undefined ? undefined : `${baseId}-sort-rules`}
            >
              <legend className="visually-hidden">{t("filter.sortPanelLabel")}</legend>
              {caps.sorts.map((key) => (
                <label className="filter-option" key={key}>
                  <input
                    type="radio"
                    name={`${baseId}-sort`}
                    checked={prefs.sort === key}
                    onChange={() => {
                      onChange({ ...prefs, sort: key });
                    }}
                    onClick={(event) => {
                      // A pointer click picks and closes; arrow keys only move the choice.
                      if (event.detail > 0) close(true);
                    }}
                    data-testid={`${view}-sort-${key}`}
                  />
                  <span className="filter-option__label">{t(SORT_TEXT[key])}</span>
                </label>
              ))}
            </fieldset>
            {rules !== undefined && (
              <p
                id={`${baseId}-sort-rules`}
                className="filter-group__note filter-panel__rules"
                data-testid={`${view}-sort-rules`}
              >
                {t(rules)}
              </p>
            )}
          </div>
        )}
      </div>

      {active.length > 0 && (
        <div className="filter-chips">
          <ul className="filter-chips__list">
            {active.map((group) => {
              const name = t(GROUP_TEXT[group]);
              return (
                <li key={group} className="filter-chip" data-testid={`${p}-chip-${group}`}>
                  <span className="filter-chip__text">
                    <span className="filter-chip__group">{name}:</span> {valueText(group)}
                  </span>
                  <button
                    type="button"
                    className="filter-chip__remove"
                    aria-label={t("filter.chipRemove", { group: name })}
                    title={t("filter.chipRemove", { group: name })}
                    onClick={() => {
                      setFilter(clearGroup(filter, group));
                      filterToggle.current?.focus();
                    }}
                    data-testid={`${p}-chip-${group}-remove`}
                  >
                    <CloseIcon />
                  </button>
                </li>
              );
            })}
          </ul>
          <Button
            variant="secondary"
            className="filter-chips__reset"
            aria-label={t("filter.resetAllLabel")}
            onClick={() => {
              setFilter(clearAll());
              filterToggle.current?.focus();
            }}
            data-testid={`${p}-reset-all`}
          >
            {t("filter.resetAll")}
          </Button>
        </div>
      )}
    </section>
  );
}

/**
 * Empty state while filters hide every item, with a way back. The reset button leaves with the
 * empty state, so the filter toggle takes the focus, as after the chips' reset (#1158).
 */
export function FilterEmpty({
  view,
  onReset,
}: {
  readonly view: ListViewId;
  readonly onReset: () => void;
}) {
  return (
    <Notice
      testId={`${view}-filter-empty`}
      title={t("filter.emptyTitle")}
      text={t("filter.emptyText")}
      action={{
        label: t("filter.emptyReset"),
        onClick: () => {
          onReset();
          requestAnimationFrame(() => {
            if (!focusLost(document.activeElement, document.body)) return;
            document.querySelector<HTMLElement>(`[data-testid="${view}-filter-toggle"]`)?.focus();
          });
        },
        testId: `${view}-filter-empty-reset`,
      }}
    />
  );
}
