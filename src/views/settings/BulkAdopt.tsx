// Adopt several or all repos of an account in one go from the setup assistant (#590). Nothing
// is written before the user confirms; each selected repo then gets its labels (legacy names
// renamed, missing ones created) and is switched on with the chosen backlog handling.
import { useEffect, useState } from "react";
import { searchInputProps } from "../../ui/searchInput";
import { listRepos, type Backlog } from "../../core/api";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { BACKLOG_CHOICES, BACKLOG_DEFAULT, BACKLOG_LABEL } from "./backlogModel";
import { LabelPreview } from "./LabelPreview";
import {
  filterRepos,
  ownerSelected,
  owners,
  toggleOwner,
  toggleRepo,
  type BulkState,
} from "./bulkSelection";

export function BulkAdopt({
  account,
  exclude,
  disabled,
  onRun,
}: {
  readonly account: string;
  /** Repos already handled by the assistant (the target); not offered again. */
  readonly exclude: readonly string[];
  readonly disabled: boolean;
  /** Adopts the repos in order, reporting each; resolves once all are through. */
  readonly onRun: (
    repos: readonly string[],
    backlog: Backlog,
    report: (repo: string, state: BulkState) => void,
  ) => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const [loaded, setLoaded] = useState<{
    readonly key: string;
    readonly list: readonly string[] | "failed";
  } | null>(null);
  const [query, setQuery] = useState("");
  const [backlog, setBacklog] = useState<Backlog>(BACKLOG_DEFAULT);
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [progress, setProgress] = useState<Readonly<Record<string, BulkState>>>({});
  const [running, setRunning] = useState(false);
  const [round, setRound] = useState(0);
  const skip = exclude.join("\n");
  const key = `${account}\n${String(round)}\n${skip}`;

  useEffect(() => {
    if (!open) return;
    let live = true;
    const hidden = skip.split("\n");
    listRepos(account).then(
      (list) => {
        if (live) setLoaded({ key, list: list.filter((r) => !hidden.includes(r)) });
      },
      () => {
        if (live) setLoaded({ key, list: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [open, account, skip, key]);

  const repos = loaded?.key !== key ? "loading" : loaded.list;
  if (!open) {
    return (
      <div className="setup-repos" data-testid="setup-bulk">
        <p className="wizard-hint">{t("setup.bulkHint")}</p>
        <Button
          variant="secondary"
          disabled={disabled}
          onClick={() => {
            setOpen(true);
          }}
          data-testid="setup-bulk-open"
        >
          {t("setup.bulkOpen")}
        </Button>
      </div>
    );
  }
  const visible = repos === "loading" || repos === "failed" ? [] : filterRepos(repos, query);
  const chosen = visible.length === 0 ? [] : [...selected].filter((r) => repos.includes(r));
  const run = () => {
    setRunning(true);
    setProgress(Object.fromEntries(chosen.map((r): [string, BulkState] => [r, "waiting"])));
    void onRun(chosen, backlog, (repo, state) => {
      setProgress((p) => ({ ...p, [repo]: state }));
    }).finally(() => {
      setRunning(false);
      setSelected(new Set());
    });
  };
  return (
    <fieldset className="setup-map" data-testid="setup-bulk" disabled={disabled || running}>
      <legend className="wizard-label">{t("setup.bulkTitle")}</legend>
      <p className="settings-switch__hint">{t("setup.bulkListHint")}</p>
      {repos === "loading" && (
        <p className="wizard-hint" role="status">
          {t("setup.reposLoading")}
        </p>
      )}
      {repos === "failed" && (
        <ErrorBar
          message={t("setup.reposFailed")}
          actionLabel={t("setup.retry")}
          onAction={() => {
            setRound((n) => n + 1);
          }}
          testId="setup-bulk-error"
        />
      )}
      {repos !== "loading" && repos !== "failed" && (
        <>
          <label className="wizard-field">
            <span className="wizard-label">{t("repoDetail.search")}</span>
            <input
              className="input"
              type="search"
              {...searchInputProps}
              value={query}
              placeholder={t("repoDetail.searchPlaceholder")}
              onChange={(e) => {
                setQuery(e.target.value);
              }}
              data-testid="setup-bulk-search"
            />
          </label>
          <ul className="setup-map__rows" data-testid="setup-bulk-owners">
            {owners(visible).map((owner) => (
              <li key={owner} className="setup-map__row">
                <label>
                  <input
                    type="checkbox"
                    checked={ownerSelected(selected, visible, owner)}
                    onChange={() => {
                      setSelected((s) => toggleOwner(s, visible, owner));
                    }}
                    data-testid={`setup-bulk-owner-${owner}`}
                  />{" "}
                  {t("setup.bulkAllOf", { owner })}
                </label>
              </li>
            ))}
          </ul>
          <ul className="setup-map__rows" data-testid="setup-bulk-list">
            {visible.map((repo) => (
              <li key={repo} className="setup-map__row">
                <label>
                  <input
                    type="checkbox"
                    checked={selected.has(repo)}
                    onChange={() => {
                      setSelected((s) => toggleRepo(s, repo));
                    }}
                    data-testid={`setup-bulk-repo-${repo}`}
                  />{" "}
                  <code dir="ltr">{repo}</code>
                </label>
              </li>
            ))}
          </ul>
        </>
      )}
      {repos !== "loading" && repos !== "failed" && (
        <div role="radiogroup" aria-label={t("setup.bulkBacklog")} data-testid="setup-bulk-backlog">
          <p className="wizard-label">{t("setup.bulkBacklog")}</p>
          {BACKLOG_CHOICES.map((choice) => (
            <label key={choice} className="backlog-choice__option">
              <input
                type="radio"
                name="setup-bulk-backlog"
                checked={backlog === choice}
                onChange={() => {
                  setBacklog(choice);
                }}
                data-testid={`setup-bulk-backlog-${choice}`}
              />
              <span className="backlog-choice__label">{t(BACKLOG_LABEL[choice])}</span>
            </label>
          ))}
        </div>
      )}
      {!running && chosen.length > 0 && (
        <LabelPreview
          targets={chosen.map((repo) => ({ account, repo }))}
          testId="setup-bulk-labels"
        />
      )}
      {Object.keys(progress).length > 0 && (
        <ul className="setup-map__rows" role="status" data-testid="setup-bulk-progress">
          {Object.entries(progress).map(([repo, state]) => (
            <li key={repo} className="setup-map__row" data-testid={`setup-bulk-state-${repo}`}>
              <code dir="ltr">{repo}</code> · {t(`setup.bulk_${state}`)}
            </li>
          ))}
        </ul>
      )}
      <div className="setup-actions">
        <Button
          variant="primary"
          busy={running}
          disabled={chosen.length === 0}
          aria-busy={running}
          onClick={run}
          data-testid="setup-bulk-run"
        >
          {running ? t("setup.working") : tp("setup.bulkRun", chosen.length)}
        </Button>
      </div>
    </fieldset>
  );
}
