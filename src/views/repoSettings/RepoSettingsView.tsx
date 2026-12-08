// One repository's settings (#926): everything Gitoodo does in this repository on one page next
// to the repository, opened from its header, its row menu in the sidebar, the repository list in
// the app settings and the settings search. Every change saves at once (#935). The settings stay
// where they were (app settings, orchestration.json, repo_options); nothing goes into the repo.

import { useEffect, useState, type ReactNode } from "react";
import {
  dispatcherSettings,
  getSettings,
  repoOptions,
  setRepoMergeMethod,
  type MergeMethod,
} from "../../core/api";
import type { AccountConfig, Settings } from "../../core/types";
import { t, tp, useLanguage } from "../../i18n";
import { backTarget, useRouter } from "../../state/router";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { RepoName } from "../../ui/RepoName";
import { SectionHeader } from "../../ui/SectionHeader";
import { AdvancedSection } from "../settings/AdvancedSection";
import { MERGE_LABELS } from "../settings/dispatcher";
import { Page, useSave } from "../settings/GeneralPages";
import { DaysField } from "../settings/LeitstandPage";
import { repoOverride, setRepoDays, staleOf } from "../settings/leitstand";
import { ProjectSetupPage } from "../settings/ProjectSetup";
import { ReadinessPanel } from "../settings/Readiness";
import { ReleaseSwitch } from "../settings/ReleaseSwitch";
import { LocalCopy } from "../settings/RepoDetail";
import {
  RepoForgeLanguagePanel,
  RepoQuestionsPanel,
  RepoWorkersPanel,
} from "../settings/RepoOptions";
import { RepoChecksPanel, RepoScorePanel } from "../settings/RepoPolicy";
import { HouseRulesPanel } from "../settings/HouseRules";
import { RepositoryInstructions } from "../settings/RepositoryInstructions";
import { PromisesPanel } from "../settings/Promises";
import { ApprovalPolicyPanel } from "../settings/ApprovalPolicy";
import { RepoBranchesPanel } from "../settings/RepoBranches";
import { RepoReviewPanel } from "../settings/RepoReview";
import { AccountRepos } from "../settings/RepoStates";
import { RightsCheckPanel } from "../settings/RightsPanel";
import { SaveStatus, useInstantSave } from "../settings/SaveStatus";
import {
  REPO_ADVANCED,
  REPO_SECTION_HINTS,
  REPO_SECTION_TITLES,
  CHECKOUT_FILES_SECTION,
  repoSectionOf,
  type RepoSection,
} from "../settings/structure";
import { tabLabel } from "../shell/tabLabel";
import "../settings/Settings.css";
import "./RepoSettingsView.css";

const ID = "repo-settings";

/** Element id of a section's heading; search hits and deep links focus it. */
function sectionTitleId(section: RepoSection): string {
  return `${ID}-${section}-title`;
}

/** One section of the page: its heading, what it is about and its options. */
function Section({
  section,
  children,
}: {
  readonly section: RepoSection;
  readonly children: ReactNode;
}) {
  return (
    <section
      className="settings-section repo-settings__section"
      aria-labelledby={sectionTitleId(section)}
      data-testid={`${ID}-${section}`}
    >
      <SectionHeader
        title={<span tabIndex={-1}>{t(REPO_SECTION_TITLES[section])}</span>}
        id={sectionTitleId(section)}
        testId={`${ID}-${section}-title`}
      />
      <p className="settings-switch__hint repo-settings__hint">{t(REPO_SECTION_HINTS[section])}</p>
      {children}
    </section>
  );
}

type MergeLoad =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | {
      readonly state: "ready";
      readonly own: MergeMethod | null;
      readonly fallback: MergeMethod;
      readonly methods: readonly MergeMethod[];
    };

/**
 * The repository's merge style (#367, #926): the default of all repositories, or one of its own.
 * Stored with the repository's options in orchestration.json, written only by the app.
 */
