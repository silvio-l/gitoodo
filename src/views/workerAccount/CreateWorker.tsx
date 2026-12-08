// Automatic worker account (#764): where the user's own account is a site administrator
// (Forgejo/Gitea, self-managed GitLab) Gitoodo creates the worker account itself. The card opens
// with the login and e-mail filled in; the summary reads only; after it is confirmed one run
// takes the steps one by one with their state, and a failed run is taken up again at the failed
// step (each is idempotent). The generated password and the token stay in Rust; this view only
// sees logins, repos and outcomes.
//
// An administrator whose stored token lacks the admin scope lends admin rights once for the run
// (`elevate`): with the own Forgejo/Gitea password (and one-time code, when the forge asks), from
// which Rust issues a short-lived admin token and deletes it right after; or with a pasted admin
// token; or the stored token is renewed with the admin scope. Password, code and pasted token
// live only in their (password) fields and are cleared after the run.

import { useEffect, useId, useRef, useState, type Ref } from "react";
import { openUrl } from "../../core/api";
import {
  workerCreateReview,
  workerCreateRun,
  type CreatePlan,
  type CreateReview,
  type Elevation,
  type WorkerHost,
  type WorkerOverview,
} from "../../core/workerApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { hostLabel } from "../settings/wizard";
import {
  CREATE_STEPS,
  STATE_TEXT,
  STEP_TEXT,
  elevationField,
  elevationWays,
  initialRun,
  inputProblem,
  leftoverText,
  leftovers,
  nextStep,
  setupErrorText,
  withEvent,
  type RunState,
} from "./createModel";
import { forgeLinks } from "./model";

type Phase =
  | {
      readonly at: "form";
      readonly problem: "login" | "email" | "taken" | null;
      /** The review failed (forge unreachable …); nothing was written. */
      readonly error?: string;
    }
  | { readonly at: "reviewing" }
  | { readonly at: "summary"; readonly review: CreateReview }
  | { readonly at: "running" }
  | { readonly at: "stopped"; readonly error: string | null }
  | { readonly at: "done" };

/** A refused elevation: its text and the field it belongs to. */
interface ElevationProblem {
  readonly field: "password" | "otp" | "token";
  readonly text: string;
}

function Summary({
  plan,
  login,
  email,
  review,
  testId,
  titleRef,
}: {
  readonly plan: CreatePlan;
  readonly login: string;
  readonly email: string;
  readonly review: CreateReview;
  readonly testId: string;
  readonly titleRef: Ref<HTMLParagraphElement>;
}) {
  return (
    <section className="worker-create__summary" data-testid={`${testId}-summary`}>
      <p className="worker-guide__title" ref={titleRef} tabIndex={-1}>
        {t("workerAccount.createSummaryTitle")}
      </p>
      <ul className="worker-reasons__list">
        <li data-testid={`${testId}-sum-user`}>
          {review.login === "ours"
            ? t("workerAccount.createSumResume", { login })
            : t("workerAccount.createSumUser", { login, email })}
        </li>
        <li data-testid={`${testId}-sum-access`}>
          {plan.repos.length === 0 ? (
            t("workerAccount.createSumNoRepos")
          ) : (
            <>
              {t(
                plan.kind === "gitlab"
                  ? "workerAccount.createSumAccessGitlab"
                  : "workerAccount.createSumAccess",
                { count: String(plan.repos.length) },
              )}
              <span className="worker-create__repos">{plan.repos.join(", ")}</span>
            </>
          )}
        </li>
        {plan.kind === "gitea" && plan.repos.length > 0 && (
          <li data-testid={`${testId}-sum-merge`}>{t("workerAccount.createSumMerge")}</li>
        )}
        <li data-testid={`${testId}-sum-token`}>
          {t("workerAccount.createSumToken", { scopes: plan.scopes.join(", "), login })}
          {plan.kind === "gitlab" && ` ${t("workerAccount.createSumExpiry")}`}
        </li>
      </ul>
    </section>
  );
}

