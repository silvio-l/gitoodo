// Per-repo orchestration state (spec 13) with the activation preview (spec 5.6) before the
// orchestrator writes to a repo for the first time.

import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react";
import {
  adoptRepo,
  type Backlog,
  activationPreview,
  type ActivationPreview,
  deleteLeftoverLabels,
  type LabelCleanupAccess,
  labelCleanupAccess,
  type LabelUse,
  leftoverLabelUsage,
  listRepos,
  migrateLabels,
  repoRules,
  type RepoRule,
  repoStates,
  type RepoState,
  setRepoRule,
  setRepoState,
  setupCreateLabels,
  subscribe,
} from "../../core/api";
import type { AccountConfig, RepoRef } from "../../core/types";
import { t, tp, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { BacklogChoice } from "./BacklogChoice";
import { BACKLOG_DEFAULT } from "./backlogModel";
import { Switch } from "./GeneralPages";
import {
  applyDeletions,
  type CleanupOutcome,
  type CleanupTarget,
  targetNames,
} from "./labelCleanup";
import { enabledRepoCount, scopeId } from "./model";
import {
  REPO_RULES,
  type GenericRule,
  type RepoLevel,
  hasLegacyLabels,
  BULK_ACTIONS,
  type BulkBarAction,
  bulkDoneKey,
  needsPreview,
  planBulk,
  planRepoState,
  repoLevel,
  autopilotTarget,
  goneRepos,
  repoOwners,
  resolveRepoState,
  switchedState,
  writes,
} from "./repoState";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { ListRow } from "../../ui/ListRow";
import { SectionHeader } from "../../ui/SectionHeader";
import { RepoLoadError } from "./RepoLoadError";
import { announceRepoWork, prepareActivated, useRepoWorkChanged } from "../../state/repoWork";
import { onRepoRemovalChange, openRepoRemove } from "../repoRemove/store";

/** Names of the orchestration levels of a switched-on repo (#522). */
const LEVEL_LABEL: Record<RepoLevel, MessageKey> = {
  // One switch (#877): a repo that never worked reads as paused, like one switched off.
  observed: "settings.repoStatePaused",
  paused: "settings.repoStatePaused",
  active: "settings.repoAutopilotOn",
};

const stateLabel = (state: RepoState): string =>
  state === "off" ? t("settings.repoRemoved") : t(LEVEL_LABEL[state]);

const RULE_LABEL: Record<GenericRule, MessageKey> = {
  queue_care: "settings.ruleQueueCare",
  label_hygiene: "settings.ruleLabelHygiene",
  answer_detection: "settings.ruleAnswerDetection",
  sweep: "settings.ruleSweep",
  merge_gate: "settings.ruleMergeGate",
  milestones: "settings.ruleMilestones",
  foreign_intake: "settings.ruleForeignIntake",
  resolver: "settings.ruleResolver",
  overlap_wait: "settings.ruleOverlapWait",
};

const RULE_HINT: Record<GenericRule, MessageKey> = {
  queue_care: "settings.ruleQueueCareHint",
  label_hygiene: "settings.ruleLabelHygieneHint",
  answer_detection: "settings.ruleAnswerDetectionHint",
  sweep: "settings.ruleSweepHint",
  merge_gate: "settings.ruleMergeGateHint",
  milestones: "settings.ruleMilestonesHint",
  foreign_intake: "settings.ruleForeignIntakeHint",
  resolver: "settings.ruleResolverHint",
  overlap_wait: "settings.ruleOverlapWaitHint",
};

type RepoList =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly error: unknown }
  | {
      readonly state: "ready";
      readonly repos: readonly string[];
      readonly stored: Readonly<Record<string, RepoState>>;
      /** Switched-off built-in rules per repo (#347); absent means all on. */
      readonly rules: Readonly<Record<string, readonly RepoRule[]>>;
    };

interface Pending {
  readonly repo: string;
  readonly next: RepoState;
  readonly preview: ActivationPreview | "loading" | "failed";
  /** Re-opened preview of an active repo that renames its legacy labels (#464). */
  readonly migrate?: boolean;
}

/**
 * Repos of one account (#380, #430, #522). As a list (`only` null) each repo is one row: the fetch
 * switch, then the name that opens its detail view. In the detail view (`only` set) the one repo
 * shows the fetch switch, its orchestration level once switched on, its rules and the activation
 * preview. Settings only configure; nothing here starts work.
 */
