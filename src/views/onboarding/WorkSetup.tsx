// Onboarding step "Which repos should Gitoodo work on?" (#337 first run): every repo picked for
// reading is listed unticked, so no work starts by surprise; only the ticked ones are switched
// on by the setup that follows. The same step sets how many workers run at once, small to start.

import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import {
  dispatcherSettings,
  getSettings,
  listRepos,
  repoStates,
  saveDispatcherSettings,
  type DispatcherForm,
} from "../../core/api";
import type { AccountConfig } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { SearchField } from "../../ui/SearchField";
import { Field } from "../settings/HostParts";
import { scopeId } from "../settings/model";
import { activeKeys, filterTargets, proposedWorkers, setAll, shownKeys } from "./firstRun";
import { loadTargets, targetKey, type AccountRepos, type SetupTarget } from "./setupRun";
import { workerCount } from "./WorkersSetup";
import { DEFAULT_MAX_WORKERS, needsBulkConfirm } from "../../state/halt";
import { BulkActivateDialog } from "../shell/BulkActivateDialog";

const ID = "onboarding-work";

/** Above this many repos the list gets a search field. */
const SEARCH_FROM = 8;

export interface WorkSetup {
  readonly busy: boolean;
  readonly fields: ReactNode;
  /** Stores the worker count; resolves the picked repos, or `null` when the step may not go on. */
  readonly apply: () => Promise<ReadonlySet<string> | null>;
}

/**
 * `earlier`: the repos ticked when this step was left before in this session (`null` on the
 * first visit), so going back to it keeps them (#362).
 */