function MergeStylePanel({ account, repo }: { readonly account: string; readonly repo: string }) {
  const testId = `${ID}-merge`;
  const [load, setLoad] = useState<MergeLoad>({ state: "loading" });
  const [round, setRound] = useState(0);
  const save = useInstantSave();
  useEffect(() => {
    let live = true;
    Promise.all([repoOptions(account, repo), dispatcherSettings()]).then(
      ([options, settings]) => {
        if (!live) return;
        setLoad({
          state: "ready",
          own: options.merge_method ?? null,
          fallback: settings.form.merge_method,
          methods: settings.merge_methods,
        });
      },
      () => {
        if (live) setLoad({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  if (load.state === "loading")
    return <p className="settings-status">{t("repoSettings.loading")}</p>;
  if (load.state === "failed")
    return (
      <ErrorBar
        message={t("settings.loadFailed")}
        actionLabel={t("settings.retry")}
        onAction={() => {
          setLoad({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );

  const style = t(MERGE_LABELS[load.fallback]);
  // A stored style the core no longer offers still shows, so the select never lies.
  const methods =
    load.own !== null && !load.methods.includes(load.own)
      ? [...load.methods, load.own]
      : load.methods;
  const pick = (method: MergeMethod | null) => {
    if (method === load.own) return;
    const before = load.own;
    setLoad({ ...load, own: method });
    save.run("merge", () =>
      setRepoMergeMethod(account, repo, method).then(
        (stored) => {
          setLoad((now) =>
            now.state === "ready" ? { ...now, own: stored.merge_method ?? null } : now,
          );
        },
        (err: unknown) => {
          // The control shows what is stored; the bar offers to send the choice again.
          setLoad((now) => (now.state === "ready" ? { ...now, own: before } : now));
          throw err;
        },
      ),
    );
  };
  return (
    <div className="repo-settings__merge" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <label className="wizard-label" htmlFor={`${testId}-select`}>
          {t("repoSettings.mergeLabel")}
        </label>
        <div className="repo-settings__row">
          <select
            id={`${testId}-select`}
            className="input repo-settings__select"
            value={load.own ?? ""}
            aria-describedby={`${testId}-hint`}
            onChange={(e) => {
              const value = e.target.value;
              pick(value === "" ? null : (value as MergeMethod));
            }}
            data-testid={`${testId}-select`}
          >
            <option value="">{t("repoSettings.mergeDefaultOption", { style })}</option>
            {methods.map((method) => (
              <option key={method} value={method}>
                {t(MERGE_LABELS[method])}
              </option>
            ))}
          </select>
          {load.own !== null && (
            <Button
              variant="secondary"
              onClick={() => {
                pick(null);
              }}
              aria-label={t("repoSettings.useDefaultFor", {
                setting: t("repoSettings.mergeLabel"),
              })}
              data-testid={`${testId}-default`}
            >
              {t("repoSettings.useDefault")}
            </Button>
          )}
          {/* "Saved" beside the choice, so no empty line waits under it. */}
          <SaveStatus
            state={save.state}
            onRetry={save.retry}
            testId={testId}
            message={t("repoSettings.mergeFailed")}
          />
        </div>
        <span className="wizard-hint" id={`${testId}-hint`} data-testid={`${testId}-hint`}>
          {load.own === null
            ? t("repoSettings.mergeFollows", { style })
            : t("repoSettings.mergeOwn", { style })}
        </span>
      </div>
    </div>
  );
}

/** When an issue of this repository counts as stale: the default, or its own number of days. */
function RepoStalePanel({
  account,
  repo,
  settings,
  onSave,
}: {
  readonly account: string;
  readonly repo: string;
  readonly settings: Settings;
  readonly onSave: (next: Settings) => void;
}) {
  const testId = `${ID}-stale`;
  const stale = staleOf(settings);
  const own = repoOverride(stale, account, repo);
  const commit = (days: number | null) => {
    // `settings` is what the last save stored, so other app settings are kept as they are.
    onSave({ ...settings, stale: setRepoDays(stale, account, repo, days) });
  };
  return (
    <div className="repo-settings__stale" data-testid={testId}>
      <DaysField
        // A reset to the default empties the field: a new mount takes the stored value.
        key={own === null ? "default" : "own"}
        testId={`${testId}-days`}
        label={t("repoSettings.staleLabel")}
        hint={
          own === null
            ? tp("repoSettings.staleFollows", stale.days)
            : tp("repoSettings.staleOwn", stale.days)
        }
        days={own}
        placeholder={stale.days}
        onCommit={commit}
      />
      {own !== null && (
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={() => {
              commit(null);
            }}
            aria-label={t("repoSettings.useDefaultFor", { setting: t("repoSettings.staleLabel") })}
            data-testid={`${testId}-default`}
          >
            {t("repoSettings.useDefault")}
          </Button>
        </div>
      )}
    </div>
  );
}

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly settings: Settings };

/** The page's sections for one connected repository. */
function RepoSettingsPage({
  account,
  repo,
  section,
  checkoutFiles,
  onBack,
  backLabel,
}: {
  readonly account: AccountConfig;
  readonly repo: string;
  readonly section: RepoSection | null;
  /** Opened at the checkout files inside "Workers": they take the focus once loaded. */
  readonly checkoutFiles: boolean;
  readonly onBack: () => void;
  readonly backLabel: string;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);
  const [instructionsRevision, setInstructionsRevision] = useState(0);
  const [adopting, setAdopting] = useState(false);
  const [advanced, setAdvanced] = useState(section !== null && REPO_ADVANCED.includes(section));
  const app = useSave((stored) => {
    setLoaded({ state: "ready", settings: stored });
  });
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setLoaded({ state: "ready", settings });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [round]);

  if (adopting)
    return (
      <ProjectSetupPage
        initialMode="adopt"
        initialAccount={account.id}
        initialRepo={repo}
        backLabel={t("repoSettings.title")}
        onOpen={() => {
          setAdopting(false);
        }}
        onBack={() => {
          setAdopting(false);
        }}
      />
    );

  // The checkout files show once the repository's options loaded; they focus themselves then.
  const focus = checkoutFiles
    ? `#${ID}-workers-checkout-label`
    : section === null
      ? undefined
      : `#${sectionTitleId(section)} > span`;
  return (
    <Page
      page="repoSettings"
      // A narrow window cuts the name in its middle, never breaks it into two lines (#1343).
      title={<RepoName name={repo} className="repo-name--heading" />}
      hint={t("repoSettings.hint")}
      backLabel={backLabel}
      onBack={onBack}
      focusSelector={focus}
    >
      <Section section="autopilot">
        {loaded.state === "ready" && (
          <AccountRepos
            account={account}
            disabled={loaded.settings.disabled_repos}
            busy={app.busy}
            only={repo}
            onReadiness={() => {
              document.getElementById("readiness-title")?.focus();
            }}
            onDisabled={(next) => {
              app.save({ ...loaded.settings, disabled_repos: next });
            }}
          />
        )}
        {loaded.state === "loading" && (
          <p className="settings-status">{t("repoSettings.loading")}</p>
        )}
        {loaded.state === "failed" && (
          <ErrorBar
            message={t("settings.loadFailed")}
            actionLabel={t("settings.retry")}
            onAction={() => {
              setLoaded({ state: "loading" });
              setRound((n) => n + 1);
            }}
            testId={`${ID}-load-error`}
          />
        )}
        <RightsCheckPanel account={account} repo={repo} testId={ID} />
      </Section>
      <Section section="merging">
        <RepoBranchesPanel
          account={account.id}
          repo={repo}
          testId={`${ID}-branches`}
          onIntegrationSaved={() => {
            setInstructionsRevision((revision) => revision + 1);
          }}
        />
        <MergeStylePanel account={account.id} repo={repo} />
        <RepoChecksPanel account={account.id} repo={repo} testId={`${ID}-checks`} />
        <RepositoryInstructions account={account.id} repo={repo} revision={instructionsRevision} />
        <HouseRulesPanel account={account.id} repo={repo} testId={`${ID}-house-rules`} />
        <PromisesPanel account={account.id} repo={repo} testId={`${ID}-promises`} />
        <ApprovalPolicyPanel account={account.id} repo={repo} testId={`${ID}-approval-policy`} />
      </Section>
      <Section section="review">
        <RepoReviewPanel account={account.id} repo={repo} testId={`${ID}-review`} />
      </Section>
      <Section section="questions">
        <RepoQuestionsPanel account={account.id} repo={repo} testId={`${ID}-questions`} />
        <RepoForgeLanguagePanel account={account.id} repo={repo} testId={`${ID}-forge-language`} />
      </Section>
      <Section section="workers">
        <RepoWorkersPanel
          account={account.id}
          repo={repo}
          testId={`${ID}-workers`}
          focusCheckout={checkoutFiles}
        />
      </Section>
      <Section section="releases">
        <ReleaseSwitch account={account.id} repo={repo} testId={`${ID}-releases`} />
      </Section>
      <Section section="local">
        <LocalCopy account={account.id} repo={repo} testId={ID} />
      </Section>
      <Section section="forge">
        <ReadinessPanel account={account} repo={repo} />
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={() => {
              setAdopting(true);
            }}
            data-testid={`${ID}-adopt`}
          >
            {t("repoDetail.adopt")}
          </Button>
        </div>
      </Section>
      <AdvancedSection testId={`${ID}-advanced`} open={advanced} onToggle={setAdvanced}>
        <Section section="order">
          <RepoScorePanel account={account.id} repo={repo} testId={`${ID}-score`} />
        </Section>
        <Section section="overview">
          {loaded.state === "ready" && (
            <RepoStalePanel
              account={account.id}
              repo={repo}
              settings={loaded.settings}
              onSave={app.save}
            />
          )}
        </Section>
      </AdvancedSection>
      <SaveStatus state={app.state} onRetry={app.retry} testId={ID} />
    </Page>
  );
}

/** The view the router shows for `repoSettings`. */
export function RepoSettingsScreen() {
  useLanguage();
  const router = useRouter();
  const { accounts } = useSync();
  const target = router.repoSettings;
  const account = target === null ? undefined : accounts.find((a) => a.id === target.account);
  const back = tabLabel(backTarget(router));
  if (target === null || account === undefined)
    return (
      <div className="settings-page" data-testid={`${ID}-gone`}>
        <EmptyState>{t("repoSettings.gone")}</EmptyState>
        <Button variant="secondary" onClick={router.back} data-testid={`${ID}-gone-back`}>
          {back}
        </Button>
      </div>
    );
  return (
    <div className="repo-settings" data-testid={ID}>
      <RepoSettingsPage
        // Each open is a fresh visit: a search hit for the shown page focuses its section again.
        key={`${account.id}/${target.repo}/${String(router.navRequest)}`}
        account={account}
        repo={target.repo}
        section={repoSectionOf(target.section)}
        checkoutFiles={target.section === CHECKOUT_FILES_SECTION}
        onBack={router.back}
        backLabel={back}
      />
    </div>
  );
}