export function AccountRepos({
  account,
  disabled,
  busy,
  query = "",
  only = null,
  extra = null,
  onOpen,
  onReadiness = null,
  onDisabled,
}: {
  readonly account: AccountConfig;
  readonly disabled: readonly RepoRef[];
  readonly busy: boolean;
  /** Search text of the list; a repo shows when its name contains it, ignoring case. */
  readonly query?: string;
  /** The repo of the detail view, or null for the list. */
  readonly only?: string | null;
  /** More switches of the detail view in the same card, below the activation (release planning). */
  readonly extra?: ReactNode;
  /** Opens a repo's detail view from the list. */
  readonly onOpen?: (repo: string) => void;
  /** Brings the readiness checklist of the detail view into view, from the preview. */
  readonly onReadiness?: (() => void) | null;
  /** Saves new `disabled_repos` through the settings. */
  readonly onDisabled: (next: RepoRef[]) => void;
}) {
  const [list, setList] = useState<RepoList>({ state: "loading" });
  const [round, setRound] = useState(0);
  const retry = () => {
    setList({ state: "loading" });
    setRound((r) => r + 1);
  };
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [pending, setPending] = useState<Pending | null>(null);
  const [writing, setWriting] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const [ruleFailed, setRuleFailed] = useState<string | null>(null);
  const [migrateFailed, setMigrateFailed] = useState<string | null>(null);
  // The note of the last bulk action reports that action only; any later change makes it stale
  // (#1347), whether made here, in a row or elsewhere (sidebar, board).
  const [bulkNote, setBulkNote] = useState<BulkNote | null>(null);
  // A repo paused or switched on in the sidebar or on the board shows here too (#337); the list
  // is read again quietly, without the loading state.
  useRepoWorkChanged(() => {
    setRound((r) => r + 1);
    setBulkNote(null);
  });
  useEffect(() => {
    let live = true;
    Promise.all([listRepos(account.id), repoStates(account.id), repoRules(account.id)]).then(
      ([repos, stored, rules]) => {
        if (live) setList({ state: "ready", repos, stored, rules });
      },
      (error: unknown) => {
        if (live) setList({ state: "failed", error });
      },
    );
    return () => {
      live = false;
    };
  }, [account.id, round]);
  // The forge listed the account's repos again (a poll, the sync button, a focused window):
  // new repos join the list at once with the default state, gone ones are marked below.
  useEffect(
    () =>
      subscribe("repo-list", (event) => {
        if (event.account !== account.id) return;
        setList((l) => (l.state === "ready" ? { ...l, repos: event.repos } : l));
      }),
    [account.id],
  );
  // A removal or its undo changed the stored states: read them again.
  useEffect(
    () =>
      onRepoRemovalChange(() => {
        // The removed repos leave the bulk selection; the way back is the repo's own switch.
        setSelected(new Set());
        setRound((r) => r + 1);
      }),
    [],
  );

  // Whether the single repo of the detail view still holds legacy labels (#467); read again
  // after every write, so the hint disappears once the migration went through.
  const [legacy, setLegacy] = useState(false);
  useEffect(() => {
    if (only === null || writing) return;
    let live = true;
    activationPreview(account.id, only).then(
      (preview) => {
        if (live) setLegacy(hasLegacyLabels(preview));
      },
      () => {
        if (live) setLegacy(false);
      },
    );
    return () => {
      live = false;
    };
  }, [account.id, only, writing]);

  const stored = list.state === "ready" ? list.stored : {};

  const toggleRule = (repo: string, rule: RepoRule, on: boolean) => {
    setRuleFailed(null);
    setWriting(true);
    setRepoRule(account.id, repo, rule, on).then(
      () => {
        setWriting(false);
        setList((l) => {
          if (l.state !== "ready") return l;
          const off = (l.rules[repo] ?? []).filter((r) => r !== rule);
          return { ...l, rules: { ...l.rules, [repo]: on ? off : [...off, rule] } };
        });
      },
      () => {
        setWriting(false);
        setRuleFailed(repo);
      },
    );
  };

  /** `backlog` is the choice of the adoption preview for a repo that starts writing (#598). */
  const apply = (repo: string, next: RepoState, backlog?: Backlog) => {
    const plan = planRepoState(disabled, stored, account.id, repo, next);
    setFailed(null);
    const rule = plan.rule;
    const done = () => {
      setPending(null);
      if (plan.disabled !== null) onDisabled(plan.disabled);
    };
    if (rule === null) {
      done();
      return;
    }
    setWriting(true);
    (backlog !== undefined && rule !== "observed"
      ? adoptRepo(account.id, repo, rule, backlog)
      : setRepoState(account.id, repo, rule)
    ).then(
      () => {
        setWriting(false);
        setList((l) => (l.state === "ready" ? { ...l, stored: { ...l.stored, [repo]: rule } } : l));
        done();
        // The sidebar and the board follow at once and the toast confirms (#337).
        if (rule === "active" || rule === "paused")
          announceRepoWork(repo, rule === "paused" ? "pause" : "activate");
        // The worker account's access and the labels, set up on the forge (#380).
        if (rule === "active") void prepareActivated(account.id, repo);
      },
      () => {
        setWriting(false);
        setFailed(repo);
      },
    );
  };

  const pick = (repo: string, next: RepoState) => {
    setBulkNote(null);
    if (!needsPreview(stored, repo, next)) {
      setPending(null);
      apply(repo, next);
      return;
    }
    setPending({ repo, next, preview: "loading" });
    setFailed(null);
    activationPreview(account.id, repo).then(
      (preview) => {
        setPending((p) => (p?.repo === repo && p.next === next ? { ...p, preview } : p));
      },
      () => {
        setPending((p) => (p?.repo === repo && p.next === next ? { ...p, preview: "failed" } : p));
      },
    );
  };

  const openMigration = (repo: string, current: RepoState) => {
    setBulkNote(null);
    setPending({ repo, next: current, preview: "loading", migrate: true });
    setFailed(null);
    setMigrateFailed(null);
    activationPreview(account.id, repo).then(
      (preview) => {
        setPending((p) => (p?.repo === repo && p.migrate === true ? { ...p, preview } : p));
      },
      () => {
        setPending((p) =>
          p?.repo === repo && p.migrate === true ? { ...p, preview: "failed" } : p,
        );
      },
    );
  };

  const migrate = (repo: string) => {
    setWriting(true);
    // Renames first, then the catalog labels still missing (#362: the rename no longer creates).
    migrateLabels(account.id, repo, true)
      .then(() => setupCreateLabels(account.id, repo))
      .then(
        () => {
          setWriting(false);
          setPending(null);
        },
        () => {
          setWriting(false);
          setMigrateFailed(repo);
        },
      );
  };

  // One change for all selected repos (#569); repos that would start writing keep their preview.
  const applyBulk = (repos: readonly string[], action: BulkBarAction) => {
    const plan = planBulk(disabled, stored, account.id, repos, action);
    setFailed(null);
    setWriting(true);
    const steps = async () => {
      const saved: Record<string, RepoState> = {};
      const lost: string[] = [];
      for (const { repo, rule } of plan.rules) {
        try {
          await setRepoState(account.id, repo, rule);
          saved[repo] = rule;
        } catch {
          lost.push(repo);
        }
      }
      return { saved, lost };
    };
    void steps().then(({ saved, lost }) => {
      setWriting(false);
      setList((l) => (l.state === "ready" ? { ...l, stored: { ...l.stored, ...saved } } : l));
      if (plan.disabled !== null) onDisabled(plan.disabled);
      setBulkNote({
        action,
        applied: repos.length - plan.needsPreview.length - lost.length,
        preview: plan.needsPreview,
        lost,
      });
      setSelected(new Set(plan.needsPreview));
    });
  };

  const locked = busy || writing;

  // The list switch of a repo that starts writing opens its preview under the row (#1134); once
  // the preview closes (confirmed or cancelled), focus goes back to that switch, not the page top.
  const listRef = useRef<HTMLElement>(null);
  const refocusSwitch = useRef<string | null>(null);
  useEffect(() => {
    const repo = refocusSwitch.current;
    if (repo === null || pending !== null || locked) return;
    refocusSwitch.current = null;
    const id = `settings-repos-${account.id}-${scopeId(repo)}-auto`;
    listRef.current?.querySelector<HTMLInputElement>(`[data-testid="${CSS.escape(id)}"]`)?.focus();
  }, [pending, locked, account.id]);

  if (only !== null) {
    const testId = "settings-repo-detail-activation";
    if (list.state === "loading") {
      return (
        <EmptyState role="status" data-testid={`${testId}-loading`}>
          {t("settings.reposLoading")}
        </EmptyState>
      );
    }
    if (list.state === "failed") {
      return (
        <RepoLoadError
          account={account}
          error={list.error}
          onRetry={retry}
          testId={`${testId}-error`}
        />
      );
    }
    return (
      <Card as="ul">
        <RepoRow
          testId={testId}
          account={account.id}
          repo={only}
          current={resolveRepoState(disabled, list.stored, account.id, only)}
          locked={locked}
          pending={pending?.repo === only ? pending : null}
          failed={failed === only}
          rulesOff={list.rules[only] ?? []}
          ruleFailed={ruleFailed === only}
          onRule={(rule, on) => {
            toggleRule(only, rule, on);
          }}
          onReadiness={onReadiness}
          onPick={(next) => {
            pick(only, next);
          }}
          onSwitch={(on) => {
            pick(only, switchedState(list.stored, only, on));
          }}
          onMigrate={() => {
            openMigration(only, resolveRepoState(disabled, list.stored, account.id, only));
          }}
          migrateFailed={migrateFailed === only}
          legacy={legacy}
          onConfirm={(next, backlog) => {
            if (pending?.migrate === true) migrate(only);
            else apply(only, next, backlog);
          }}
          onCancel={() => {
            setPending(null);
          }}
        />
        {extra !== null && <li className="repo-state repo-state--extra">{extra}</li>}
        <li className="repo-state repo-state__remove">
          <span className="settings-switch__hint">{t("repoRemove.pointBack")}</span>
          <Button
            variant="secondary"
            disabled={locked || pending !== null}
            onClick={() => {
              openRepoRemove([{ account: account.id, repo: only, forge: account.kind }]);
            }}
            data-testid={`${testId}-remove`}
          >
            {t("repoRemove.settingsAction")}
          </Button>
        </li>
      </Card>
    );
  }

  const testId = `settings-repos-${account.id}`;
  const needle = query.trim().toLowerCase();
  const shown =
    list.state === "ready" ? list.repos.filter((r) => r.toLowerCase().includes(needle)) : [];
  // Repos with settings the forge no longer lists: marked, kept until the user removes them.
  const gone =
    list.state === "ready"
      ? goneRepos(list.repos, list.stored, disabled, account.id).filter((r) =>
          r.toLowerCase().includes(needle),
        )
      : [];
  return (
    <section
      ref={listRef}
      className="settings-section"
      aria-labelledby={`${testId}-title`}
      data-testid={testId}
    >
      <SectionHeader title={account.label} id={`${testId}-title`} testId={`${testId}-title`}>
        {list.state === "ready" && list.repos.length > 0 && (
          <span className="section-header__meta" data-testid={`${testId}-count`}>
            {enabledRepoCount(disabled, account.id, list.repos)}/{list.repos.length}
          </span>
        )}
      </SectionHeader>
      {list.state === "loading" && (
        <EmptyState role="status" data-testid={`${testId}-loading`}>
          {t("settings.reposLoading")}
        </EmptyState>
      )}
      {list.state === "failed" && (
        <RepoLoadError
          account={account}
          error={list.error}
          onRetry={retry}
          testId={`${testId}-error`}
        />
      )}
      {list.state === "ready" && list.repos.length === 0 && (
        <EmptyState data-testid={`${testId}-empty`}>
          {t("settings.reposEmpty", { account: account.label })}
        </EmptyState>
      )}
      {/* The live region stays mounted, so a screen reader announces the no-match note when it appears (WCAG 4.1.3, #1327). */}
      <div role="status" data-testid={`${testId}-match-status`}>
        {list.state === "ready" && list.repos.length > 0 && shown.length === 0 && (
          <EmptyState data-testid={`${testId}-no-match`}>{t("repoDetail.noMatch")}</EmptyState>
        )}
      </div>
      {shown.length > 0 && (
        <BulkBar
          testId={`${testId}-bulk`}
          shown={shown}
          selected={selected}
          locked={locked}
          note={bulkNote}
          onSelect={(next) => {
            setSelected(next);
            setBulkNote(null);
          }}
          onApply={applyBulk}
          onRemove={(repos) => {
            setBulkNote(null);
            openRepoRemove(
              repos.map((repo) => ({ account: account.id, repo, forge: account.kind })),
            );
          }}
        />
      )}
      {shown.length > 0 && (
        <Card as="ul">
          {shown.map((repo) => {
            const rowId = `${testId}-${scopeId(repo)}`;
            const state = resolveRepoState(disabled, stored, account.id, repo);
            const level = repoLevel(state);
            return (
              <li key={repo} className="repo-list__item">
                <div className="repo-list__line">
                  <label className="repo-list__select">
                    <input
                      type="checkbox"
                      aria-label={t("settings.bulkSelect", { repo })}
                      checked={selected.has(repo)}
                      disabled={locked}
                      onChange={(event) => {
                        const next = new Set(selected);
                        if (event.target.checked) next.add(repo);
                        else next.delete(repo);
                        setSelected(next);
                        setBulkNote(null);
                      }}
                      data-testid={`${rowId}-select`}
                    />
                  </label>
                  <Switch
                    testId={`${rowId}-auto`}
                    label={t("settings.repoAutopilotLabel", { repo })}
                    hideLabel
                    checked={state === "active"}
                    disabled={locked || pending !== null}
                    onChange={(on) => {
                      refocusSwitch.current = repo;
                      pick(repo, autopilotTarget(state, on));
                    }}
                  />
                  <ListRow
                    className="repo-list__row"
                    label={repo}
                    labelClassName="list-row__label--truncate"
                    value={level === null ? t("settings.repoRemoved") : t(LEVEL_LABEL[level])}
                    valueClassName={`list-row__value--fixed repo-list__state--${state}`}
                    valueTestId={`${rowId}-state`}
                    trailing="chevron"
                    fullLabel={repo}
                    onClick={() => onOpen?.(repo)}
                    data-testid={rowId}
                  />
                </div>
                {pending?.repo === repo && pending.migrate !== true && (
                  <PreviewPanel
                    testId={`${rowId}-preview`}
                    account={account.id}
                    repo={repo}
                    pending={pending}
                    locked={locked}
                    onConfirm={(backlog) => {
                      apply(repo, pending.next, backlog);
                    }}
                    onCancel={() => {
                      setPending(null);
                    }}
                    onReadiness={onReadiness}
                  />
                )}
                {failed === repo && (
                  <ErrorBar
                    message={t("settings.repoStateFailed", { repo })}
                    testId={`${rowId}-error`}
                  />
                )}
              </li>
            );
          })}
        </Card>
      )}
      {gone.length > 0 && (
        <p
          className="settings-switch__hint repo-list__gone-hint"
          data-testid={`${testId}-gone-hint`}
        >
          {t("settings.repoGoneHint")}
        </p>
      )}
      {gone.length > 0 && (
        <Card as="ul" data-testid={`${testId}-gone`}>
          {gone.map((repo) => {
            const rowId = `${testId}-${scopeId(repo)}`;
            return (
              <li key={repo} className="repo-list__item">
                <ListRow
                  className="repo-list__row repo-list__row--gone"
                  label={repo}
                  labelClassName="list-row__label--truncate"
                  value={t("settings.repoGone")}
                  valueClassName="list-row__value--fixed repo-list__state--gone"
                  valueTestId={`${rowId}-state`}
                  trailing="chevron"
                  fullLabel={repo}
                  onClick={() => onOpen?.(repo)}
                  data-testid={rowId}
                />
              </li>
            );
          })}
        </Card>
      )}
    </section>
  );
}