function Progress({
  run,
  testId,
  listRef,
}: {
  readonly run: RunState;
  readonly testId: string;
  readonly listRef: Ref<HTMLOListElement>;
}) {
  const left = leftovers(run);
  return (
    <>
      <ol
        className="worker-create__steps"
        ref={listRef}
        tabIndex={-1}
        aria-label={t("workerAccount.createProgress")}
        aria-live="polite"
        data-testid={`${testId}-steps`}
      >
        {CREATE_STEPS.map((step) => (
          <li
            key={step}
            className="worker-create__step"
            data-state={run.states[step]}
            data-testid={`${testId}-step-${step}`}
          >
            <span className="worker-create__step-name">
              {(run.states[step] === "done" || run.states[step] === "attention") && (
                <Icon name="check" />
              )}
              {t(STEP_TEXT[step])}
            </span>
            <span className="worker-create__step-state">{t(STATE_TEXT[run.states[step]])}</span>
          </li>
        ))}
      </ol>
      {left.length > 0 && (
        <section className="worker-create__left" data-testid={`${testId}-left`}>
          <p className="worker-guide__title">{t("workerAccount.createLeftTitle")}</p>
          <ul className="worker-reasons__list">
            {left.map((r) => {
              const text = leftoverText(r);
              return (
                <li key={`${r.repo}-${r.status}-${r.detail ?? ""}`}>{t(text.key, text.vars)}</li>
              );
            })}
          </ul>
        </section>
      )}
    </>
  );
}

