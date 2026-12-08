// Worker account (#764): per forge host how the worker account comes about. Where Gitoodo can create
// it, its card comes first and the manual guide waits behind "Lieber selbst anlegen"; where it
// cannot, one line says why and the guide follows directly. Why a worker account helps and what
// working without one means sit in collapsed disclosures. Once a worker account acts, its check.
// Shared by the onboarding step and the settings section; the token wizards (connect a worker
// account, renew the own token) are shown by the parent.

import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { openUrl } from "../../core/api";
import {
  checkWorkerAccount,
  grantWorkerAccess,
  setWorkerAccount,
  storedGitLogin,
  workerCreatePlan,
  type CreatePlan,
  type RepoResult,
  type WorkerCheck,
  type WorkerHost,
  type WorkerOverview,
} from "../../core/workerApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { RightsBlock, useRightNeeds } from "../settings/RightsPanel";
import { RIGHT_PURPOSE } from "../settings/tokenBlock";
import { hostLabel } from "../settings/wizard";
import { CreateWorker } from "./CreateWorker";
import { canCreateOn, guideReason, leftoverText, setupMode, type HostSetup } from "./createModel";
import { forgeLinks, guideSteps, lackingRepos, separateCandidates, verdict } from "./model";
import "./WorkerAccount.css";

/** The worker account's rights: the orchestrator's without repository settings (no admin role needed). */
function useWorkerNeeds(host: WorkerHost) {
  const load = useRightNeeds(host.kind, "orchestrator");
  return load.state === "ready"
    ? { state: "ready" as const, needs: load.needs.filter((n) => n.right !== "repo_settings") }
    : load;
}

function useOpen() {
  const [failed, setFailed] = useState(false);
  const open = (url: string) => {
    setFailed(false);
    openUrl(url).catch(() => {
      setFailed(true);
    });
  };
  return { open, failed };
}

type GrantState =
  | { readonly state: "idle" | "running" | "failed" }
  | { readonly state: "done"; readonly left: readonly RepoResult[] };

type CheckLoad =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly check: WorkerCheck };