interface BulkNote {
  readonly action: BulkBarAction;
  readonly applied: number;
  /** Repos left selected: each needs the activation preview on its own. */
  readonly preview: readonly string[];
  readonly lost: readonly string[];
}

/**
 * Selection and bulk actions over the shown repos of an account (#569): all shown at once, all of
 * one owner (user or org), or row by row; then one action for the whole selection.
 */
function BulkBar({
  testId,
  shown,
  selected,
  locked,
  note,
  onSelect,
  onApply,
  onRemove,
}: {
  readonly testId: string;
  readonly shown: readonly string[];
  readonly selected: ReadonlySet<string>;
  readonly locked: boolean;
  readonly note: BulkNote | null;
  readonly onSelect: (next: ReadonlySet<string>) => void;
  /** Applies the action to the selected repos among the shown ones. */
  readonly onApply: (repos: readonly string[], action: BulkBarAction) => void;
  /** Opens the removal dialog for the selected repos. */
  readonly onRemove: (repos: readonly string[]) => void;
}) {
  const all = useRef<HTMLInputElement>(null);
  // Set by an action or "clear": the action row disappears with an empty selection and its buttons
  // are disabled while applying, so focus goes back to "select all" instead of the page (#337).
  const refocus = useRef(false);
  const count = shown.filter((r) => selected.has(r)).length;
  const every = count === shown.length;
  useEffect(() => {
    if (all.current !== null) all.current.indeterminate = count > 0 && !every;
  }, [count, every]);
  useEffect(() => {
    if (locked || !refocus.current) return;
    refocus.current = false;
    const active = document.activeElement;
    if (active === null || active === document.body || active.matches(":disabled")) {
      all.current?.focus();
    }
  }, [count, locked]);
  const owners = repoOwners(shown);
  return (
    <div className="repo-bulk" data-testid={testId}>
      <div className="repo-bulk__select">
        <label className="repo-bulk__all">
          <input
            ref={all}
            type="checkbox"
            checked={every}
            disabled={locked}
            onChange={(event) => {
              onSelect(new Set(event.target.checked ? shown : []));
            }}
            data-testid={`${testId}-all`}
          />
          <span>{t("settings.bulkSelectAll")}</span>
        </label>
        {owners.length > 1 &&
          owners.map((owner) => (
            <button
              key={owner}
              type="button"
              className="readiness-item__link"
              disabled={locked}
              onClick={() => {
                onSelect(new Set([...selected, ...shown.filter((r) => r.startsWith(`${owner}/`))]));
              }}
              data-testid={`${testId}-owner-${scopeId(owner)}`}
            >
              {t("settings.bulkSelectOwner", { owner })}
            </button>
          ))}
      </div>
      {count > 0 && (
        <div
          className="repo-bulk__actions"
          role="group"
          aria-label={t("settings.bulkActions")}
          data-testid={`${testId}-actions`}
        >
          <span className="repo-bulk__count" data-testid={`${testId}-count`}>
            {t("settings.bulkSelected", { count })}
          </span>
          {BULK_ACTIONS.map(({ action, label }) => (
            <Button
              key={action}
              variant="secondary"
              disabled={locked}
              onClick={() => {
                refocus.current = true;
                onApply(
                  shown.filter((r) => selected.has(r)),
                  action,
                );
              }}
              data-testid={`${testId}-${action}`}
            >
              {t(label)}
            </Button>
          ))}
          <Button
            variant="secondary"
            disabled={locked}
            onClick={() => {
              onRemove(shown.filter((r) => selected.has(r)));
            }}
            data-testid={`${testId}-remove`}
          >
            {t("repoRemove.settingsAction")}
          </Button>
          <button
            type="button"
            className="readiness-item__link"
            disabled={locked}
            onClick={() => {
              refocus.current = true;
              onSelect(new Set());
            }}
            data-testid={`${testId}-clear`}
          >
            {t("settings.bulkClear")}
          </button>
        </div>
      )}
      <div role="status" className="repo-bulk__note" data-testid={`${testId}-note`}>
        {note !== null && (
          <>
            <p className="settings-switch__hint">{tp(bulkDoneKey(note.action), note.applied)}</p>
            {note.preview.length > 0 && (
              <p className="settings-switch__hint" data-testid={`${testId}-preview`}>
                {t("settings.bulkPreview", { repos: note.preview.join(", ") })}
              </p>
            )}
          </>
        )}
      </div>
      {note !== null && note.lost.length > 0 && (
        <ErrorBar
          message={t("settings.bulkFailed", { repos: note.lost.join(", ") })}
          testId={`${testId}-error`}
        />
      )}
    </div>
  );
}

