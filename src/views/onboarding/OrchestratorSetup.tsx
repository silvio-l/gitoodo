// Orchestrator setup as one onboarding step: the user decides what happens to issues that are
// already open, presses one button, and Gitoodo sets up every repo picked in the step before the
// same way (labels, switching on, local copy), plus service, keychain access, skill and dispatcher.
// Advanced choices (own label names, single repos, AGENTS.md) stay in the settings.

import { useEffect, useState, type RefObject } from "react";
import {
  adoptRepo,
  clonesStart,
  dispatcherSettings,
  repoReadiness,
  saveDispatcherSettings,
  getSettings,
  installSkillPackage,
  listRepos,
  migrateLabels,
  repoStates,
  serviceTokenAccess,
  serviceTokenGrant,
  setRepoState,
  setupCreateLabels,
  setupInstallService,
  setupLocalCopy,
  setupServiceAction,
  setupStartDispatcher,
  setupStatus,
  skillCatalog,
  type Backlog,
  type MergeMethod,
  type RepoState,
  type ServiceName,
} from "../../core/api";
import { AGENT_NAME, stepAgent } from "../../core/aiModels";
import { track } from "../../core/usage";
import type { AccountConfig } from "../../core/types";
import { formatPercent, t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { AgentCheckPanel } from "../settings/AgentCheckPanel";
import { setupOutcome, type AgentCheck } from "../settings/agentCheck";
import { BACKLOG_CHOICES, BACKLOG_DEFAULT, BACKLOG_LABEL } from "../settings/backlogModel";
import { scopeId } from "../settings/model";
import { LabelPreview } from "../settings/LabelPreview";
import { LABEL_EXISTS } from "../settings/labelSummary";
import { RepoLoadError } from "../settings/RepoLoadError";
import { workerSeesSkill, workerSkillTarget } from "../settings/setup";
import {
  SYSTEM_PARTS,
  loadTargets,
  retryTargets,
  serviceAction,
  serviceFailure,
  serviceRow,
  setupPercent,
  tally,
  targetKey,
  type AccountRepos,
  type RepoPart,
  type RowState,
  type ServiceCause,
  type ServiceFailure,
  type SetupTarget,
  type SystemPart,
} from "./setupRun";
import { ClonesProgress } from "./ClonesProgress";
import { sizeKey, type Sizes } from "./copiesModel";
import {
  NO_LABELS,
  addLabels,
  commonFallback,
  mergeFallback,
  stateAction,
  type LabelTally,
} from "./firstRun";
import { MERGE_LABELS } from "../settings/dispatcher";
import { DesktopOffer } from "../settings/DesktopControl";

const CAUSE_TEXT: Record<ServiceCause, MessageKey> = {
  not_loaded: "onboarding.setupCauseNotLoaded",
  not_answering: "onboarding.setupCauseNotAnswering",
  not_installed: "onboarding.setupCauseNotInstalled",
  not_running: "onboarding.setupCauseNotRunning",
};

const PART_TEXT: Record<SystemPart, MessageKey> = {
  service: "onboarding.setupService",
  keychain: "onboarding.setupKeychain",
  skill: "onboarding.setupSkill",
  dispatcher: "onboarding.setupDispatcher",
};

const REPO_PART_TEXT: Record<RepoPart, MessageKey> = {
  labels: "onboarding.setupPartLabels",
  activate: "onboarding.setupPartActivate",
  clone: "onboarding.setupPartClone",
};

const BACKLOG_EFFECT: Record<Backlog, MessageKey> = {
  new: "onboarding.setupBacklogNew",
  ready: "onboarding.setupBacklogReady",
  ask: "onboarding.setupBacklogAsk",
};

/** `failed`: the settings could not be read; a list of failures names each account's cause. */
type Targets =
  | readonly SetupTarget[]
  | "loading"
  | "failed"
  | { readonly failures: readonly { readonly account: string; readonly error: unknown }[] };

function isList(targets: Targets): targets is readonly SetupTarget[] {
  return Array.isArray(targets);
}

/** Thrown by a part this build cannot run, so its row says so instead of "already there". */
class Unsupported extends Error {}
export type SetupPhase = "idle" | "running" | "finished";

/** Throws `part` so the row can say which part of a repo failed. */
async function step<T>(part: RepoPart, action: Promise<T>): Promise<T> {
  try {
    return await action;
  } catch {
    throw new PartError(part);
  }
}

class PartError extends Error {
  constructor(readonly part: RepoPart) {
    super(part);
  }
}

/**
 * Labels of every picked repo moved to Gitoodo's system (legacy names renamed, missing ones
 * created; a legacy name whose new name already exists stays beside it, and Gitoodo reads both).
 * Only the repos picked for work are switched on (adopting sets `adopted_at`) and get their local
 * copy checked; the others stay read-only, and a repo unpicked on a re-run goes back to read-only.
 * A missing copy is not cloned here (#755): `onMissing` queues it in the background when the
 * working-copies step was confirmed; otherwise the dispatcher clones it before the first job.
 */
async function setUpRepo(
  target: SetupTarget,
  picked: boolean,
  stored: Readonly<Record<string, RepoState>>,
  backlog: Backlog,
  onMissing: (target: SetupTarget) => void,
): Promise<LabelTally> {
  const { account, repo } = target;
  const renamed = await step("labels", migrateLabels(account, repo, true));
  if (renamed.some((r) => r.error !== null && r.error !== LABEL_EXISTS))
    throw new PartError("labels");
  const created = await step("labels", setupCreateLabels(account, repo));
  const labels: LabelTally = {
    renamed: renamed.filter((r) => r.error === null).length,
    created,
    kept: renamed.filter((r) => r.error === LABEL_EXISTS).length,
  };
  const now = stored[repo];
  switch (stateAction(picked, now)) {
    case "adopt":
      await step("activate", adoptRepo(account, repo, "active", backlog));
      break;
    case "active":
      await step("activate", setRepoState(account, repo, "active"));
      break;
    case "observe":
      await step("activate", setRepoState(account, repo, "observed"));
      break;
    case "keep":
      break;
  }
  if (!picked) return labels;
  const copy = await step("clone", setupLocalCopy(account, repo));
  if (copy.clone.state === "missing") onMissing(target);
  else if (copy.clone.state !== "ready") throw new PartError("clone");
  return labels;
}

/** What the merge-style check found (#367, #383). */
type MergeNote =
  | { readonly kind: "global"; readonly from: MergeMethod; readonly to: MergeMethod }
  | { readonly kind: "repos"; readonly count: number };

const isMethod = (style: string | null): style is MergeMethod =>
  style !== null && style in MERGE_LABELS;

/**
 * Reads each switched-on repo's allowed merge styles and stores what fits: one style every repo
 * needs becomes the global style; otherwise each repo that refuses the global style gets its own.
 * The dispatcher falls back per repo at merge time anyway; this makes the choice visible.
 */
async function alignMergeStyles(picked: readonly SetupTarget[]): Promise<MergeNote | null> {
  if (picked.length === 0) return null;
  const fallbacks: (string | null)[] = [];
  for (const target of picked) {
    fallbacks.push(
      await repoReadiness(target.account, target.repo).then(mergeFallback, () => null),
    );
  }
  const needing = fallbacks.filter((f) => f !== null).length;
  if (needing === 0) return null;
  const settings = await dispatcherSettings();
  const form = settings.form;
  const common = commonFallback(fallbacks, picked.length);
  if (isMethod(common)) {
    const reply = await saveDispatcherSettings({ ...form, merge_method: common });
    return reply.outcome === "saved"
      ? { kind: "global", from: form.merge_method, to: common }
      : null;
  }
  const own = new Map<string, MergeMethod>();
  picked.forEach((target, i) => {
    const style = fallbacks[i] ?? null;
    if (isMethod(style)) own.set(`${target.account}\u0000${target.repo}`, style);
  });
  const repo_merge_methods = form.repo_merge_methods.map((r) => {
    const style = own.get(`${r.account_id}\u0000${r.repo}`);
    return style === undefined || r.merge_method !== null ? r : { ...r, merge_method: style };
  });
  const reply = await saveDispatcherSettings({ ...form, repo_merge_methods });
  return reply.outcome === "saved" ? { kind: "repos", count: needing } : null;
}

export function OrchestratorSetup({
  accounts,
  agent,
  onRecheck,
  startRef,
  onReady,
  onPhase,
  clones,
  picked,
}: {
  readonly accounts: readonly AccountConfig[];
  /**
   * Keys (`account/owner/repo`) of the repos picked for work; every other repo stays read-only.
   * `null` (a run resumed past the picking step) keeps the repos that already work.
   */
  readonly picked: ReadonlySet<string> | null;
  /**
   * The forge sizes once the working-copies step was confirmed (#755): missing copies are then
   * cloned in the background; `null` leaves them to the dispatcher.
   */
  readonly clones: Sizes | null;
  /** The worker agent's precheck (#714): "done" only once a worker can actually start. */
  readonly agent: AgentCheck;
  readonly onRecheck: () => void;
  /** Filled with the run while there is something to set up; the step's main button calls it. */
  readonly startRef: RefObject<(() => void) | null>;
  /** Whether there is anything to set up (repos read and at least one picked). */
  readonly onReady: (ready: boolean) => void;
  /** Told when a run starts and ends; `ok` once every part and repo is set up. */
  readonly onPhase: (phase: SetupPhase, ok: boolean) => void;
}) {
  const [targets, setTargets] = useState<Targets>("loading");
  const [round, setRound] = useState(0);
  const [backlog, setBacklog] = useState<Backlog>(BACKLOG_DEFAULT);
  const [system, setSystem] = useState<Partial<Record<SystemPart, RowState>>>({});
  const [rows, setRows] = useState<Record<string, RowState>>({});
  const [phase, setPhase] = useState<SetupPhase>("idle");
  const [finishedOk, setFinishedOk] = useState(false);
  const [keychainAsk, setKeychainAsk] = useState(false);
  const [queued, setQueued] = useState(0);
  const [later, setLater] = useState(false);
  const [labels, setLabels] = useState<LabelTally | null>(null);
  const [merge, setMerge] = useState<MergeNote | null>(null);
  const [active, setActive] = useState<ReadonlySet<string>>(() => new Set());
  const missing = (target: SetupTarget) => {
    if (clones === null) {
      setLater(true);
      return;
    }
    const size_kb = clones.get(sizeKey(target.account, target.repo)) ?? null;
    void clonesStart([{ ...target, size_kb }]).then(
      () => {
        setQueued((n) => n + 1);
      },
      () => undefined,
    );
  };

  const accountIds = accounts.map((a) => a.id).join("\n");
  useEffect(() => {
    let live = true;
    const ids = accountIds === "" ? [] : accountIds.split("\n");
    // Each account on its own, so a failure keeps its cause (keychain, token, network) (#714).
    const read = (account: string): Promise<AccountRepos> =>
      listRepos(account).then(
        (repos) => ({ account, repos }),
        (error: unknown) => ({ account, error }),
      );
    Promise.all([getSettings(), Promise.all(ids.map(read))]).then(
      ([settings, results]) => {
        if (!live) return;
        const loaded = loadTargets(results, settings.disabled_repos);
        setTargets(loaded.kind === "targets" ? loaded.targets : { failures: loaded.failures });
      },
      () => {
        if (live) setTargets("failed");
      },
    );
    return () => {
      live = false;
    };
  }, [accountIds, round]);

  const mark = (part: SystemPart, state: RowState) => {
    setSystem((s) => ({ ...s, [part]: state }));
  };
  const markRepo = (target: SetupTarget, state: RowState) => {
    setRows((r) => ({ ...r, [targetKey(target)]: state }));
  };

  /** Runs one machine-wide part; a failure is shown on its row and the run goes on. */
  const part = async (name: SystemPart, action: () => Promise<boolean>): Promise<RowState> => {
    mark(name, { state: "working" });
    try {
      const did = await action();
      mark(name, { state: did ? "done" : "skipped" });
      track({ type: "setup_part", part: name, result: did ? "done" : "skipped" });
      return { state: did ? "done" : "skipped" };
    } catch (err: unknown) {
      const unsupported = err instanceof Unsupported;
      mark(name, { state: unsupported ? "unsupported" : "failed" });
      track({ type: "setup_part", part: name, result: unsupported ? "unsupported" : "failed" });
      return { state: unsupported ? "unsupported" : "failed" };
    }
  };
  const fine = (row: RowState) => row.state === "done" || row.state === "skipped";

  const run = async () => {
    if (!isList(targets)) return;
    const list = retryTargets(targets, rows);
    setPhase("running");
    onPhase("running", false);
    for (const target of list) markRepo(target, { state: "waiting" });
    let ok = true;

    // Failures of the service calls, by the service they name: both service rows are set from
    // the real state at the end, so a classifier that failed to load while the dispatcher was
    // installed shows on the classifier's row, not on the dispatcher's.
    const failures: ServiceFailure[] = [];
    const service = async <T,>(fallback: ServiceName, call: Promise<T>): Promise<T> => {
      try {
        return await call;
      } catch (err: unknown) {
        failures.push(serviceFailure(err, fallback));
        throw err;
      }
    };

    const status = await setupStatus().catch(() => null);
    const classifierRan = await part("service", async () => {
      if (status === null) throw new Error("status");
      const action = serviceAction(status);
      if (action === "unsupported") throw new Unsupported("service");
      if (action === "present") return false;
      await service("classifier", setupInstallService());
      return true;
    });

    const keychain = await part("keychain", async () => {
      let asked = false;
      for (const account of accounts) {
        const access = await serviceTokenAccess(account.id);
        if (access === "readable" || access === "unsupported") continue;
        if (access !== "needsPrompt") throw new Error(access);
        setKeychainAsk(true);
        asked = true;
        const granted = await serviceTokenGrant(account.id);
        if (granted !== "readable") throw new Error(granted);
      }
      setKeychainAsk(false);
      return asked;
    });
    ok = fine(keychain) && ok;
    setKeychainAsk(false);

    const stored: Record<string, Readonly<Record<string, RepoState>>> = {};
    const chosen: SetupTarget[] = [];
    let tally = NO_LABELS;
    for (const target of list) {
      markRepo(target, { state: "working" });
      try {
        stored[target.account] ??= await step("activate", repoStates(target.account));
        const isPicked =
          picked === null
            ? stored[target.account]?.[target.repo] === "active"
            : picked.has(targetKey(target));
        if (isPicked) chosen.push(target);
        const found = await setUpRepo(
          target,
          isPicked,
          stored[target.account] ?? {},
          backlog,
          missing,
        );
        tally = addLabels(tally, found);
        markRepo(target, { state: "done" });
        track({ type: "setup_part", part: "repo", result: "done" });
      } catch (err: unknown) {
        ok = false;
        // Which part of a repo failed, never which repo.
        track({
          type: "setup_part",
          part: err instanceof PartError ? err.part : "repo",
          result: "failed",
        });
        markRepo(target, {
          state: "failed",
          ...(err instanceof PartError ? { part: err.part } : {}),
        });
      }
    }

    // A retry runs only the failed repos; its counts add to the first run's.
    setLabels((prev) => (prev === null ? tally : addLabels(prev, tally)));
    setActive((prev) => new Set([...prev, ...chosen.map((tg) => targetKey(tg))]));
    // The switched-on repos' merge styles, once their rules exist (#367, #383).
    const aligned = await alignMergeStyles(chosen).catch(() => null);
    if (aligned !== null) setMerge(aligned);

    const skill = await part("skill", async () => {
      const settings = await getSettings();
      const where = workerSkillTarget(stepAgent(settings.ai, "orchestrator"));
      if (workerSeesSkill(await skillCatalog(where))) return false;
      await installSkillPackage(where, "questions");
      return true;
    });
    ok = fine(skill) && ok;

    const dispatcherRan = await part("dispatcher", async () => {
      const now = await setupStatus();
      if (!now.services_supported) throw new Unsupported("dispatcher");
      if (now.dispatcher_service === "missing") {
        await service("dispatcher", setupServiceAction("dispatcher", "install"));
      }
      await service("dispatcher", setupStartDispatcher());
      return true;
    });

    // Both service rows from what really runs now, each with its own failure (also on a retry).
    const after = await setupStatus().catch(() => null);
    const latest = (name: ServiceName) => failures.findLast((f) => f.service === name);
    const classifierRow = serviceRow("classifier", after, latest("classifier"), classifierRan);
    const dispatcherRow = serviceRow("dispatcher", after, latest("dispatcher"), dispatcherRan);
    mark("service", classifierRow);
    mark("dispatcher", dispatcherRow);
    ok = fine(classifierRow) && fine(dispatcherRow) && ok;

    // The skill may have just been installed; the worker agent is checked again for the result.
    onRecheck();
    setFinishedOk(ok);
    setPhase("finished");
    onPhase("finished", ok);
  };

  const ready = isList(targets) && targets.length > 0;
  useEffect(() => {
    startRef.current = ready && phase === "idle" ? () => void run() : null;
  });
  useEffect(() => {
    onReady(ready);
  }, [ready, onReady]);

  const reload = () => {
    setTargets("loading");
    setRound((r) => r + 1);
  };
  if (targets === "loading") {
    return (
      <p className="settings-page__hint" role="status" data-testid="onboarding-setup-loading">
        {t("onboarding.setupLoading")}
      </p>
    );
  }
  if (targets === "failed") {
    return (
      <ErrorBar
        message={t("onboarding.setupLoadFailed")}
        actionLabel={t("onboarding.reposRetry")}
        onAction={reload}
        testId="onboarding-setup-load-error"
      />
    );
  }
  if (!isList(targets)) {
    // Each failed account with its cause and way out; the keychain one offers the approval.
    return (
      <div className="onboarding__setup" data-testid="onboarding-setup-load-error">
        {targets.failures.map(({ account, error }) => {
          const config = accounts.find((a) => a.id === account);
          return config === undefined ? null : (
            <RepoLoadError
              key={account}
              account={config}
              error={error}
              onRetry={reload}
              testId={`onboarding-setup-load-error-${scopeId(account)}`}
            />
          );
        })}
      </div>
    );
  }
  if (targets.length === 0) {
    return (
      <p className="settings-page__hint" data-testid="onboarding-setup-none">
        {t("onboarding.setupNone")}
      </p>
    );
  }

  const counts = tally(rows);
  const started = phase !== "idle";
  const percent = setupPercent(rows, targets.length);
  const progressText = t("onboarding.setupProgress", { done: counts.done, total: targets.length });
  // While the agent is checked again, nothing claims "done" yet.
  const outcome =
    phase === "finished" && (agent.state !== "checking" || !finishedOk)
      ? setupOutcome(finishedOk, agent)
      : null;
  const unsupported = Object.values(system).some((s) => s.state === "unsupported");
  const pickedCount =
    picked === null ? null : targets.filter((tg) => picked.has(targetKey(tg))).length;
  return (
    <div className="onboarding__setup" data-testid="onboarding-setup">
      <p className="settings-page__hint" data-testid="onboarding-setup-migrate">
        {t("onboarding.setupLabelsIntro", { count: targets.length })}
      </p>
      {pickedCount !== null && (
        <p className="settings-page__hint" role="status" data-testid="onboarding-setup-picked">
          {pickedCount === 0
            ? t("onboarding.setupPickedNone")
            : t("onboarding.setupPicked", { count: pickedCount, total: targets.length })}
        </p>
      )}

      {pickedCount !== 0 && (
        <fieldset
          className="backlog-choice"
          disabled={started}
          data-testid="onboarding-setup-backlog"
        >
          <legend className="repo-preview__title">{t("onboarding.setupBacklog")}</legend>
          {BACKLOG_CHOICES.map((choice) => (
            <label
              key={choice}
              className="backlog-choice__option"
              data-testid={`onboarding-setup-backlog-${choice}`}
            >
              <input
                type="radio"
                name="onboarding-setup-backlog"
                checked={backlog === choice}
                onChange={() => {
                  setBacklog(choice);
                }}
                data-testid={`onboarding-setup-backlog-${choice}-input`}
              />
              <span>
                <span className="backlog-choice__label">{t(BACKLOG_LABEL[choice])}</span>
                <span className="settings-switch__hint">{t(BACKLOG_EFFECT[choice])}</span>
              </span>
            </label>
          ))}
        </fieldset>
      )}

      {/* What the run will do to the labels of each picked repo, read before it writes (#591). */}
      {!started && <LabelPreview targets={targets} testId="onboarding-setup-labels" />}

      {started && (
        <>
          <div className="onboarding__setup-meter" data-testid="onboarding-setup-meter">
            <div className="onboarding__setup-meter-head">
              <span className="wizard-label" role="status" data-testid="onboarding-setup-progress">
                {progressText}
              </span>
              <span className="onboarding__setup-percent" aria-hidden="true">
                {formatPercent(percent)}
              </span>
            </div>
            <div
              className="onboarding__progress"
              role="progressbar"
              aria-label={t("onboarding.setupReposTitle")}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={percent}
              aria-valuetext={progressText}
              data-testid="onboarding-setup-progressbar"
            >
              <span
                className="onboarding__progress-bar"
                style={{ inlineSize: `${String(percent)}%` }}
              />
            </div>
          </div>
          <ul className="onboarding__setup-list" data-testid="onboarding-setup-system">
            {SYSTEM_PARTS.map((name) => (
              <Row
                key={name}
                label={t(PART_TEXT[name])}
                row={system[name] ?? { state: "waiting" }}
                testId={`onboarding-setup-${name}`}
              />
            ))}
          </ul>
          {keychainAsk && (
            <p
              className="settings-switch__hint"
              role="status"
              data-testid="onboarding-setup-keychain-hint"
            >
              {t("onboarding.setupKeychainHint")}
            </p>
          )}
          <p className="wizard-label" data-testid="onboarding-setup-repos-title">
            {t("onboarding.setupReposTitle")}
          </p>
          <ul
            className="onboarding__setup-list onboarding__setup-repos"
            data-testid="onboarding-setup-repos"
          >
            {targets.map((target) => (
              <Row
                key={targetKey(target)}
                label={target.repo}
                row={rows[targetKey(target)] ?? { state: "done" }}
                testId={`onboarding-setup-repo-${target.repo.replace("/", "-")}`}
              />
            ))}
          </ul>
        </>
      )}

      {queued > 0 && <ClonesProgress revision={queued} />}
      {later && (
        <p className="settings-switch__hint" data-testid="onboarding-setup-clones-later">
          {t("copies.clonesLater")}
        </p>
      )}

      {/* The worker agent is checked before the run and again after it (#714). */}
      {phase !== "running" && (
        <AgentCheckPanel check={agent} onRecheck={onRecheck} testId="onboarding-setup-agent" />
      )}
      {phase === "finished" && labels !== null && (
        <p className="settings-page__hint" data-testid="onboarding-setup-labels-done">
          {t("onboarding.setupLabelsDone", { ...labels })}
        </p>
      )}
      {phase === "finished" && merge?.kind === "global" && (
        <p className="settings-page__hint" data-testid="onboarding-setup-merge">
          {t("onboarding.setupMergeGlobal", {
            from: t(MERGE_LABELS[merge.from]),
            to: t(MERGE_LABELS[merge.to]),
          })}
        </p>
      )}
      {phase === "finished" && merge?.kind === "repos" && (
        <p className="settings-page__hint" data-testid="onboarding-setup-merge">
          {t("onboarding.setupMergeRepos", { count: merge.count })}
        </p>
      )}
      {phase === "finished" && <DesktopOffer testId="onboarding-setup-desktop" />}
      {outcome === "done" && (
        <p className="settings-page__hint" role="status" data-testid="onboarding-setup-done">
          {active.size === 0
            ? t("onboarding.setupDoneNone")
            : t("onboarding.setupDoneSome", { count: active.size })}
        </p>
      )}
      {outcome === "agent" && (
        <p className="settings-page__hint" role="status" data-testid="onboarding-setup-done-agent">
          {t("onboarding.setupDoneAgent", { agent: AGENT_NAME[agent.kind] })}
        </p>
      )}
      {outcome === "partial" && unsupported && (
        <p className="settings-page__hint" data-testid="onboarding-setup-unsupported">
          {t("onboarding.setupUnsupportedHint")}
        </p>
      )}
      {outcome === "partial" && !unsupported && (
        <ErrorBar
          message={t("onboarding.setupPartial")}
          actionLabel={t("onboarding.setupRetry")}
          onAction={() => {
            setSystem({});
            void run();
          }}
          log
          testId="onboarding-setup-error"
        />
      )}
    </div>
  );
}

function Row({
  label,
  row,
  testId,
}: {
  readonly label: string;
  readonly row: RowState;
  readonly testId: string;
}) {
  const note =
    row.state === "failed"
      ? row.part === undefined
        ? t("onboarding.setupFailed")
        : t("onboarding.setupFailedPart", { part: t(REPO_PART_TEXT[row.part]) })
      : row.state === "working"
        ? t("onboarding.setupWorking")
        : row.state === "waiting"
          ? t("onboarding.setupWaiting")
          : row.state === "skipped"
            ? t("onboarding.setupSkipped")
            : row.state === "unsupported"
              ? t("onboarding.setupUnsupported")
              : t("onboarding.setupOk");
  return (
    <li
      className={`onboarding__setup-row onboarding__setup-row--${row.state}`}
      data-state={row.state}
      data-testid={testId}
    >
      <span className="onboarding__setup-mark" aria-hidden="true">
        {row.state === "done" || row.state === "skipped" ? (
          <Icon name="check" />
        ) : row.state === "failed" ? (
          "!"
        ) : null}
      </span>
      <span className="onboarding__setup-name" title={label}>
        {label}
      </span>
      <span className="settings-switch__hint">{note}</span>
      {row.state === "failed" && row.cause !== undefined && (
        <div className="onboarding__setup-reason" data-testid={`${testId}-reason`}>
          <p className="onboarding__setup-cause">{t(CAUSE_TEXT[row.cause])}</p>
          {row.detail !== undefined && (
            <details className="onboarding__setup-details">
              <summary data-testid={`${testId}-detail-toggle`}>
                {t("onboarding.setupDetails")}
              </summary>
              <code data-testid={`${testId}-detail`}>{row.detail}</code>
            </details>
          )}
        </div>
      )}
    </li>
  );
}