/** Checks the stored token of `account` as worker account and names every gap with its fix. */
export function WorkerCheckView({
  host,
  account,
  testId,
}: {
  readonly host: WorkerHost;
  readonly account: string;
  readonly testId: string;
}) {
  const [load, setLoad] = useState<CheckLoad>({ state: "loading" });
  const ticket = useRef(0);
  const { open, failed: openFailed } = useOpen();
  const request = useCallback(
    (mine: number) => {
      checkWorkerAccount(account).then(
        (check) => {
          if (mine === ticket.current) setLoad({ state: "ready", check });
        },
        () => {
          if (mine === ticket.current) setLoad({ state: "failed" });
        },
      );
    },
    [account],
  );
  useEffect(() => {
    const current = ticket;
    request(++current.current);
    return () => {
      current.current++;
    };
  }, [request]);
  const run = () => {
    setLoad({ state: "loading" });
    request(++ticket.current);
  };
  const [grant, setGrant] = useState<GrantState>({ state: "idle" });
  const giveAccess = () => {
    setGrant({ state: "running" });
    grantWorkerAccess(account).then(
      (result) => {
        setGrant({
          state: "done",
          left: result.repos.filter((r) => r.status === "manual" || r.status === "failed"),
        });
        run();
      },
      () => {
        setGrant({ state: "failed" });
      },
    );
  };
  const links = forgeLinks(host.kind, host.base_url);
  const result = load.state === "ready" ? verdict(load.check) : null;
  return (
    <section
      className="rights-check worker-check"
      data-state={result === null || result === "ok" ? "complete" : "missing"}
      aria-busy={load.state === "loading"}
      data-testid={testId}
    >
      {load.state === "loading" && (
        <p className="rights-check__text" role="status" data-testid={`${testId}-loading`}>
          {t("workerAccount.checking")}
        </p>
      )}
      {load.state === "failed" && (
        <p className="rights-check__text" role="status" data-testid={`${testId}-failed`}>
          {t("workerAccount.checkFailed")}
        </p>
      )}
      {load.state === "ready" && result === "ok" && (
        <p
          className="rights-check__text rights-check__text--complete"
          role="status"
          data-testid={`${testId}-ok`}
        >
          <Icon name="check" />
          {t(
            load.check.repos.length === 0 ? "workerAccount.checkNoRepos" : "workerAccount.checkOk",
            {
              login: load.check.login,
            },
          )}
        </p>
      )}
      {load.state === "ready" && result === "scopes" && (
        <p className="rights-check__text" role="status" data-testid={`${testId}-scopes`}>
          {t("workerAccount.checkScopes", {
            login: load.check.login,
            scopes: load.check.missing_scopes.join(", "),
          })}
        </p>
      )}
      {load.state === "ready" && result === "repos" && (
        <>
          <p className="rights-check__text" role="status" data-testid={`${testId}-repos`}>
            {t("workerAccount.checkRepos", { login: load.check.login })}
          </p>
          <ul className="worker-check__repos" data-testid={`${testId}-repo-list`}>
            {lackingRepos(load.check).map((r) => (
              <li key={r.repo} className="worker-check__repo">
                <span className="worker-check__repo-name">
                  <span className="worker-check__repo-full">{r.repo}</span>
                  <span className="worker-check__repo-gap">
                    {r.visible
                      ? t("workerAccount.repoMissing", {
                          rights: r.missing.map((m) => t(RIGHT_PURPOSE[m.right])).join(", "),
                        })
                      : t("workerAccount.repoHidden")}
                  </span>
                </span>
                <Button
                  variant="secondary"
                  aria-label={t("workerAccount.repoFixLabel", { repo: r.repo })}
                  onClick={() => {
                    open(links.access(r.repo));
                  }}
                  data-testid={`${testId}-fix-${r.repo}`}
                >
                  {t("workerAccount.repoFix")}
                  <Icon name="external" />
                </Button>
              </li>
            ))}
          </ul>
          <p className="rights-check__text">{t("workerAccount.fixHint")}</p>
          <p className="rights-check__text">
            {t(
              host.kind === "github" ? "workerAccount.grantHintGithub" : "workerAccount.grantHint",
            )}
          </p>
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="primary"
              busy={grant.state === "running"}
              onClick={giveAccess}
              data-testid={`${testId}-grant`}
            >
              {t(
                grant.state === "running" ? "workerAccount.grantRunning" : "workerAccount.grantAll",
              )}
            </Button>
          </div>
        </>
      )}
      {grant.state === "failed" && (
        <ErrorBar message={t("workerAccount.grantFailed")} testId={`${testId}-grant-error`} />
      )}
      {grant.state === "done" && grant.left.length > 0 && (
        <ul className="worker-reasons__list" data-testid={`${testId}-grant-left`}>
          {grant.left.map((r) => {
            const text = leftoverText(r);
            return <li key={`${r.repo}-${r.status}`}>{t(text.key, text.vars)}</li>;
          })}
        </ul>
      )}
      {openFailed && (
        <ErrorBar message={t("workerAccount.openFailed")} testId={`${testId}-open-error`} />
      )}
      {load.state !== "loading" && (
        <Button variant="secondary" onClick={run} data-testid={`${testId}-recheck`}>
          <Icon name="sync" />
          {t("rights.recheck")}
        </Button>
      )}
    </section>
  );
}

/** The four steps of a worker account on this forge, each with its forge page where one helps. */
function Guide({ host, testId }: { readonly host: WorkerHost; readonly testId: string }) {
  const links = forgeLinks(host.kind, host.base_url);
  const needs = useWorkerNeeds(host);
  const { open, failed } = useOpen();
  return (
    <section className="worker-guide" data-testid={`${testId}-guide`}>
      <p className="worker-guide__title">{t("workerAccount.guideTitle")}</p>
      <ol className="worker-guide__steps">
        {guideSteps(host.kind).map((step) => (
          <li
            key={step.id}
            className="worker-guide__step"
            data-testid={`${testId}-guide-${step.id}`}
          >
            <span>{t(step.text)}</span>
            {step.link !== null && (
              <Button
                variant="secondary"
                className="worker-guide__open"
                onClick={() => {
                  open(step.link === "signUp" ? links.signUp : links.tokens);
                }}
                data-testid={`${testId}-open-${step.link}`}
              >
                {t(
                  step.link === "signUp" ? "workerAccount.openSignUp" : "workerAccount.openTokens",
                )}
                <Icon name="external" />
              </Button>
            )}
            {step.id === "token" && (
              <RightsBlock
                kind={host.kind}
                load={needs}
                title={t("workerAccount.rightsTitle")}
                testId={`${testId}-rights`}
              />
            )}
          </li>
        ))}
      </ol>
      {failed && (
        <ErrorBar message={t("workerAccount.openFailed")} testId={`${testId}-open-error`} />
      )}
    </section>
  );
}

type PlanLoad =
  | { readonly state: "loading" | "failed" | "none" }
  | { readonly state: "ready"; readonly plan: CreatePlan };

/** The automatic setup's plan for a host where the own account still acts; read on mount, so a
 * renewed token is checked again when the panel comes back. */