function RepoRow({
  testId,
  account,
  repo,
  current,
  locked,
  pending,
  failed,
  rulesOff,
  ruleFailed,
  onRule,
  onReadiness,
  onMigrate,
  migrateFailed,
  legacy,
  onPick,
  onSwitch,
  onConfirm,
  onCancel,
}: {
  readonly testId: string;
  readonly account: string;
  readonly repo: string;
  readonly current: RepoState;
  readonly locked: boolean;
  readonly pending: Pending | null;
  readonly failed: boolean;
  /** Built-in rules switched off for this repo (#347). */
  readonly rulesOff: readonly RepoRule[];
  readonly ruleFailed: boolean;
  readonly onRule: (rule: RepoRule, on: boolean) => void;
  /** Brings the repo's readiness checklist into view, or null. */
  readonly onReadiness: (() => void) | null;
  /** Re-opens the activation preview to rename legacy labels (#464). */
  readonly onMigrate: () => void;
  readonly migrateFailed: boolean;
  /** The repo still holds legacy labels; issues are not sorted correctly until migrated (#467). */
  readonly legacy: boolean;
  readonly onPick: (next: RepoState) => void;
  /** Switches fetching on (back to the level the repo had) or off. */
  readonly onSwitch: (on: boolean) => void;
  readonly onConfirm: (next: RepoState, backlog?: Backlog) => void;
  readonly onCancel: () => void;
}) {
  const [rulesOpen, setRulesOpen] = useState(false);
  // Confirming or cancelling the preview unmounts the panel that held focus; it goes back to the
  // autopilot switch instead of the page top (#1135).
  const rowRef = useRef<HTMLLIElement>(null);
  const hadPending = useRef(false);
  useEffect(() => {
    const had = hadPending.current;
    hadPending.current = pending !== null;
    if (!had || pending !== null) return;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    rowRef.current?.querySelector<HTMLElement>(`[data-testid="${testId}-auto"]`)?.focus();
  }, [pending, testId]);
  // Rules only matter while the orchestrator may write; observed and off write nothing anyway.
  const showRules = writes(current);
  const level = repoLevel(current);
  // A stored former rule (`follow_up_approval`) is not in the list and does not count.
  const rulesOn = REPO_RULES.filter((rule) => !rulesOff.includes(rule)).length;
  return (
    <li className="repo-state" data-testid={testId} ref={rowRef}>
      {level === null ? (
        <div className="repo-state__row repo-state__level">
          <span className="list-row__text repo-state__text">
            <span className="settings-switch__hint" role="status" data-testid={`${testId}-hidden`}>
              {t("settings.repoRemovedHint")}
            </span>
            <Button
              variant="secondary"
              disabled={locked || pending !== null}
              onClick={() => {
                onSwitch(true);
              }}
              data-testid={`${testId}-unhide`}
            >
              {t("settings.repoUnhide")}
            </Button>
          </span>
        </div>
      ) : (
        <div className="repo-state__row repo-state__level">
          {/* One switch (#877): the autopilot works the repo's issues, or it is paused. */}
          <Switch
            testId={`${testId}-auto`}
            label={t("settings.repoAuto")}
            hint={t(level === "active" ? "settings.repoAutoOnHint" : "settings.repoAutoOffHint")}
            checked={level === "active"}
            disabled={locked || pending !== null}
            onChange={(on) => {
              onPick(autopilotTarget(current, on));
            }}
          />
          {showRules && (
            <span className="list-row__text repo-state__text">
              <button
                type="button"
                className="readiness-item__toggle repo-state__rules"
                aria-expanded={rulesOpen}
                aria-controls={`${testId}-rules-panel`}
                onClick={() => {
                  setRulesOpen((o) => !o);
                }}
                data-testid={`${testId}-rules`}
              >
                <span className="readiness-item__chevron" data-open={rulesOpen}>
                  <Icon name="chevron" />
                </span>
                <span>{t("settings.repoRules", { on: rulesOn, total: REPO_RULES.length })}</span>
              </button>
              <button
                type="button"
                className="readiness-item__link repo-state__migrate"
                disabled={locked || pending !== null}
                onClick={onMigrate}
                data-testid={`${testId}-migrate`}
              >
                {t("settings.migrateOpen")}
              </button>
            </span>
          )}
        </div>
      )}
      {failed && (
        <ErrorBar message={t("settings.repoStateFailed", { repo })} testId={`${testId}-error`} />
      )}
      {legacy && pending === null && (
        <p
          className="settings-switch__hint repo-state__legacy"
          role="status"
          data-testid={`${testId}-migrate-pending`}
        >
          {t("settings.migratePending")}
        </p>
      )}
      {migrateFailed && (
        <ErrorBar
          message={t("settings.migrateFailed", { repo })}
          testId={`${testId}-migrate-error`}
        />
      )}
      {showRules && rulesOpen && (
        <RulesPanel row={testId} repo={repo} rulesOff={rulesOff} locked={locked} onRule={onRule} />
      )}
      {ruleFailed && (
        <ErrorBar
          message={t("settings.repoRuleFailed", { repo })}
          testId={`${testId}-rules-error`}
        />
      )}
      {pending !== null && (
        <PreviewPanel
          testId={`${testId}-preview`}
          account={account}
          repo={repo}
          pending={pending}
          locked={locked}
          onConfirm={(backlog) => {
            onConfirm(pending.next, backlog);
          }}
          onCancel={onCancel}
          onReadiness={onReadiness}
        />
      )}
    </li>
  );
}

