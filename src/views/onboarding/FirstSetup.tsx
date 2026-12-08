// Onboarding step "What happens next" (#337 first run): after the setup a beginner sees what the
// orchestrator does now, the live state (workers ready on this machine, released issues), and
// one way to the first job: release a suggested issue, or create a small test job in a repo.
// With no repo switched on it says so and offers to switch one on.

import { useEffect, useId, useState, type ReactNode } from "react";
import {
  adoptRepo,
  changeIssueLabels,
  createIssue,
  dispatcherStatus,
  orchestratorReadModel,
  setupStatus,
  type CreatedIssue,
} from "../../core/api";
import { hostsList, localHostAliasAdd } from "../../core/hostsApi";
import type { DispatcherStatusReply, ReadModel } from "../../core/types";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { openUrl } from "../../core/api";
import { activeRepos, firstState, suggestIssue, type FirstState } from "./firstRun";

const ID = "onboarding-first";
/** The dispatcher picks up work every few seconds; the step follows it live. */
const POLL_MS = 5_000;

type Action = "idle" | "busy" | { readonly done: string } | "failed";

/** Live state and actions of the step; the caller renders the frame. */
export function useFirstSetup(): { readonly fields: ReactNode; readonly readyLabel: string } {
  const [status, setStatus] = useState<DispatcherStatusReply | null>(null);
  const [model, setModel] = useState<ReadModel | null>(null);
  const [host, setHost] = useState<string | null>(null);
  const [readyLabel, setReadyLabel] = useState("ready");
  const [round, setRound] = useState(0);
  const [action, setAction] = useState<Action>("idle");
  const [created, setCreated] = useState<CreatedIssue | null>(null);
  // Form (repository + title) the last test issue was created for: the same form creates no second one.
  const [createdFor, setCreatedFor] = useState("");
  const [testRepo, setTestRepo] = useState("");
  const [testTitle, setTestTitle] = useState(() => t("onboarding.firstTestDefault"));
  const [switchRepo, setSwitchRepo] = useState("");
  const repoId = useId();
  const titleId = useId();
  const switchId = useId();

  useEffect(() => {
    let live = true;
    hostsList().then(
      (reply) => {
        if (live) setHost(reply.local.name);
      },
      () => undefined,
    );
    setupStatus().then(
      (s) => {
        if (live && s.ready_label !== "") setReadyLabel(s.ready_label);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  useEffect(() => {
    let live = true;
    const read = () => {
      dispatcherStatus().then(
        (reply) => {
          if (live) setStatus(reply);
        },
        () => undefined,
      );
      orchestratorReadModel().then(
        (next) => {
          if (live) setModel(next);
        },
        () => undefined,
      );
    };
    read();
    const timer = setInterval(read, POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [round]);

  const state: FirstState = firstState(status, model);
  const active = activeRepos(model);
  const others = (model?.repos ?? []).filter((r) => r.state !== "active");
  const suggestion = suggestIssue(model);
  const busy = action === "busy";
  const chosenTest = testRepo !== "" ? testRepo : active[0] ? key(active[0]) : "";
  const chosenSwitch = switchRepo !== "" ? switchRepo : others[0] ? key(others[0]) : "";
  const unknown = Object.entries(status?.status?.unknown_hosts ?? {}).filter(([, n]) => n > 0);

  const run = (work: () => Promise<string>) => {
    setAction("busy");
    work().then(
      (done) => {
        setAction({ done });
        setRound((r) => r + 1);
      },
      () => {
        setAction("failed");
      },
    );
  };

  const release = () => {
    if (suggestion === null) return;
    const { account, repo, issue } = suggestion;
    run(() =>
      changeIssueLabels(
        { account, repo, number: issue.number, kind: "issue" },
        { add: [readyLabel], remove: [] },
      ).then(() => t("onboarding.firstReleased", { number: issue.number })),
    );
  };

  const createTest = () => {
    const [account, repo] = split(chosenTest);
    const title = testTitle.trim();
    const form = `${chosenTest}\n${title}`;
    if (account === "" || title === "" || form === createdFor) return;
    run(() =>
      createIssue(account, repo, title, t("onboarding.firstTestBody"), true).then((issue) => {
        setCreated(issue);
        setCreatedFor(form);
        return t("onboarding.firstTestCreated", { number: issue.number });
      }),
    );
  };

  const switchOn = () => {
    const [account, repo] = split(chosenSwitch);
    if (account === "") return;
    // Adopting stores `adopted_at`; open contributions are never trusted on their own
    // (backlog "ask": the intake asks for approval, answered in bulk).
    run(() =>
      adoptRepo(account, repo, "active", "ask").then(() => t("onboarding.firstSwitched", { repo })),
    );
  };

  const alias = (name: string) => {
    run(() => localHostAliasAdd(name).then(() => t("onboarding.workersAliased", { host: name })));
  };

  const fields = (
    <div className="onboarding__first" data-testid={ID}>
      <ul className="onboarding__first-state" data-testid={`${ID}-state`} aria-live="polite">
        {state.kind === "offline" && (
          <li data-testid={`${ID}-offline`}>{t("onboarding.firstOffline")}</li>
        )}
        {state.kind !== "offline" && host !== null && (
          <li data-testid={`${ID}-workers`}>
            {state.kind === "working"
              ? t("onboarding.firstWorking", { running: state.running, max: state.max, host })
              : tp("onboarding.firstWorkers", state.free, { host })}
          </li>
        )}
        {state.kind === "waiting" && (
          <li data-testid={`${ID}-waiting`}>
            {t("onboarding.firstWaiting", { count: state.ready })}{" "}
            <span className="settings-switch__hint">
              {t("onboarding.firstRepos", { count: state.repos })}
            </span>
          </li>
        )}
        {state.kind === "working" && state.queued > 0 && (
          <li data-testid={`${ID}-queued`}>
            {t("onboarding.firstQueued", { count: state.queued })}
          </li>
        )}
        {state.kind === "no_repo" && (
          <li data-testid={`${ID}-no-repo`}>{t("onboarding.firstNoRepo")}</li>
        )}
      </ul>

      {state.kind === "no_repo" && others.length > 0 && (
        <section className="onboarding__first-card" data-testid={`${ID}-switch`}>
          <label className="wizard-label" htmlFor={switchId}>
            {t("onboarding.firstSwitchLabel")}
          </label>
          <div className="onboarding__first-row">
            <select
              id={switchId}
              className="input"
              value={chosenSwitch}
              disabled={busy}
              onChange={(e) => {
                setSwitchRepo(e.target.value);
              }}
              data-testid={`${ID}-switch-repo`}
            >
              {others.map((r) => (
                <option key={key(r)} value={key(r)}>
                  {r.full_name}
                </option>
              ))}
            </select>
            <Button
              variant="primary"
              busy={busy}
              onClick={switchOn}
              data-testid={`${ID}-switch-on`}
            >
              {t("onboarding.firstSwitchOn")}
            </Button>
          </div>
        </section>
      )}

      {unknown.map(([name, count]) => (
        <section key={name} className="onboarding__first-card" data-testid={`${ID}-host-${name}`}>
          <p className="settings-page__hint">
            {tp("onboarding.firstHostWait", count, { host: name })}
          </p>
          <Button
            variant="secondary"
            busy={busy}
            onClick={() => {
              alias(name);
            }}
            data-testid={`${ID}-host-${name}-alias`}
          >
            {t("health.hostWaitName", { host: name })}
          </Button>
        </section>
      ))}

      {active.length > 0 && (
        <section className="onboarding__first-card" data-testid={`${ID}-release`}>
          <h3 className="onboarding__workers-title">{t("onboarding.firstReleaseTitle")}</h3>
          {suggestion === null ? (
            <p className="settings-page__hint" data-testid={`${ID}-release-none`}>
              {t("onboarding.firstReleaseNone", { label: readyLabel })}
            </p>
          ) : (
            <div className="onboarding__first-row">
              <p className="onboarding__first-issue" data-testid={`${ID}-release-issue`}>
                <span className="onboarding__first-issue-title" title={suggestion.issue.title}>
                  {suggestion.issue.title}
                </span>
                <span className="settings-switch__hint">
                  {suggestion.repo}#{suggestion.issue.number}
                </span>
              </p>
              <Button
                variant="primary"
                busy={busy}
                onClick={release}
                data-testid={`${ID}-release-go`}
              >
                {t("onboarding.firstRelease")}
              </Button>
            </div>
          )}
        </section>
      )}

      {active.length > 0 && (
        <section className="onboarding__first-card" data-testid={`${ID}-test`}>
          <h3 className="onboarding__workers-title">{t("onboarding.firstTestTitle")}</h3>
          <div className="onboarding__first-form">
            <label className="wizard-label" htmlFor={repoId}>
              {t("onboarding.firstTestRepo")}
            </label>
            <select
              id={repoId}
              className="input"
              value={chosenTest}
              disabled={busy}
              onChange={(e) => {
                setTestRepo(e.target.value);
              }}
              data-testid={`${ID}-test-repo`}
            >
              {active.map((r) => (
                <option key={key(r)} value={key(r)}>
                  {r.full_name}
                </option>
              ))}
            </select>
            <label className="wizard-label" htmlFor={titleId}>
              {t("onboarding.firstTestName")}
            </label>
            <input
              id={titleId}
              className="input"
              value={testTitle}
              disabled={busy}
              onChange={(e) => {
                setTestTitle(e.target.value);
              }}
              data-testid={`${ID}-test-title`}
            />
          </div>
          <p className="settings-switch__hint">
            {t("onboarding.firstTestHint", { label: readyLabel })}
          </p>
          <Button
            variant="secondary"
            disabled={
              busy || testTitle.trim() === "" || `${chosenTest}\n${testTitle.trim()}` === createdFor
            }
            onClick={createTest}
            data-testid={`${ID}-test-create`}
          >
            {t("onboarding.firstTestCreate")}
          </Button>
        </section>
      )}

      {typeof action === "object" && (
        <p className="onboarding__ok" role="status" data-testid={`${ID}-done`}>
          {action.done}
          {created !== null && (
            <>
              {" "}
              <button
                type="button"
                className="link-button"
                onClick={() => {
                  void openUrl(created.html_url);
                }}
                data-testid={`${ID}-open`}
              >
                {t("onboarding.firstOpen")}
              </button>
            </>
          )}
        </p>
      )}
      {action === "failed" && (
        <ErrorBar message={t("onboarding.firstFailed")} testId={`${ID}-error`} />
      )}

      <p className="settings-page__hint" data-testid={`${ID}-watch`}>
        {t("onboarding.firstWatch")}
      </p>
    </div>
  );
  return { fields, readyLabel };
}

function key(repo: { readonly account_id: string; readonly full_name: string }): string {
  return `${repo.account_id}\u0000${repo.full_name}`;
}

function split(value: string): [string, string] {
  const at = value.indexOf("\u0000");
  return at < 0 ? ["", ""] : [value.slice(0, at), value.slice(at + 1)];
}