function useCreatePlan(host: WorkerHost): { load: PlanLoad; retry: () => void } {
  const wanted = host.personal && canCreateOn(host.kind);
  // Tagged with its host, so a panel reused for another host reads as loading until its answer.
  const [answer, setAnswer] = useState<{ host: string; load: PlanLoad } | null>(null);
  const ticket = useRef(0);
  const fetchPlan = useCallback(() => {
    const mine = ++ticket.current;
    const name = host.host;
    workerCreatePlan(name).then(
      (plan) => {
        if (mine === ticket.current) setAnswer({ host: name, load: { state: "ready", plan } });
      },
      () => {
        if (mine === ticket.current) setAnswer({ host: name, load: { state: "failed" } });
      },
    );
  }, [host.host]);
  useEffect(() => {
    if (!wanted) return undefined;
    fetchPlan();
    const current = ticket;
    return () => {
      current.current++;
    };
  }, [fetchPlan, wanted]);
  const retry = useCallback(() => {
    setAnswer(null);
    fetchPlan();
  }, [fetchPlan]);
  const load: PlanLoad = !wanted
    ? { state: "none" }
    : answer?.host === host.host
      ? answer.load
      : { state: "loading" };
  return { load, retry };
}

/** A collapsed disclosure: the summary is a real button for keyboard and screen readers. */
function More({
  title,
  testId,
  children,
}: {
  readonly title: string;
  readonly testId: string;
  readonly children: ReactNode;
}) {
  return (
    <details className="worker-more" data-testid={testId}>
      <summary className="worker-more__summary" data-testid={`${testId}-toggle`}>
        {title}
      </summary>
      <div className="worker-more__body">{children}</div>
    </details>
  );
}

/**
 * A note when this computer's git credential store holds another login for the host than its
 * orchestrator account: the sessions Gitoodo starts push as the orchestrator account anyway.
 */