export function useWorkSetup(
  accounts: readonly AccountConfig[],
  earlier: ReadonlySet<string> | null = null,
): WorkSetup {
  // Read once when the list loads; a later change of the prop does not reset the ticks.
  const earlierRef = useRef(earlier);
  const [targets, setTargets] = useState<readonly SetupTarget[] | "loading" | "failed">("loading");
  const [round, setRound] = useState(0);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(() => new Set());
  // What already worked before this step: only newly ticked repos count as switched on.
  const [initial, setInitial] = useState<ReadonlySet<string>>(() => new Set());
  // Many repos ticked at once ask first (count, parallel workers); resolves with the answer.
  const [confirm, setConfirm] = useState<{
    readonly count: number;
    readonly max: number;
    readonly answer: (ok: boolean) => void;
  } | null>(null);
  const [needle, setNeedle] = useState("");
  const [form, setForm] = useState<DispatcherForm | null>(null);
  const [count, setCount] = useState("");
  const [countInvalid, setCountInvalid] = useState(false);
  const countRef = useRef<HTMLInputElement>(null);
  // A refused count moves focus to its field, so the error is read out and not just shown (#1117).
  const focusCount = () => {
    setTimeout(() => countRef.current?.focus(), 0);
  };
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const listId = useId();

  const ids = accounts.map((a) => a.id).join("\n");
  useEffect(() => {
    let live = true;
    const list = ids === "" ? [] : ids.split("\n");
    const read = (account: string): Promise<AccountRepos> =>
      listRepos(account).then(
        (repos) => ({ account, repos }),
        (error: unknown) => ({ account, error }),
      );
    Promise.all([
      getSettings(),
      Promise.all(list.map(read)),
      Promise.all(list.map((a) => repoStates(a).then((s) => [a, s] as const))),
    ]).then(
      ([settings, results, states]) => {
        if (!live) return;
        const loaded = loadTargets(results, settings.disabled_repos);
        if (loaded.kind !== "targets") {
          setTargets("failed");
          return;
        }
        setTargets(loaded.targets);
        // A re-run shows what already works; a first run starts with nothing ticked.
        const active = activeKeys(loaded.targets, Object.fromEntries(states));
        setChosen(shownKeys(loaded.targets, active, earlierRef.current));
        setInitial(active);
      },
      () => {
        if (live) setTargets("failed");
      },
    );
    return () => {
      live = false;
    };
  }, [ids, round]);

  useEffect(() => {
    let live = true;
    dispatcherSettings().then(
      (settings) => {
        if (!live) return;
        setForm(settings.form);
        setCount(proposedWorkers(settings.form.max_workers));
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  const apply = async (): Promise<ReadonlySet<string> | null> => {
    const wanted = workerCount(count);
    if (form !== null && wanted === null) {
      setCountInvalid(true);
      focusCount();
      return null;
    }
    const added = [...chosen].filter((key) => !initial.has(key)).length;
    if (needsBulkConfirm(added)) {
      const max = wanted ?? DEFAULT_MAX_WORKERS;
      const ok = await new Promise<boolean>((answer) => {
        setConfirm({ count: added, max, answer });
      });
      setConfirm(null);
      if (!ok) return null;
    }
    setBusy(true);
    setFailed(false);
    try {
      if (form !== null && wanted !== null && String(wanted) !== form.max_workers.trim()) {
        const reply = await saveDispatcherSettings({ ...form, max_workers: String(wanted) });
        if (reply.outcome !== "saved") {
          setCountInvalid(true);
          focusCount();
          return null;
        }
        setForm(reply.settings.form);
      }
      return chosen;
    } catch {
      setFailed(true);
      return null;
    } finally {
      setBusy(false);
    }
  };

  const list = Array.isArray(targets) ? targets : [];
  const shown = filterTargets(list, needle);
  const fields = (
    <div className="onboarding__work" data-testid={ID}>
      {confirm !== null && (
        <BulkActivateDialog
          count={confirm.count}
          maxWorkers={confirm.max}
          testId={`${ID}-bulk-activate`}
          onCancel={() => {
            confirm.answer(false);
          }}
          onConfirm={() => {
            confirm.answer(true);
          }}
        />
      )}
      {targets === "loading" && (
        <p className="settings-page__hint" role="status" data-testid={`${ID}-loading`}>
          {t("onboarding.setupLoading")}
        </p>
      )}
      {targets === "failed" && (
        <ErrorBar
          message={t("onboarding.setupLoadFailed")}
          actionLabel={t("onboarding.reposRetry")}
          onAction={() => {
            setTargets("loading");
            setRound((r) => r + 1);
          }}
          testId={`${ID}-load-error`}
        />
      )}
      {Array.isArray(targets) && targets.length === 0 && (
        <p className="settings-page__hint" data-testid={`${ID}-none`}>
          {t("onboarding.setupNone")}
        </p>
      )}
      {list.length > 0 && (
        <section
          className="onboarding__work-repos"
          aria-labelledby={listId}
          data-testid={`${ID}-repos`}
        >
          <h3 className="onboarding__workers-title" id={listId}>
            {t("onboarding.workReposTitle")}
          </h3>
          <p className="settings-page__hint" role="status" data-testid={`${ID}-count-chosen`}>
            {chosen.size === 0
              ? t("onboarding.workNoneChosen")
              : t("onboarding.workChosen", { count: chosen.size, total: list.length })}
          </p>
          {list.length >= SEARCH_FROM && (
            <SearchField
              value={needle}
              onChange={setNeedle}
              label={t("onboarding.workSearch")}
              placeholder={t("onboarding.workSearch")}
              className="input onboarding__work-search"
              testId={`${ID}-search`}
            />
          )}
          <div className="onboarding__repos-actions">
            <Button
              variant="secondary"
              busy={busy}
              disabled={shown.length === 0}
              onClick={() => {
                setChosen(setAll(chosen, shown, true));
              }}
              data-testid={`${ID}-all`}
            >
              {t(needle === "" ? "onboarding.reposAllOn" : "onboarding.reposShownOn")}
            </Button>
            <Button
              variant="secondary"
              busy={busy}
              disabled={shown.length === 0}
              onClick={() => {
                setChosen(setAll(chosen, shown, false));
              }}
              data-testid={`${ID}-none-all`}
            >
              {t(needle === "" ? "onboarding.reposAllOff" : "onboarding.reposShownOff")}
            </Button>
          </div>
          {shown.length === 0 ? (
            <p className="settings-page__hint" data-testid={`${ID}-no-match`}>
              {t("repoDetail.noMatch")}
            </p>
          ) : (
            <ul className="onboarding__repo-list" aria-labelledby={listId}>
              {shown.map((target) => {
                const key = targetKey(target);
                const id = `${ID}-${scopeId(key)}`;
                return (
                  <li key={key}>
                    <label className="onboarding__repo" data-testid={id}>
                      <input
                        type="checkbox"
                        checked={chosen.has(key)}
                        disabled={busy}
                        onChange={(event) => {
                          const next = new Set(chosen);
                          if (event.target.checked) next.add(key);
                          else next.delete(key);
                          setChosen(next);
                        }}
                        data-testid={`${id}-input`}
                      />
                      <span className="onboarding__repo-name" title={target.repo}>
                        {target.repo}
                      </span>
                    </label>
                  </li>
                );
              })}
            </ul>
          )}
          <p className="settings-switch__hint" data-testid={`${ID}-tip`}>
            {t("onboarding.workTip")}
          </p>
        </section>
      )}
      {form !== null && (
        <Field
          testId={`${ID}-workers`}
          label={t("onboarding.workersCount")}
          hint={t(countInvalid ? "onboarding.workersCountInvalid" : "onboarding.workersCountHint")}
          value={count}
          inputMode="numeric"
          inputRef={countRef}
          invalid={countInvalid}
          disabled={busy}
          onChange={(next) => {
            setCount(next);
            setCountInvalid(false);
          }}
        />
      )}
      {failed && <ErrorBar message={t("onboarding.workersSaveFailed")} testId={`${ID}-error`} />}
    </div>
  );
  return { busy, fields, apply };
}