/** The fields that lend admin rights once: password (and code) or a pasted admin token. */
function ElevateFields({
  host,
  plan,
  way,
  onWay,
  password,
  onPassword,
  otp,
  onOtp,
  otpShown,
  token,
  onToken,
  problem,
  busy,
  onRenew,
  testId,
}: {
  readonly host: WorkerHost;
  readonly plan: CreatePlan;
  readonly way: "password" | "token";
  readonly onWay: (way: "password" | "token") => void;
  readonly password: string;
  readonly onPassword: (value: string) => void;
  readonly otp: string;
  readonly onOtp: (value: string) => void;
  readonly otpShown: boolean;
  readonly token: string;
  readonly onToken: (value: string) => void;
  readonly problem: ElevationProblem | null;
  readonly busy: boolean;
  readonly onRenew: (() => void) | undefined;
  readonly testId: string;
}) {
  const id = useId();
  const name = hostLabel(host.base_url);
  const ways = elevationWays(plan.kind);
  const [openFailed, setOpenFailed] = useState(false);
  const field = (which: ElevationProblem["field"], hint: string) => {
    const wrong = problem?.field === which;
    return {
      "aria-invalid": wrong,
      "aria-describedby": wrong ? `${id}-${which}-error` : hint,
    };
  };
  const errorText = (which: ElevationProblem["field"]) =>
    problem?.field === which && (
      <span
        id={`${id}-${which}-error`}
        className="wizard-hint wizard-hint--problem"
        data-testid={`${testId}-${which}-error`}
      >
        {problem.text}
      </span>
    );
  return (
    <fieldset className="worker-elevate" disabled={busy} data-testid={`${testId}-elevate`}>
      <legend className="worker-guide__title">{t("workerAccount.elevateTitle")}</legend>
      {way === "password" ? (
        <>
          <p className="worker-create__text">
            {t("workerAccount.elevatePasswordText", { host: name })}
          </p>
          <div className="wizard-field">
            <label className="wizard-label" htmlFor={`${id}-password`}>
              {t("workerAccount.elevatePassword", { admin: plan.admin, host: name })}
            </label>
            <Input
              id={`${id}-password`}
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(e) => {
                onPassword(e.target.value);
              }}
              {...field("password", `${id}-scopes`)}
              data-testid={`${testId}-password`}
            />
            {errorText("password")}
          </div>
          {otpShown && (
            <div className="wizard-field">
              <label className="wizard-label" htmlFor={`${id}-otp`}>
                {t("workerAccount.elevateOtp")}
              </label>
              <Input
                id={`${id}-otp`}
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                spellCheck={false}
                value={otp}
                onChange={(e) => {
                  onOtp(e.target.value);
                }}
                {...field("otp", `${id}-otp-hint`)}
                data-testid={`${testId}-otp`}
              />
              {errorText("otp") || (
                <span id={`${id}-otp-hint`} className="wizard-hint">
                  {t("workerAccount.elevateOtpHint")}
                </span>
              )}
            </div>
          )}
          <p className="wizard-hint" id={`${id}-scopes`} data-testid={`${testId}-scopes`}>
            {t("workerAccount.elevateScopes", {
              scopes: "write:admin, write:repository, write:user",
            })}
          </p>
        </>
      ) : (
        <>
          <p className="worker-create__text">
            {t(
              plan.kind === "gitlab"
                ? "workerAccount.elevateTokenTextGitlab"
                : "workerAccount.elevateTokenText",
              { host: name },
            )}
          </p>
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="secondary"
              onClick={() => {
                setOpenFailed(false);
                openUrl(forgeLinks(host.kind, host.base_url).tokens).catch(() => {
                  setOpenFailed(true);
                });
              }}
              data-testid={`${testId}-open-tokens`}
            >
              {t("workerAccount.openTokens")}
              <Icon name="external" />
            </Button>
          </div>
          {openFailed && (
            <ErrorBar message={t("workerAccount.openFailed")} testId={`${testId}-open-error`} />
          )}
          <div className="wizard-field">
            <label className="wizard-label" htmlFor={`${id}-token`}>
              {t("workerAccount.elevateToken")}
            </label>
            <Input
              id={`${id}-token`}
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={token}
              onChange={(e) => {
                onToken(e.target.value);
              }}
              {...field("token", `${id}-token-hint`)}
              data-testid={`${testId}-token`}
            />
            {errorText("token") || (
              <span id={`${id}-token-hint`} className="wizard-hint">
                {t(
                  plan.kind === "gitlab"
                    ? "workerAccount.elevateTokenScopesGitlab"
                    : "workerAccount.elevateTokenScopes",
                )}
              </span>
            )}
          </div>
        </>
      )}
      <div className="worker-elevate__ways">
        {ways.length > 1 && (
          <button
            type="button"
            className="worker-link"
            onClick={() => {
              onWay(way === "password" ? "token" : "password");
            }}
            data-testid={`${testId}-way`}
          >
            {t(
              way === "password"
                ? "workerAccount.elevateUseToken"
                : "workerAccount.elevateUsePassword",
            )}
          </button>
        )}
        {onRenew !== undefined && (
          <button
            type="button"
            className="worker-link"
            onClick={onRenew}
            data-testid={`${testId}-renew-inline`}
          >
            {t("workerAccount.elevateRenew")}
          </button>
        )}
      </div>
    </fieldset>
  );
}

/**
 * The automatic setup card for one host whose plan allows it (`auto`) or allows it with admin
 * rights lent once (`elevate`). `onRenew` opens the renew wizard of the own account's token.
 */
