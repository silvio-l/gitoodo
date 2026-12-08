// "CI runner" in a machine's card: off until the user sets it up. "Set up as CI runner…" asks
// for the repository, then shows the full preview (program, source, checksum, folder, service,
// account, where it registers with which labels, the warning and how to remove it); only an
// explicit confirmation installs. Once set up: what it is, its state, and "Remove".

import { useEffect, useId, useState } from "react";
import { t } from "../../i18n";
import { forgeCandidates, listRepos } from "../../core/api";
import type { AccountConfig } from "../../core/types";
import {
  hostCiRunnerInstall,
  hostCiRunnerPlan,
  hostCiRunnerRemove,
  hostCiRunnerStatus,
  hostErrorReason,
  type CiRunnerConfig,
  type CiRunnerPlan,
  type CiRunnerStatus,
  type HostEntry,
} from "../../core/hostsApi";
import { Button } from "../../ui/Button";
import {
  failureText,
  runnerOwnerOptions,
  previewRows,
  programName,
  scopeName,
  scopeOf,
  statusText,
} from "./hostCiRunnerModel";

type Phase =
  | { readonly kind: "idle" }
  | { readonly kind: "form" }
  | { readonly kind: "planning" }
  | { readonly kind: "preview"; readonly plan: CiRunnerPlan }
  | { readonly kind: "installing"; readonly plan: CiRunnerPlan }
  | { readonly kind: "confirmRemove" }
  | { readonly kind: "removing" }
  | { readonly kind: "checking" };

interface Failure {
  readonly text: string;
  /** The core's own explanation (names the fix), shown below the translated text. */
  readonly detail: string;
}

function failureOf(err: unknown, name: string): Failure {
  const detail =
    typeof err === "object" &&
    err !== null &&
    typeof (err as { message?: unknown }).message === "string"
      ? (err as { message: string }).message
      : "";
  return { text: failureText(hostErrorReason(err), name), detail };
}

/** The preview the user confirms (exported for tests). */
export function CiRunnerPreview({
  testId,
  plan,
}: {
  readonly testId: string;
  readonly plan: CiRunnerPlan;
}) {
  return (
    <div className="host-ci-runner__preview" data-testid={`${testId}-preview`}>
      <p className="host-ci-runner__title">{t("ciRunner.previewTitle", { name: plan.host })}</p>
      <dl className="automation-meta">
        {previewRows(plan).map(([key, label, value]) => (
          <div className="automation-meta__item" key={key} data-testid={`${testId}-row-${key}`}>
            <dt>{label}</dt>
            <dd className="host-ci-runner__value">{value}</dd>
          </div>
        ))}
      </dl>
      <div className="host-ci-runner__warning" role="note" data-testid={`${testId}-warning`}>
        <p className="host-ci-runner__title">{t("ciRunner.warningTitle")}</p>
        <p>{t("ciRunner.warning", { name: plan.host, user: plan.user })}</p>
      </div>
      <p className="settings-switch__hint" data-testid={`${testId}-remove-how`}>
        {t("ciRunner.removeHow", { dir: plan.install_dir })}
      </p>
      {plan.existing !== null && (
        <p className="settings-switch__hint" data-testid={`${testId}-existing`}>
          {t("ciRunner.existing", {
            program: plan.program,
            version: plan.existing.version,
            scope: scopeName(plan.existing.scope),
          })}
        </p>
      )}
    </div>
  );
}

function Active({
  testId,
  config,
  status,
}: {
  readonly testId: string;
  readonly config: CiRunnerConfig;
  readonly status: CiRunnerStatus | null;
}) {
  const program = status?.program ?? programName(config.runner);
  return (
    <div className="host-ci-runner__active" data-testid={`${testId}-active`}>
      <span>
        {t("ciRunner.active", {
          program,
          version: config.version,
          scope: scopeName(config.scope),
        })}
      </span>
      <span className="settings-switch__hint">
        {t("ciRunner.activeLabels", { labels: config.labels.join(", ") })}
      </span>
      {status !== null && (
        <span className="settings-switch__hint" data-testid={`${testId}-status`}>
          {statusText(status)}
          {status.linger === false && ` ${t("ciRunner.lingerOffNote")}`}
        </span>
      )}
    </div>
  );
}