/** Switches of the built-in rules (#347); a switched-off rule never writes to the forge. */
function RulesPanel({
  row,
  repo,
  rulesOff,
  locked,
  onRule,
}: {
  /** Test id of the repo row; the panel and its switches hang below it. */
  readonly row: string;
  readonly repo: string;
  readonly rulesOff: readonly RepoRule[];
  readonly locked: boolean;
  readonly onRule: (rule: RepoRule, on: boolean) => void;
}) {
  const id = `${row}-rules-panel`;
  const titleId = `${id}-title`;
  return (
    <div className="repo-rules" role="group" aria-labelledby={titleId} id={id} data-testid={id}>
      <p className="repo-preview__title" id={titleId}>
        {t("settings.repoRulesTitle", { repo })}
      </p>
      <p className="settings-switch__hint">{t("settings.repoRulesIntro")}</p>
      <div className="repo-rules__grid">
        {REPO_RULES.map((rule) => (
          <Switch
            key={rule}
            testId={`${row}-rule-${rule}`}
            label={t(RULE_LABEL[rule])}
            hint={t(RULE_HINT[rule])}
            checked={!rulesOff.includes(rule)}
            disabled={locked}
            onChange={(on) => {
              onRule(rule, on);
            }}
          />
        ))}
      </div>
    </div>
  );
}