export function CreateWorker({
  host,
  plan,
  elevate,
  onChanged,
  onRenew,
  onDone,
  testId,
}: {
  readonly host: WorkerHost;
  readonly plan: CreatePlan;
  readonly elevate: boolean;
  readonly onChanged: (overview: WorkerOverview) => void;
  readonly onRenew?: (() => void) | undefined;
  /** The account exists now: the caller hides the way to the manual guide. */
  readonly onDone?: (() => void) | undefined;
  readonly testId: string;
}) {
  const [phase, setPhase] = useState<Phase>({ at: "form", problem: null });
  const [login, setLogin] = useState(plan.login);
  const [email, setEmail] = useState(plan.email ?? "");
  const [run, setRun] = useState<RunState>(initialRun);
  const [way, setWay] = useState<"password" | "token">(
    () => elevationWays(plan.kind)[0] ?? "token",
  );
  const [password, setPassword] = useState("");
  const [otp, setOtp] = useState("");
  const [otpShown, setOtpShown] = useState(false);
  const [token, setToken] = useState("");
  const [elevateProblem, setElevateProblem] = useState<ElevationProblem | null>(null);
  const [tokenLeft, setTokenLeft] = useState<string | null>(null);
  const overview = useRef<WorkerOverview | null>(null);
  const live = useRef(true);
  const loginId = useId();
  const emailId = useId();
  const titleId = useId();
  const summaryTitle = useRef<HTMLParagraphElement>(null);
  const progressList = useRef<HTMLOListElement>(null);
  const doneText = useRef<HTMLParagraphElement>(null);
  const card = useRef<HTMLElement>(null);
  const name = hostLabel(host.base_url);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  // Focus follows the card's stage, so keyboard and screen reader users land on what changed.
  useEffect(() => {
    if (phase.at === "summary") summaryTitle.current?.focus();
    if (phase.at === "running") progressList.current?.focus();
    if (phase.at === "done") doneText.current?.focus();
  }, [phase.at]);
  useEffect(() => {
    if (elevateProblem === null) return;
    const target = card.current?.querySelector<HTMLInputElement>(
      `[data-testid="${testId}-${elevateProblem.field}"]`,
    );
    target?.focus();
  }, [elevateProblem, testId]);

  const review = () => {
    const problem = inputProblem(login, email);
    if (problem !== null) {
      setPhase({ at: "form", problem });
      return;
    }
    setPhase({ at: "reviewing" });
    workerCreateReview(host.host, login.trim(), email.trim()).then(
      (found) => {
        if (!live.current) return;
        setPhase(
          found.login === "taken"
            ? { at: "form", problem: "taken" }
            : { at: "summary", review: found },
        );
      },
      (err: unknown) => {
        if (!live.current) return;
        const text = setupErrorText(err, login.trim());
        setPhase({ at: "form", problem: null, error: t(text.key, text.vars) });
      },
    );
  };

  const elevation = (): Elevation | null => {
    if (!elevate) return null;
    return way === "password"
      ? { kind: "password", password, otp: otpShown && otp.trim() !== "" ? otp.trim() : null }
      : { kind: "token", token: token.trim() };
  };

  const missingElevation = (): ElevationProblem | null => {
    if (!elevate) return null;
    if (way === "password" && password === "") {
      return { field: "password", text: t("workerAccount.elevatePasswordMissing") };
    }
    if (way === "password" && otpShown && otp.trim() === "") {
      return { field: "otp", text: t("workerAccount.errOtpRequired") };
    }
    if (way === "token" && token.trim() === "") {
      return { field: "token", text: t("workerAccount.elevateTokenMissing") };
    }
    return null;
  };

  const start = (from: RunState) => {
    const missing = missingElevation();
    if (missing !== null) {
      setElevateProblem(missing);
      return;
    }
    setElevateProblem(null);
    setTokenLeft(null);
    const step = nextStep(from) ?? "user";
    let current = from;
    let started = false;
    const before = phase;
    workerCreateRun(
      host.host,
      login.trim(),
      email.trim(),
      step,
      t("workerAccount.botLabel", { host: name }),
      elevation(),
      (event) => {
        if (!live.current) return;
        if (!started) {
          started = true;
          setPhase({ at: "running" });
        }
        current = withEvent(current, event);
        setRun(current);
        if (event.event === "finished" && event.result.overview !== null) {
          overview.current = event.result.overview;
        }
        if (event.event === "failed") {
          const text = setupErrorText(event.error, login.trim());
          setPhase({ at: "stopped", error: t(text.key, text.vars) });
        }
      },
    ).then(
      (end) => {
        if (!live.current) return;
        // The secrets were used; the fields do not keep them.
        setPassword("");
        setOtp("");
        setToken("");
        setOtpShown(false);
        setTokenLeft(end.token_left);
        if (end.overview !== null) overview.current = end.overview;
        if (end.complete) {
          setPhase({ at: "done" });
          onDone?.();
        } else {
          // A failed step has set its error already; a failed repository marks its step only.
          setPhase((now) => (now.at === "running" ? { at: "stopped", error: null } : now));
        }
      },
      (err: unknown) => {
        if (!live.current) return;
        // Refused before any step ran (password, code, pasted token, forge unreachable).
        const field = elevationField(err);
        const text = setupErrorText(err, login.trim());
        if (field === "otp") setOtpShown(true);
        if (field === "password") setPassword("");
        if (field === "otp") setOtp("");
        if (field === "token") setToken("");
        if (field !== null && elevate) {
          setElevateProblem({ field, text: t(text.key, text.vars) });
          setPhase(before.at === "stopped" ? { at: "stopped", error: null } : before);
        } else {
          setPhase({ at: "stopped", error: t(text.key, text.vars) });
        }
      },
    );
    setPhase({ at: "running" });
  };

  const formShown = phase.at === "form" || phase.at === "reviewing";
  const problem = phase.at === "form" ? phase.problem : null;
  const busy = phase.at === "reviewing" || phase.at === "running";
  const started = CREATE_STEPS.some((s) => run.states[s] !== "waiting");
  const elevateShown = elevate && (phase.at === "summary" || phase.at === "stopped");

  return (
    <section
      className="worker-create worker-create--card"
      ref={card}
      aria-labelledby={titleId}
      data-testid={testId}
    >
      <h2 className="worker-create__title" id={titleId}>
        {t("workerAccount.createTitle")}
      </h2>
      {formShown && (
        <p className="worker-create__text" data-testid={`${testId}-intro`}>
          {t(elevate ? "workerAccount.createTextElevate" : "workerAccount.createText", {
            admin: plan.admin,
            host: name,
          })}
        </p>
      )}

      {formShown && (
        <form
          className="worker-create__form"
          noValidate
          onSubmit={(e) => {
            e.preventDefault();
            review();
          }}
        >
          <div className="wizard-field">
            <label className="wizard-label" htmlFor={loginId}>
              {t("workerAccount.createLogin")}
            </label>
            <Input
              id={loginId}
              type="text"
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
              value={login}
              disabled={busy}
              aria-invalid={problem === "login" || problem === "taken"}
              aria-describedby={`${loginId}-hint`}
              onChange={(e) => {
                setLogin(e.target.value);
              }}
              data-testid={`${testId}-login`}
            />
            <span
              id={`${loginId}-hint`}
              className={`wizard-hint${problem === "login" || problem === "taken" ? " wizard-hint--problem" : ""}`}
              data-testid={`${testId}-login-hint`}
            >
              {problem === "login"
                ? t("workerAccount.createLoginInvalid")
                : problem === "taken"
                  ? t("workerAccount.createLoginTaken", { login: login.trim() })
                  : t("workerAccount.createLoginHint")}
            </span>
          </div>
          <div className="wizard-field">
            <label className="wizard-label" htmlFor={emailId}>
              {t("workerAccount.createEmail")}
            </label>
            <Input
              id={emailId}
              type="email"
              autoComplete="off"
              spellCheck={false}
              value={email}
              disabled={busy}
              aria-invalid={problem === "email"}
              aria-describedby={`${emailId}-hint`}
              onChange={(e) => {
                setEmail(e.target.value);
              }}
              data-testid={`${testId}-email`}
            />
            <span
              id={`${emailId}-hint`}
              className={`wizard-hint${problem === "email" ? " wizard-hint--problem" : ""}`}
              data-testid={`${testId}-email-hint`}
            >
              {problem === "email"
                ? t("workerAccount.createEmailInvalid")
                : t("workerAccount.createEmailHint")}
            </span>
          </div>
          {phase.at === "form" && phase.error !== undefined && (
            <ErrorBar message={phase.error} testId={`${testId}-review-error`} />
          )}
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="primary"
              type="submit"
              busy={busy}
              aria-busy={phase.at === "reviewing"}
              data-testid={`${testId}-review`}
            >
              {phase.at === "reviewing"
                ? t("workerAccount.createChecking")
                : t("workerAccount.createReview")}
            </Button>
            {elevate && onRenew !== undefined && (
              <Button
                variant="secondary"
                busy={busy}
                onClick={onRenew}
                data-testid={`${testId}-renew`}
              >
                {t("workerAccount.elevateRenew")}
              </Button>
            )}
          </div>
        </form>
      )}

      {phase.at === "summary" && (
        <Summary
          plan={plan}
          login={login.trim()}
          email={email.trim()}
          review={phase.review}
          testId={testId}
          titleRef={summaryTitle}
        />
      )}

      {started && <Progress run={run} testId={testId} listRef={progressList} />}

      {phase.at === "stopped" && phase.error !== null && (
        <ErrorBar message={phase.error} testId={`${testId}-error`} />
      )}

      {elevateShown && (
        <ElevateFields
          host={host}
          plan={plan}
          way={way}
          onWay={(next) => {
            setWay(next);
            setElevateProblem(null);
          }}
          password={password}
          onPassword={setPassword}
          otp={otp}
          onOtp={setOtp}
          otpShown={otpShown}
          token={token}
          onToken={setToken}
          problem={elevateProblem}
          busy={busy}
          onRenew={onRenew}
          testId={testId}
        />
      )}

      {phase.at === "summary" && (
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="primary"
            onClick={() => {
              start(initialRun());
            }}
            data-testid={`${testId}-confirm`}
          >
            {t("workerAccount.createConfirm")}
          </Button>
          <Button
            variant="secondary"
            onClick={() => {
              setElevateProblem(null);
              setPhase({ at: "form", problem: null });
            }}
            data-testid={`${testId}-back`}
          >
            {t("workerAccount.createBack")}
          </Button>
        </div>
      )}

      {phase.at === "running" && !started && (
        <p className="wizard-hint" role="status" data-testid={`${testId}-starting`}>
          {t(elevate ? "workerAccount.elevateRunning" : "workerAccount.stepRunning")}
        </p>
      )}

      {phase.at === "stopped" && (
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="primary"
            onClick={() => {
              start(run);
            }}
            data-testid={`${testId}-retry`}
          >
            <Icon name="sync" />
            {t("workerAccount.createRetry")}
          </Button>
          {nextStep(run) === "user" && (
            <Button
              variant="secondary"
              onClick={() => {
                setElevateProblem(null);
                setPhase({ at: "form", problem: null });
              }}
              data-testid={`${testId}-edit`}
            >
              {t("workerAccount.createBack")}
            </Button>
          )}
        </div>
      )}

      {tokenLeft !== null && (
        <p className="worker-host__note" role="status" data-testid={`${testId}-token-left`}>
          {t("workerAccount.elevateTokenLeft", { name: tokenLeft, host: name })}
        </p>
      )}

      {phase.at === "done" && (
        <>
          <p
            className="rights-check__text rights-check__text--complete"
            role="status"
            ref={doneText}
            tabIndex={-1}
            data-testid={`${testId}-done`}
          >
            <Icon name="check" />
            {t("workerAccount.createDone", { login: login.trim() })}
          </p>
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="primary"
              onClick={() => {
                if (overview.current !== null) onChanged(overview.current);
              }}
              data-testid={`${testId}-continue`}
            >
              {t("workerAccount.createContinue")}
            </Button>
          </div>
        </>
      )}
    </section>
  );
}