export function HostCiRunner({
  testId,
  host,
  accounts,
  disabled,
  onChanged,
}: {
  readonly testId: string;
  readonly host: HostEntry;
  readonly accounts: readonly AccountConfig[];
  /** Another action runs on the machine. */
  readonly disabled: boolean;
  /** Installed or removed: the list is read again. */
  readonly onChanged: () => void;
}) {
  const { name } = host;
  const config = host.ci_runner ?? null;
  const [phase, setPhase] = useState<Phase>({ kind: "idle" });
  const [failure, setFailure] = useState<Failure | null>(null);
  const [account, setAccount] = useState(accounts[0]?.id ?? "");
  const [target, setTarget] = useState("");
  const [wholeOwner, setWholeOwner] = useState(false);
  const [understood, setUnderstood] = useState(false);
  const [options, setOptions] = useState<readonly { value: string; label: string }[] | null>(null);
  const [listFailed, setListFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [status, setStatus] = useState<CiRunnerStatus | null>(null);
  const formId = useId();

  const selectedAccount = accounts.find((item) => item.id === account) ?? accounts[0];
  const accountId = selectedAccount?.id;
  const forgeKind = selectedAccount?.kind;
  const formOpen = phase.kind === "form" || phase.kind === "planning";

  useEffect(() => {
    if (!formOpen || !accountId || !forgeKind) return;
    let live = true;
    const request = wholeOwner
      ? forgeCandidates(accountId, null, "owners").then((result) =>
          runnerOwnerOptions(result, forgeKind),
        )
      : listRepos(accountId).then((repos) => repos.map((value) => ({ value, label: value })));
    request.then(
      (items) => {
        if (live) setOptions(items);
      },
      () => {
        if (live) setListFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [formOpen, accountId, forgeKind, wholeOwner, attempt]);

  const resetChoices = () => {
    setTarget("");
    setOptions(null);
    setListFailed(false);
    setFailure(null);
  };
  const canPlan = Boolean(accountId && options?.some((item) => item.value === target));

  const fail = (err: unknown, back: Phase) => {
    setFailure(failureOf(err, name));
    setPhase(back);
  };

  const showPlan = () => {
    if (!canPlan || !accountId || disabled) return;
    setFailure(null);
    setPhase({ kind: "planning" });
    hostCiRunnerPlan(name, accountId, scopeOf(target, wholeOwner)).then(
      (plan) => {
        setUnderstood(false);
        setPhase({ kind: "preview", plan });
      },
      (err: unknown) => {
        fail(err, { kind: "form" });
      },
    );
  };

  const install = (plan: CiRunnerPlan) => {
    setFailure(null);
    setPhase({ kind: "installing", plan });
    hostCiRunnerInstall(name, plan.account, plan.scope, plan.sha256).then(
      () => {
        setPhase({ kind: "idle" });
        setStatus(null);
        onChanged();
      },
      (err: unknown) => {
        fail(err, { kind: "preview", plan });
      },
    );
  };

  const check = () => {
    setFailure(null);
    setPhase({ kind: "checking" });
    hostCiRunnerStatus(name).then(
      (found) => {
        setStatus(found);
        setPhase({ kind: "idle" });
      },
      (err: unknown) => {
        fail(err, { kind: "idle" });
      },
    );
  };

  const remove = () => {
    setFailure(null);
    setPhase({ kind: "removing" });
    hostCiRunnerRemove(name).then(
      () => {
        setStatus(null);
        setPhase({ kind: "idle" });
        onChanged();
      },
      (err: unknown) => {
        fail(err, { kind: "idle" });
      },
    );
  };

  const cancel = () => {
    setFailure(null);
    setPhase({ kind: "idle" });
  };

  const busy =
    disabled ||
    phase.kind === "planning" ||
    phase.kind === "installing" ||
    phase.kind === "removing" ||
    phase.kind === "checking";

  return (
    <section
      className="host-agents host-ci-runner"
      aria-label={t("ciRunner.title")}
      aria-busy={busy}
      data-testid={testId}
    >
      <div className="host-agents__head">
        <span className="host-ci-runner__title">{t("ciRunner.title")}</span>
        {config === null && phase.kind === "idle" && (
          <Button
            variant="secondary"
            aria-disabled={disabled}
            onClick={() => {
              if (disabled) return;
              resetChoices();
              setPhase({ kind: "form" });
            }}
            data-testid={`${testId}-setup`}
          >
            {t("ciRunner.setUp")}
          </Button>
        )}
      </div>
      {config === null && phase.kind === "idle" && (
        <p className="settings-switch__hint" data-testid={`${testId}-off`}>
          {t("ciRunner.hintOff")}
        </p>
      )}

      {(phase.kind === "form" || phase.kind === "planning") &&
        (accounts.length === 0 ? (
          <p className="settings-switch__hint" data-testid={`${testId}-no-accounts`}>
            {t("ciRunner.noAccounts")}
          </p>
        ) : (
          <form
            className="host-ci-runner__form"
            onSubmit={(event) => {
              event.preventDefault();
              if (phase.kind === "form") showPlan();
            }}
            data-testid={`${testId}-form`}
          >
            {accounts.length > 1 && (
              <label className="host-ci-runner__field">
                <span>{t("ciRunner.account")}</span>
                <select
                  className="input"
                  value={accountId}
                  disabled={busy}
                  onChange={(event) => {
                    resetChoices();
                    setAccount(event.target.value);
                  }}
                  data-testid={`${testId}-account`}
                >
                  {accounts.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.label}
                    </option>
                  ))}
                </select>
              </label>
            )}
            <fieldset className="host-ci-runner__scope">
              <label>
                <input
                  type="radio"
                  name={`${formId}-scope`}
                  checked={!wholeOwner}
                  disabled={busy}
                  onChange={() => {
                    resetChoices();
                    setWholeOwner(false);
                  }}
                  data-testid={`${testId}-scope-repo`}
                />
                {t("ciRunner.scopeRepo")}
              </label>
              <label>
                <input
                  type="radio"
                  name={`${formId}-scope`}
                  checked={wholeOwner}
                  disabled={busy}
                  onChange={() => {
                    resetChoices();
                    setWholeOwner(true);
                  }}
                  data-testid={`${testId}-scope-owner`}
                />
                {t("ciRunner.scopeOwner")}
              </label>
            </fieldset>
            <label className="host-ci-runner__field">
              <span>{t(wholeOwner ? "ciRunner.owner" : "ciRunner.repo")}</span>
              <select
                className="input"
                value={target}
                disabled={busy || !options?.length}
                onChange={(event) => {
                  setTarget(event.target.value);
                  setFailure(null);
                }}
                data-testid={`${testId}-${wholeOwner ? "owner" : "repo"}`}
              >
                <option value="">
                  {listFailed
                    ? t("ciRunner.listFailed")
                    : options === null
                      ? t("picker.loading")
                      : options.length === 0
                        ? t("picker.none")
                        : t(wholeOwner ? "ciRunner.chooseOwner" : "setup.repoPickNone")}
                </option>
                {options?.map(({ value, label }) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </select>
            </label>
            {listFailed && (
              <Button
                data-testid={`${testId}-retry`}
                variant="secondary"
                onClick={() => {
                  resetChoices();
                  setAttempt((previous) => previous + 1);
                }}
              >
                {t("setup.retry")}
              </Button>
            )}
            <div className="wizard-actions">
              <Button
                variant="primary"
                type="submit"
                disabled={!canPlan}
                aria-disabled={busy || !canPlan}
                data-testid={`${testId}-plan`}
              >
                {t("ciRunner.showPlan")}
              </Button>
              <Button variant="secondary" onClick={cancel} data-testid={`${testId}-cancel`}>
                {t("ciRunner.cancel")}
              </Button>
            </div>
            {phase.kind === "planning" && (
              <p className="settings-switch__hint" role="status">
                {t("ciRunner.planning", { name })}
              </p>
            )}
          </form>
        ))}

      {(phase.kind === "preview" || phase.kind === "installing") && (
        <>
          <CiRunnerPreview testId={testId} plan={phase.plan} />
          <label className="host-ci-runner__confirm">
            <input
              type="checkbox"
              checked={understood}
              disabled={phase.kind === "installing"}
              onChange={(event) => {
                setUnderstood(event.target.checked);
              }}
              data-testid={`${testId}-understand`}
            />
            {t("ciRunner.understand", { name })}
          </label>
          <div className="wizard-actions">
            <Button
              variant="primary"
              aria-disabled={!understood || busy}
              onClick={() => {
                if (understood && !busy) install(phase.plan);
              }}
              data-testid={`${testId}-install`}
            >
              {t("ciRunner.install")}
            </Button>
            <Button
              variant="secondary"
              aria-disabled={phase.kind === "installing"}
              onClick={() => {
                if (phase.kind !== "installing") cancel();
              }}
              data-testid={`${testId}-cancel`}
            >
              {t("ciRunner.cancel")}
            </Button>
          </div>
          {phase.kind === "installing" && (
            <p className="settings-switch__hint" role="status">
              {t("ciRunner.installing", { name })}
            </p>
          )}
        </>
      )}

      {config !== null && (
        <>
          <Active testId={testId} config={config} status={status} />
          {phase.kind === "confirmRemove" || phase.kind === "removing" ? (
            <div className="host-ci-runner__remove" data-testid={`${testId}-remove-confirm`}>
              <p className="settings-switch__hint">{t("ciRunner.removeConfirm", { name })}</p>
              <div className="wizard-actions">
                <Button
                  variant="secondary"
                  aria-disabled={busy}
                  onClick={() => {
                    if (!busy) remove();
                  }}
                  data-testid={`${testId}-remove-now`}
                >
                  {t(phase.kind === "removing" ? "ciRunner.removing" : "ciRunner.removeNow")}
                </Button>
                <Button
                  variant="secondary"
                  aria-disabled={phase.kind === "removing"}
                  onClick={() => {
                    if (phase.kind !== "removing") cancel();
                  }}
                  data-testid={`${testId}-remove-cancel`}
                >
                  {t("ciRunner.cancel")}
                </Button>
              </div>
            </div>
          ) : (
            <div className="wizard-actions">
              <Button
                variant="secondary"
                aria-disabled={busy}
                onClick={() => {
                  if (!busy) check();
                }}
                data-testid={`${testId}-check`}
              >
                {t(phase.kind === "checking" ? "ciRunner.checking" : "ciRunner.checkStatus")}
              </Button>
              <Button
                variant="secondary"
                aria-disabled={busy}
                onClick={() => {
                  if (!busy) setPhase({ kind: "confirmRemove" });
                }}
                data-testid={`${testId}-remove`}
              >
                {t("ciRunner.remove")}
              </Button>
            </div>
          )}
        </>
      )}

      {failure !== null && (
        <div className="host-ci-runner__failure" role="alert" data-testid={`${testId}-failure`}>
          <p>{failure.text}</p>
          {failure.detail !== "" && <p className="settings-switch__hint">{failure.detail}</p>}
        </div>
      )}
    </section>
  );
}