function StoredGitLogin({ host, testId }: { readonly host: WorkerHost; readonly testId: string }) {
  // The answer belongs to the host and acting account it was asked for; a stale one never shows.
  const key = `${host.host}\n${host.acting.id}`;
  const [found, setFound] = useState<{ readonly key: string; readonly login: string | null }>();
  useEffect(() => {
    let current = true;
    storedGitLogin(host.host).then(
      (login) => {
        if (current) setFound({ key, login });
      },
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [host.host, key]);
  const other = found?.key === key ? found.login : null;
  if (other === null) return null;
  return (
    <p className="wizard-hint" data-testid={testId}>
      {t("workerAccount.storedGitLogin", {
        host: hostLabel(host.base_url),
        other,
        login: host.acting.login,
      })}
    </p>
  );
}

/**
 * How the worker account comes about on one forge host. While the own account acts: the
 * automatic card where Gitoodo can create it (the guide behind "Lieber selbst anlegen"), else
 * the reason and the guide. Once a worker account acts: its check, another account or back to
 * the own one. `onSetup` reports the host's state for the step header.
 */
export function WorkerHostPanel({
  host,
  titled,
  showActing = true,
  onChanged,
  onConnect,
  onRenew,
  onSetup,
  testId,
}: {
  readonly host: WorkerHost;
  /** Several hosts: each panel names its host. */
  readonly titled: boolean;
  /** Off where the surrounding row already names the acting account. */
  readonly showActing?: boolean;
  readonly onChanged: (overview: WorkerOverview) => void;
  /** Opens the token wizard for a new worker account on this host. */
  readonly onConnect: (host: WorkerHost) => void;
  /** Opens the renew wizard for the own account `account` (admin scope missing). */
  readonly onRenew?: ((account: string) => void) | undefined;
  readonly onSetup?: ((host: string, setup: HostSetup) => void) | undefined;
  readonly testId: string;
}) {
  const [busy, setBusy] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const [manual, setManual] = useState(false);
  const [created, setCreated] = useState(false);
  const plan = useCreatePlan(host);
  const bots = separateCandidates(host);
  const name = hostLabel(host.base_url);
  const ready = plan.load.state === "ready" ? plan.load.plan : null;
  const mode = setupMode(ready);
  const setup: HostSetup = !host.personal
    ? "ready"
    : plan.load.state === "loading"
      ? "checking"
      : mode;
  useEffect(() => {
    onSetup?.(host.host, setup);
  }, [onSetup, host.host, setup]);
  const save = (account: string | null) => {
    setBusy(true);
    setSaveFailed(false);
    setWorkerAccount(host.host, account)
      .then(onChanged, () => {
        setSaveFailed(true);
      })
      .finally(() => {
        setBusy(false);
      });
  };
  const guideId = `${testId}-manual`;
  const why =
    host.kind === "github"
      ? "workerAccount.whyGithub"
      : guideReason(ready, plan.load.state === "failed");
  const picker = bots.length > 0 && (
    <div className="wizard-field">
      <label className="wizard-label" htmlFor={`${testId}-pick`}>
        {t("workerAccount.pickLabel")}
      </label>
      <select
        id={`${testId}-pick`}
        className="input"
        disabled={busy}
        value={host.personal ? "" : host.acting.id}
        onChange={(e) => {
          if (e.target.value !== "") save(e.target.value);
        }}
        data-testid={`${testId}-pick`}
      >
        {host.personal && <option value="">–</option>}
        {bots.map((b) => (
          <option key={b.id} value={b.id}>
            {`${b.label} (@${b.login})`}
          </option>
        ))}
      </select>
    </div>
  );
  const connect = (
    <Button
      variant="secondary"
      busy={busy}
      onClick={() => {
        onConnect(host);
      }}
      data-testid={`${testId}-connect`}
    >
      {t(bots.length > 0 ? "workerAccount.connectAnother" : "workerAccount.connect")}
    </Button>
  );
  return (
    <section className="worker-host" aria-label={name} data-testid={testId}>
      {titled && <p className="worker-host__title">{name}</p>}
      {showActing && !host.personal && (
        <p className="worker-host__acting" data-testid={`${testId}-acting`}>
          {t("workerAccount.actingWorker", { login: host.acting.login })}
        </p>
      )}
      {saveFailed && (
        <ErrorBar message={t("workerAccount.saveFailed")} testId={`${testId}-save-error`} />
      )}

      {!host.personal && (
        <>
          {bots.length > 1 && picker}
          <WorkerCheckView host={host} account={host.acting.id} testId={`${testId}-check`} />
          <StoredGitLogin host={host} testId={`${testId}-stored-login`} />
          <div className="wizard-actions wizard-actions--start">
            {connect}
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                save(null);
              }}
              data-testid={`${testId}-use-own`}
            >
              {t("workerAccount.useOwn")}
            </Button>
          </div>
        </>
      )}

      {host.personal && plan.load.state === "loading" && (
        <p className="wizard-hint" role="status" data-testid={`${testId}-create-loading`}>
          {t("workerAccount.createChecking")}
        </p>
      )}

      {host.personal && ready !== null && mode !== "guide" && (
        <>
          <CreateWorker
            host={host}
            plan={ready}
            elevate={mode === "elevate"}
            onChanged={onChanged}
            onRenew={
              onRenew === undefined
                ? undefined
                : () => {
                    onRenew(ready.admin_id);
                  }
            }
            onDone={() => {
              setCreated(true);
              setManual(false);
            }}
            testId={`${testId}-create`}
          />
          {!created && (
            <button
              type="button"
              className="worker-link"
              aria-expanded={manual}
              aria-controls={guideId}
              onClick={() => {
                setManual((open) => !open);
              }}
              data-testid={`${testId}-manual-toggle`}
            >
              {t(manual ? "workerAccount.manualHide" : "workerAccount.manualShow")}
            </button>
          )}
        </>
      )}

      {host.personal && plan.load.state !== "loading" && mode === "guide" && why !== null && (
        <div className="worker-host__why" data-testid={`${testId}-why`}>
          <p className="worker-host__note">
            {t(why, { admin: ready?.admin ?? host.acting.login })}
          </p>
          {plan.load.state === "failed" && (
            <Button variant="secondary" onClick={plan.retry} data-testid={`${testId}-plan-retry`}>
              <Icon name="sync" />
              {t("workerAccount.retry")}
            </Button>
          )}
        </div>
      )}

      {host.personal && plan.load.state !== "loading" && (mode === "guide" || manual) && (
        <div className="worker-host__manual" id={guideId} data-testid={guideId}>
          <Guide host={host} testId={testId} />
          {picker}
          <div className="wizard-actions wizard-actions--start">{connect}</div>
        </div>
      )}

      {host.personal && (
        <>
          <More title={t("workerAccount.reasonsTitle")} testId={`${testId}-reasons`}>
            <ul className="worker-reasons__list">
              <li>{t("workerAccount.reasonHistory")}</li>
              <li>{t("workerAccount.reasonRights")}</li>
              <li>{t("workerAccount.reasonRevoke")}</li>
              <li>{t("workerAccount.reasonNotify")}</li>
              <li>{t("workerAccount.reasonReview")}</li>
            </ul>
          </More>
          <More title={t("workerAccount.ownTitle")} testId={`${testId}-own`}>
            <p className="worker-more__text" data-testid={`${testId}-own-note`}>
              {t("workerAccount.ownNote")}
            </p>
          </More>
        </>
      )}
    </section>
  );
}
