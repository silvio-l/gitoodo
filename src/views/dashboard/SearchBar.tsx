// Search field and quick filters of the overview (#195). The field is the shared SearchField (the
// repo page uses it too); every active value shows as a removable chip. Rules live in ./search.ts.

import type { IssueState } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import {
  EMPTY_QUICK_FILTER,
  STATUSES,
  SIGNALS,
  activeQuickFilters,
  removeQuickFilter,
  toggleValue,
  type ActiveQuickFilter,
  type QuickFilter,
  type Signal,
} from "./search";
import { SearchField } from "../../ui/SearchField";
import "./SearchBar.css";

const STATUS_TEXT: Readonly<Record<IssueState, MessageKey>> = {
  open: "dashboard.statusOpen",
  in_progress: "dashboard.statusInProgress",
  in_review: "dashboard.statusInReview",
  blocked: "dashboard.statusBlocked",
  needs_user: "dashboard.statusNeedsUser",
};

const SIGNAL_TEXT: Readonly<Record<Signal, MessageKey>> = {
  question: "dashSearch.signalQuestion",
  failing: "dashSearch.signalFailing",
  conflict: "dashSearch.signalConflict",
  stale: "dashSearch.signalStale",
};

export interface RepoChoice {
  /** `account\0repo`, see search.ts. */
  readonly key: string;
  readonly label: string;
}

/** ASCII-safe part of a test id. */
function idPart(value: string): string {
  return value.split("\u0000").join("-");
}

function chipText(chip: ActiveQuickFilter, repos: readonly RepoChoice[]): string {
  switch (chip.kind) {
    case "query":
      return t("dashSearch.chipQuery", { query: chip.value });
    case "repo":
      return repos.find((r) => r.key === chip.value)?.label ?? chip.value.split("\u0000")[1] ?? "";
    case "status":
      return t(STATUS_TEXT[chip.value]);
    case "signal":
      return t(SIGNAL_TEXT[chip.value]);
    case "mine":
      return t("dashSearch.mine");
  }
}

export function SearchBar({
  filter,
  onChange,
  repos,
  status,
}: {
  readonly status?: string | null;
  readonly filter: QuickFilter;
  readonly onChange: (filter: QuickFilter) => void;
  readonly repos: readonly RepoChoice[];
}) {
  const chips = activeQuickFilters(filter);
  const freeRepos = repos.filter((r) => !filter.repos.includes(r.key));

  return (
    <div className="dash-search" role="search" data-testid="dashboard-search">
      <div className="dash-search__row">
        <SearchField
          className="dash-search__input"
          value={filter.query}
          label={t("dashSearch.label")}
          placeholder={t("dashSearch.placeholder")}
          onChange={(query) => {
            onChange({ ...filter, query });
          }}
          status={status ?? null}
          testId="dashboard-search-input"
        />
      </div>
      <div
        className="dash-search__quick"
        role="group"
        aria-label={t("dashSearch.quickLabel")}
        data-testid="dashboard-quick"
      >
        {freeRepos.length > 0 && (
          <select
            className="dash-search__repo"
            value=""
            aria-label={t("dashboard.repo")}
            onChange={(event) => {
              const key = event.target.value;
              if (key !== "") onChange({ ...filter, repos: [...filter.repos, key] });
            }}
            data-testid="dashboard-quick-repo"
          >
            <option value="">{t("dashSearch.repoAdd")}</option>
            {freeRepos.map((r) => (
              <option key={r.key} value={r.key}>
                {r.label}
              </option>
            ))}
          </select>
        )}
        <span className="dash-search__sep" aria-hidden="true" />
        {STATUSES.map((status) => (
          <button
            key={status}
            type="button"
            className="dash-search__toggle"
            aria-pressed={filter.statuses.includes(status)}
            onClick={() => {
              onChange({ ...filter, statuses: toggleValue(filter.statuses, status) });
            }}
            data-testid={`dashboard-quick-status-${status}`}
          >
            {t(STATUS_TEXT[status])}
          </button>
        ))}
        <span className="dash-search__sep" aria-hidden="true" />
        {SIGNALS.map((signal) => (
          <button
            key={signal}
            type="button"
            className="dash-search__toggle"
            aria-pressed={filter.signals.includes(signal)}
            onClick={() => {
              onChange({ ...filter, signals: toggleValue(filter.signals, signal) });
            }}
            data-testid={`dashboard-quick-signal-${signal}`}
          >
            {t(SIGNAL_TEXT[signal])}
          </button>
        ))}
        <span className="dash-search__sep" aria-hidden="true" />
        <button
          type="button"
          className="dash-search__toggle"
          aria-pressed={filter.mine}
          onClick={() => {
            onChange({ ...filter, mine: !filter.mine });
          }}
          data-testid="dashboard-quick-mine"
        >
          {t("dashSearch.mine")}
        </button>
      </div>
      {chips.length > 0 && (
        <ul
          className="dash-search__chips"
          aria-label={t("dashSearch.activeLabel")}
          data-testid="dashboard-quick-active"
        >
          {chips.map((chip) => {
            const name = chipText(chip, repos);
            return (
              <li key={`${chip.kind}-${chip.value}`} className="filter-chip">
                <span className="filter-chip__text">{name}</span>
                <button
                  type="button"
                  className="filter-chip__remove"
                  aria-label={t("dashSearch.chipRemove", { name })}
                  onClick={() => {
                    onChange(removeQuickFilter(filter, chip));
                  }}
                  data-testid={
                    chip.kind === "query"
                      ? "dashboard-quick-chip-query"
                      : `dashboard-quick-chip-${chip.kind}-${idPart(chip.value)}`
                  }
                >
                  <span aria-hidden="true">×</span>
                </button>
              </li>
            );
          })}
          {chips.length > 1 && (
            <li>
              <button
                type="button"
                className="dash-search__clear"
                onClick={() => {
                  onChange(EMPTY_QUICK_FILTER);
                }}
                data-testid="dashboard-quick-clear"
              >
                {t("dashSearch.clearAll")}
              </button>
            </li>
          )}
        </ul>
      )}
    </div>
  );
}