function PreviewPanel({
  testId,
  account,
  repo,
  pending,
  locked: outerLocked,
  onConfirm,
  onCancel,
  onReadiness,
}: {
  readonly testId: string;
  readonly account: string;
  readonly repo: string;
  readonly pending: Pending;
  readonly locked: boolean;
  /** `backlog` is set when the panel asked about the backlog (not for a label migration). */
  readonly onConfirm: (backlog?: Backlog) => void;
  readonly onCancel: () => void;
  /** Opens the readiness checklist; null while it is open. */
  readonly onReadiness: (() => void) | null;
}) {
  const cancel = useRef<HTMLButtonElement>(null);
  const [cleaning, setCleaning] = useState(false);
  const [backlog, setBacklog] = useState<Backlog>(BACKLOG_DEFAULT);
  const [adoptOk, setAdoptOk] = useState(false);
  const adopting = pending.migrate !== true;
  const locked = outerLocked || cleaning;
  useEffect(() => {
    cancel.current?.focus();
  }, []);
  const { preview } = pending;
  const titleId = `${testId}-title`;
  return (
    <div
      className="repo-preview"
      role="group"
      aria-labelledby={titleId}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !locked) {
          e.stopPropagation();
          onCancel();
        }
      }}
      data-testid={testId}
    >
      <p className="repo-preview__title" id={titleId}>
        {t("settings.previewTitle", { repo })}
      </p>
      <p className="settings-switch__hint">
        {t(pending.migrate === true ? "settings.migrateIntro" : "settings.previewIntro")}
      </p>
      {preview === "loading" && (
        <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
          {t("settings.previewLoading")}
        </p>
      )}
      {preview === "failed" && (
        <ErrorBar message={t("settings.previewFailed", { repo })} testId={`${testId}-error`} />
      )}
      {typeof preview === "object" && (
        <div className="repo-preview__groups">
          <PreviewGroup
            testId={`${testId}-mapped`}
            title={t("settings.previewMapped")}
            items={preview.mapped.map((m) =>
              m.existing === m.catalog ? m.catalog : `${m.existing} → ${m.catalog}`,
            )}
          />
          <PreviewGroup
            testId={`${testId}-create`}
            title={t("settings.previewCreate")}
            items={preview.to_create}
            tone="new"
          />
          <LeftoverGroup
            testId={`${testId}-untouched`}
            account={account}
            repo={repo}
            initial={preview.untouched}
            locked={outerLocked}
            onBusy={setCleaning}
            fallbackFocus={cancel}
          />
        </div>
      )}
      {adopting && (
        <BacklogChoice
          testId={`${testId}-backlog`}
          account={account}
          repo={repo}
          value={backlog}
          disabled={locked}
          onChange={setBacklog}
          onLoaded={setAdoptOk}
        />
      )}
      {onReadiness !== null && (
        <button
          type="button"
          className="readiness-item__link repo-preview__readiness"
          onClick={onReadiness}
          data-testid={`${testId}-readiness`}
        >
          {t("readiness.previewOpen")}
        </button>
      )}
      <div className="account-confirm__actions">
        <Button
          ref={cancel}
          variant="secondary"
          onClick={onCancel}
          disabled={locked}
          data-testid={`${testId}-cancel`}
        >
          {t("settings.previewCancel")}
        </Button>
        <Button
          variant="primary"
          onClick={() => {
            onConfirm(adopting ? backlog : undefined);
          }}
          disabled={locked || typeof preview !== "object" || (adopting && !adoptOk)}
          data-testid={`${testId}-confirm`}
        >
          {pending.migrate === true
            ? t("settings.migrateConfirm")
            : t("settings.previewConfirm", { state: stateLabel(pending.next) })}
        </Button>
      </div>
    </div>
  );
}

/**
 * Leftover labels without a catalog entry (#386): each can be deleted, or all at once, but only
 * after a confirmation that shows how many issues and PRs carry each label.
 */
function LeftoverGroup({
  testId,
  account,
  repo,
  initial,
  locked,
  onBusy,
  fallbackFocus,
}: {
  readonly testId: string;
  readonly account: string;
  readonly repo: string;
  readonly initial: readonly string[];
  readonly locked: boolean;
  readonly onBusy: (busy: boolean) => void;
  readonly fallbackFocus: RefObject<HTMLButtonElement | null>;
}) {
  const title = t("settings.previewUntouched");
  const [leftovers, setLeftovers] = useState<readonly string[]>(initial);
  const [access, setAccess] = useState<LabelCleanupAccess | "loading">("loading");
  const [target, setTarget] = useState<CleanupTarget | null>(null);
  const [uses, setUses] = useState<readonly LabelUse[] | "loading">("loading");
  const [deleting, setDeleting] = useState(false);
  const [errors, setErrors] = useState<CleanupOutcome["errors"]>([]);
  const [deleted, setDeleted] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const deleteAll = useRef<HTMLButtonElement>(null);
  const confirmCancel = useRef<HTMLButtonElement>(null);
  const request = useRef(0);
  const hasLeftovers = initial.length > 0;

  useEffect(() => {
    if (!hasLeftovers) return;
    let live = true;
    labelCleanupAccess(account, repo)
      .then((a) => {
        if (live) setAccess(a);
      })
      .catch(() => {
        // Unknown rights do not block: the forge refuses per label and the error shows there.
        if (live) setAccess({ allowed: true, denial: null, scopes: [] });
      });
    return () => {
      live = false;
    };
  }, [account, repo, hasLeftovers]);

  useEffect(() => {
    if (target !== null) confirmCancel.current?.focus();
  }, [target]);

  const names = target === null ? [] : targetNames(target, leftovers);
  const allowed = access !== "loading" && access.allowed;
  const blocked = locked || deleting || target !== null || !allowed;
  const deniedId = `${testId}-denied`;
  const denied =
    access === "loading" || access.allowed
      ? null
      : access.denial === "scope"
        ? t("settings.cleanupDeniedScope", { scopes: access.scopes.join(", ") })
        : t("settings.cleanupDeniedRole", { repo });

  const open = (next: CleanupTarget, from: HTMLElement) => {
    const id = ++request.current;
    opener.current = from;
    setTarget(next);
    setUses("loading");
    setDeleted(null);
    setFailed(false);
    leftoverLabelUsage(account, repo, targetNames(next, leftovers))
      .then((u) => {
        if (request.current === id) setUses(u);
      })
      .catch(() => {
        // Counting is informative only; unknown counts still allow a confirmed delete.
        if (request.current === id)
          setUses(targetNames(next, leftovers).map((name) => ({ name, uses: null })));
      });
  };

  const restoreFocus = () => {
    // The opener's chip may be gone after a delete; fall back to "delete all", then the panel.
    requestAnimationFrame(() => {
      const from = opener.current;
      if (from?.isConnected === true && !(from as HTMLButtonElement).disabled) from.focus();
      else if (deleteAll.current?.isConnected === true) deleteAll.current.focus();
      else fallbackFocus.current?.focus();
    });
  };

  const close = () => {
    request.current++;
    setTarget(null);
    restoreFocus();
  };

  const confirm = () => {
    if (names.length === 0) return;
    setDeleting(true);
    onBusy(true);
    deleteLeftoverLabels(account, repo, names)
      .then((results) => {
        const outcome = applyDeletions(leftovers, results);
        setLeftovers(outcome.remaining);
        setErrors(outcome.errors);
        setDeleted(results.filter((r) => r.error === null).length);
      })
      .catch(() => {
        setErrors([]);
        setFailed(true);
      })
      .finally(() => {
        setDeleting(false);
        onBusy(false);
        setTarget(null);
        restoreFocus();
      });
  };

  const failedNames = new Set(errors.map((e) => e.name));
  const confirmTitleId = `${testId}-cleanup-title`;
  return (
    <>
      <section className="repo-preview__group" aria-label={title} data-testid={testId}>
        <h4 className="repo-preview__heading">
          <span>{title}</span>
          <span className="repo-preview__count" data-testid={`${testId}-count`}>
            {leftovers.length}
          </span>
        </h4>
        {leftovers.length === 0 ? (
          <p className="settings-switch__hint">{t("settings.previewEmpty")}</p>
        ) : (
          <>
            <ul className="repo-preview__labels">
              {leftovers.map((label) => {
                const id = scopeId(label);
                const action = t("settings.cleanupDelete", { label });
                return (
                  <li
                    key={label}
                    className={
                      failedNames.has(label)
                        ? "repo-preview__label repo-preview__label--leftover repo-preview__label--failed"
                        : "repo-preview__label repo-preview__label--leftover"
                    }
                    data-testid={`${testId}-label-${id}`}
                  >
                    <span>{label}</span>
                    <button
                      type="button"
                      className="icon-button repo-preview__delete"
                      aria-label={action}
                      title={denied ?? action}
                      aria-describedby={denied === null ? undefined : deniedId}
                      disabled={blocked}
                      onClick={(e) => {
                        open({ kind: "one", name: label }, e.currentTarget);
                      }}
                      data-testid={`${testId}-delete-${id}`}
                    >
                      <Icon name="remove" />
                    </button>
                  </li>
                );
              })}
            </ul>
            <Button
              ref={deleteAll}
              variant="secondary"
              className="repo-preview__delete-all"
              aria-describedby={denied === null ? undefined : deniedId}
              disabled={blocked}
              onClick={(e) => {
                open({ kind: "all" }, e.currentTarget);
              }}
              data-testid={`${testId}-delete-all`}
            >
              {t("settings.cleanupDeleteAll")}
            </Button>
          </>
        )}
        {denied !== null && leftovers.length > 0 && (
          <p
            className="settings-switch__hint repo-preview__denied"
            id={deniedId}
            data-testid={deniedId}
          >
            <Icon name="lock" />
            <span>{denied}</span>
          </p>
        )}
        {errors.length > 0 && (
          <ul className="repo-preview__errors" role="alert" data-testid={`${testId}-errors`}>
            {errors.map((e) => (
              <li key={e.name} data-testid={`${testId}-error-${scopeId(e.name)}`}>
                <span className="repo-preview__error-label">{e.name}</span>: {t(e.key)}
              </li>
            ))}
          </ul>
        )}
        <p className="visually-hidden" role="status" data-testid={`${testId}-done`}>
          {deleted !== null && deleted > 0 ? tp("settings.cleanupDone", deleted) : ""}
        </p>
      </section>
      {failed && (
        <div className="repo-preview__cleanup-error">
          <ErrorBar message={t("settings.cleanupFailed", { repo })} testId={`${testId}-failed`} />
        </div>
      )}
      {target !== null && (
        <div
          className="repo-preview__cleanup"
          role="group"
          aria-labelledby={confirmTitleId}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
              if (!deleting) close();
            }
          }}
          data-testid={`${testId}-cleanup`}
        >
          <p className="repo-preview__title" id={confirmTitleId}>
            {target.kind === "one"
              ? t("settings.cleanupTitleOne", { label: target.name })
              : tp("settings.cleanupTitleAll", names.length)}
          </p>
          {uses === "loading" ? (
            <p
              className="settings-switch__hint"
              role="status"
              data-testid={`${testId}-cleanup-counting`}
            >
              {t("settings.cleanupCounting")}
            </p>
          ) : (
            <ul className="repo-preview__uses" data-testid={`${testId}-cleanup-uses`}>
              {uses.map((u) => (
                <li key={u.name} data-testid={`${testId}-cleanup-uses-${scopeId(u.name)}`}>
                  <span className="repo-preview__label">{u.name}</span>
                  <span className="repo-preview__use-count">
                    {u.uses === null
                      ? t("settings.cleanupUsesUnknown")
                      : tp("settings.cleanupUses", u.uses)}
                  </span>
                </li>
              ))}
            </ul>
          )}
          <p className="settings-switch__hint">{t("settings.cleanupIrreversible")}</p>
          <div className="account-confirm__actions">
            <Button
              ref={confirmCancel}
              variant="secondary"
              onClick={close}
              busy={deleting}
              data-testid={`${testId}-cleanup-cancel`}
            >
              {t("settings.previewCancel")}
            </Button>
            <Button
              variant="primary"
              onClick={confirm}
              busy={deleting}
              disabled={uses === "loading" || names.length === 0}
              aria-busy={deleting}
              data-testid={`${testId}-cleanup-confirm`}
            >
              {deleting ? t("settings.cleanupDeleting") : t("settings.cleanupConfirm")}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

function PreviewGroup({
  testId,
  title,
  items,
  tone,
}: {
  readonly testId: string;
  readonly title: string;
  readonly items: readonly string[];
  readonly tone?: "new";
}) {
  return (
    <section className="repo-preview__group" aria-label={title} data-testid={testId}>
      <h4 className="repo-preview__heading">
        <span>{title}</span>
        <span className="repo-preview__count" data-testid={`${testId}-count`}>
          {items.length}
        </span>
      </h4>
      {items.length === 0 ? (
        <p className="settings-switch__hint">{t("settings.previewEmpty")}</p>
      ) : (
        <ul className="repo-preview__labels">
          {items.map((item) => (
            <li
              key={item}
              className={
                tone === "new"
                  ? "repo-preview__label repo-preview__label--new"
                  : "repo-preview__label"
              }
            >
              {item}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
