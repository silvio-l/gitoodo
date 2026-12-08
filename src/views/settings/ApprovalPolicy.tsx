// Repository approval policy (#2135), in the repository settings (section "Merging") and, once
// the repository is active, in the setup assistant. Gitoodo reads `.gitoodo/approvals.yml` only
// from the default branch, so changes here are proposed as a pull request and apply after merge.
// A new repository starts with an example in observation mode (`mode: observe`) so decisions can
// be checked before enforcing them. With a code owners file on the default branch the example
// holds one rule per assignment instead (#2384), and the preview names the lines it left out.

import { useEffect, useState, type ReactNode } from "react";
import {
  approvalObservation,
  approvalPolicy,
  approvalPolicyPreview,
  type ApprovalObservation,
  openUrl,
  proposeApprovalPolicy,
  type ApprovalAction,
  type ApprovalGap,
  type ApprovalGapBlock,
  type ApprovalOutcome,
  type ApprovalPolicy,
  type ApprovalPolicyProposal,
  type ApprovalPolicyView,
  type ApprovalPreview,
  type CodeOwnersImport,
  type CodeOwnersSkipReason,
} from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import { errorText } from "../detail/errors";
import "./ApprovalPolicy.css";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly view: ApprovalPolicyView };

const PREVIEW_DELAY_MS = 300;

/** The YAML the editor starts with: the file on the default branch, else the starter example. */
export function startPolicyText(view: ApprovalPolicyView): string {
  return view.found?.text ?? view.suggestion;
}

/**
 * Whether proposing the previewed policy needs the person to confirm its gaps first (#2372): it
 * enforces (`mode: enforce`) and has a gap left.
 */
export function gapsNeedConfirmation(preview: ApprovalPreview | null): boolean {
  return (
    preview?.status === "valid" && preview.policy.mode === "enforce" && preview.gaps.length > 0
  );
}

/**
 * Whether `text` may be proposed: non-empty, valid according to `preview`, changed, and, when it
 * enforces with gaps left, with those gaps confirmed.
 */
export function canProposePolicy(
  view: ApprovalPolicyView,
  text: string,
  preview: ApprovalPreview | null,
  gapsConfirmed = false,
): boolean {
  if (text.trim() === "") return false;
  if (preview?.status !== "valid") return false;
  if (gapsNeedConfirmation(preview) && !gapsConfirmed) return false;
  return text.trim() !== view.found?.text.trim();
}

function blockText(block: ApprovalGapBlock): string {
  switch (block.kind) {
    case "no_default":
    case "default":
      return t("approvalPolicy.blockDefault");
    case "rule":
      return block.override_line === undefined
        ? t("approvalPolicy.blockRule", { purpose: block.purpose, line: String(block.line) })
        : t("approvalPolicy.blockOverride", {
            purpose: block.purpose,
            line: String(block.override_line),
            when: block.when ?? "",
          });
  }
}

/** The sentence the preview shows for `gap`: what slips through or never fills, and where. */
export function gapText(gap: ApprovalGap): string {
  if (gap.kind === "unreviewed") {
    switch (gap.block.kind) {
      case "no_default":
        return t("approvalPolicy.gapUnreviewedNoDefault");
      case "default":
        return t("approvalPolicy.gapUnreviewedDefault");
      case "rule":
        return t("approvalPolicy.gapUnreviewedRule", { block: blockText(gap.block) });
    }
  }
  const block = blockText(gap.block);
  return gap.reason.kind === "only_worker"
    ? t("approvalPolicy.gapOnlyWorker", { block, worker: gap.reason.worker.replace(/^@/, "") })
    : t("approvalPolicy.gapTooFew", {
        block,
        seats: String(gap.reason.seats),
        eligible: String(gap.reason.eligible),
      });
}

function actionLabel(action: ApprovalAction): string {
  switch (action) {
    case "merges":
      return t("approvalPolicy.actionMerges");
    case "waits":
      return t("approvalPolicy.actionWaits");
    case "blocks":
      return t("approvalPolicy.actionBlocks");
  }
}

function outcomeSummary(outcome: ApprovalOutcome): string {
  const parts: string[] = [];
  if (outcome.gitoodo === "blocks") {
    parts.push(actionLabel("blocks"));
    return parts.join(" · ");
  }
  parts.push(
    outcome.seats === 0
      ? t("approvalPolicy.seatsZero")
      : t("approvalPolicy.seatsCount", { count: String(outcome.seats) }),
  );
  if (outcome.from.length > 0) {
    parts.push(
      t("approvalPolicy.fromPeople", {
        people: outcome.from.map((p) => (p.startsWith("@") ? p : `@${p}`)).join(", "),
      }),
    );
  }
  if (outcome.exclude_authors) {
    parts.push(t("approvalPolicy.excludeAuthors"));
  }
  parts.push(actionLabel(outcome.gitoodo));
  return parts.join(" · ");
}

export function ApprovalPolicyPanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<ApprovalPreview | null>(null);
  const [busy, setBusy] = useState(false);
  const [proposed, setProposed] = useState<ApprovalPolicyProposal | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [gapsConfirmed, setGapsConfirmed] = useState(false);

  useEffect(() => {
    let live = true;
    approvalPolicy(account, repo).then(
      (view) => {
        if (!live) return;
        setLoaded({ state: "ready", view });
        setText(startPolicyText(view));
        setPreview(view.preview);
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  useEffect(() => {
    if (loaded.state !== "ready") return;
    let live = true;
    const timer = setTimeout(() => {
      approvalPolicyPreview(text, account, repo).then(
        (next) => {
          if (live) setPreview(next);
        },
        () => {
          // Keep the last preview on transient IPC failure.
        },
      );
    }, PREVIEW_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [text, loaded.state, account, repo]);

  if (loaded.state === "loading") {
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("approvalPolicy.loading")}
      </p>
    );
  }
  if (loaded.state === "failed") {
    return (
      <ErrorBar
        message={t("approvalPolicy.loadFailed")}
        actionLabel={t("approvalPolicy.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );
  }

  const view = loaded.view;
  const branch = view.found?.branch ?? view.branch;
  const stateChip = (() => {
    if (view.found === null)
      return { tone: "outline" as const, label: t("approvalPolicy.stateNone") };
    if (view.preview.status === "broken") {
      return { tone: "error" as const, label: t("approvalPolicy.stateBroken") };
    }
    return view.preview.policy.mode === "enforce"
      ? { tone: "selected" as const, label: t("approvalPolicy.stateEnforce") }
      : { tone: "neutral" as const, label: t("approvalPolicy.stateObserve") };
  })();

  const propose = () => {
    setBusy(true);
    setError(null);
    proposeApprovalPolicy(account, repo, text, gapsConfirmed).then(
      (pull) => {
        setBusy(false);
        setProposed(pull);
      },
      (err: unknown) => {
        setBusy(false);
        setError(errorText(err));
      },
    );
  };

  const inputId = `${testId}-input`;
  return (
    <div className="repo-options approval-policy" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <div className="approval-policy__head">
          <label className="wizard-label" htmlFor={inputId}>
            {t("approvalPolicy.label")}
          </label>
          <Chip tone={stateChip.tone} data-testid={`${testId}-state`}>
            {stateChip.label}
          </Chip>
        </div>
        <p className="wizard-hint" id={`${testId}-hint`}>
          {view.found === null
            ? t("approvalPolicy.hintNone", { branch: branch === "" ? "–" : branch })
            : t("approvalPolicy.hintActive", { path: view.found.path, branch })}
        </p>
        <div className="approval-policy__body">
          <div className="approval-policy__editor">
            <textarea
              id={inputId}
              className="input input--mono approval-policy__text"
              rows={16}
              spellCheck={false}
              value={text}
              aria-describedby={`${testId}-hint`}
              onChange={(event) => {
                setText(event.target.value);
                setProposed(null);
                setGapsConfirmed(false);
              }}
              data-testid={inputId}
            />
          </div>
          {preview !== null && (
            <PolicyPreview
              preview={preview}
              codeowners={view.found === null ? view.codeowners : null}
              testId={`${testId}-preview`}
            />
          )}
        </div>
        {gapsNeedConfirmation(preview) && (
          <div className="approval-policy__confirm-box" data-testid={`${testId}-gaps-confirm-box`}>
            <p className="approval-policy__confirm-hint">{t("approvalPolicy.gapsConfirmHint")}</p>
            <label className="approval-policy__confirm">
              <input
                type="checkbox"
                checked={gapsConfirmed}
                onChange={(event) => {
                  setGapsConfirmed(event.target.checked);
                }}
                data-testid={`${testId}-gaps-confirm`}
              />
              <span>{t("approvalPolicy.gapsConfirm")}</span>
            </label>
          </div>
        )}
        {view.found !== null &&
          view.preview.status === "valid" &&
          view.preview.policy.mode === "observe" && (
            <ObservationReport account={account} repo={repo} testId={`${testId}-observation`} />
          )}
        <div className="wizard-actions wizard-actions--start approval-policy__actions">
          <Button
            variant="primary"
            busy={busy}
            disabled={!canProposePolicy(view, text, preview, gapsConfirmed) || busy}
            onClick={propose}
            data-testid={`${testId}-propose`}
          >
            {busy ? t("approvalPolicy.proposing") : t("approvalPolicy.propose")}
          </Button>
          {text !== view.suggestion && (
            <Button
              variant="secondary"
              onClick={() => {
                setText(view.suggestion);
                setProposed(null);
                setGapsConfirmed(false);
              }}
              data-testid={`${testId}-example`}
            >
              {t("approvalPolicy.useExample")}
            </Button>
          )}
        </div>
        <p className="wizard-hint">
          {t("approvalPolicy.proposeHint", { branch: branch === "" ? "–" : branch })}
        </p>
        {proposed !== null && (
          <p className="approval-policy__done" role="status" data-testid={`${testId}-proposed`}>
            {t("approvalPolicy.proposed", { number: String(proposed.number) })}{" "}
            {proposed.url !== "" && (
              <button
                type="button"
                className="approval-policy__link"
                onClick={() => {
                  void openUrl(proposed.url);
                }}
                data-testid={`${testId}-open`}
              >
                {t("approvalPolicy.openPull")}
              </button>
            )}
          </p>
        )}
        {error !== null && (
          <ErrorBar
            message={error}
            actionLabel={t("approvalPolicy.retry")}
            onAction={propose}
            testId={`${testId}-error`}
          />
        )}
      </div>
    </div>
  );
}

function deviationText(deviation: ApprovalObservation["deviations"][number]): string {
  switch (deviation.kind) {
    case "blocked_but_merged":
      return t("approvalPolicy.deviationBlockedButMerged");
    case "waiting_but_merged":
      return t("approvalPolicy.deviationWaitingButMerged");
    case "manual_but_merged_by_gitoodo":
      return t("approvalPolicy.deviationManualButMergedByGitoodo");
    case "merge_but_closed":
      return t("approvalPolicy.deviationMergeButClosed");
  }
}

function deviationDetail(deviation: ApprovalObservation["deviations"][number]): string {
  const parts: string[] = [];
  if (deviation.missing > 0) {
    parts.push(t("approvalPolicy.observeMissing", { count: String(deviation.missing) }));
  }
  if (deviation.approved.length > 0) {
    parts.push(
      t("approvalPolicy.observeApproved", {
        people: deviation.approved.map((p) => `@${p.replace(/^@/, "")}`).join(", "),
      }),
    );
  }
  if (deviation.outcome.kind === "merged") {
    parts.push(
      deviation.outcome.by_gitoodo
        ? t("approvalPolicy.observeMergedByGitoodo")
        : t("approvalPolicy.observeMergedByPerson"),
    );
  }
  return parts.join(" · ");
}

/**
 * The observation report beside the proposal to enforce (#2388): over the last 30 days, how
 * often the observed policy agreed with what happened, and the deviating pull requests. Purely
 * informative; proposing `mode: enforce` never waits for it.
 */
function ObservationReport({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [report, setReport] = useState<ApprovalObservation | "failed" | null>(null);

  useEffect(() => {
    let live = true;
    approvalObservation(account, repo).then(
      (next) => {
        if (live) setReport(next);
      },
      () => {
        if (live) setReport("failed");
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo]);

  if (report === null) return null;
  return (
    <section className="approval-policy__observation" data-testid={testId}>
      <h4 className="approval-policy__preview-title">{t("approvalPolicy.observeTitle")}</h4>
      {report === "failed" ? (
        <p className="approval-policy__muted" data-testid={`${testId}-failed`}>
          {t("approvalPolicy.observeFailed")}
        </p>
      ) : report.agreement === null ? (
        <p className="approval-policy__muted" data-testid={`${testId}-empty`}>
          {t("approvalPolicy.observeEmpty")}
        </p>
      ) : (
        <>
          <p className="approval-policy__observation-summary" data-testid={`${testId}-summary`}>
            {t("approvalPolicy.observeSummary", {
              observed: String(report.observed),
              agreement: String(report.agreement),
            })}
          </p>
          {report.deviations.length === 0 ? (
            <p className="approval-policy__muted">{t("approvalPolicy.observeNoDeviation")}</p>
          ) : (
            <ul className="approval-policy__gap-list" data-testid={`${testId}-deviations`}>
              {report.deviations.map((deviation) => (
                <li key={deviation.pull} className="approval-policy__gap">
                  {deviation.url === "" ? (
                    <span>#{deviation.pull}</span>
                  ) : (
                    <button
                      type="button"
                      className="approval-policy__link"
                      onClick={() => {
                        void openUrl(deviation.url);
                      }}
                      data-testid={`${testId}-open-${String(deviation.pull)}`}
                    >
                      #{deviation.pull}
                    </button>
                  )}{" "}
                  {deviationText(deviation)}
                  {deviationDetail(deviation) !== "" && (
                    <span className="approval-policy__muted"> ({deviationDetail(deviation)})</span>
                  )}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      <p className="approval-policy__gaps-note">{t("approvalPolicy.observeHint")}</p>
    </section>
  );
}

function skipReason(reason: CodeOwnersSkipReason): string {
  switch (reason) {
    case "pattern":
      return t("approvalPolicy.codeownersSkipPattern");
    case "owner":
      return t("approvalPolicy.codeownersSkipOwner");
    case "limit":
      return t("approvalPolicy.codeownersSkipLimit");
  }
}

/** Where the example came from: the code owners file, and the lines it could not carry over. */
export function CodeOwnersNote({
  codeowners,
  testId,
}: {
  readonly codeowners: CodeOwnersImport;
  readonly testId: string;
}) {
  return (
    <div className="approval-policy__source" data-testid={testId}>
      <p className="approval-policy__source-text">
        {codeowners.rules === 0
          ? t("approvalPolicy.codeownersNone", { path: codeowners.path })
          : t("approvalPolicy.codeownersTaken", {
              path: codeowners.path,
              count: String(codeowners.rules),
            })}
      </p>
      {codeowners.skipped.length > 0 && (
        <>
          <p className="approval-policy__source-text">{t("approvalPolicy.codeownersSkipped")}</p>
          <ul className="approval-policy__errors" data-testid={`${testId}-skipped`}>
            {codeowners.skipped.map((s) => (
              <li key={String(s.line)} className="approval-policy__error-item">
                {t("approvalPolicy.codeownersSkipLine", {
                  line: String(s.line),
                  text: s.text,
                  reason: skipReason(s.reason),
                })}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

function PolicyPreview({
  preview,
  codeowners,
  testId,
}: {
  readonly preview: ApprovalPreview;
  readonly codeowners: CodeOwnersImport | null;
  readonly testId: string;
}) {
  const source =
    codeowners === null ? null : (
      <CodeOwnersNote codeowners={codeowners} testId={`${testId}-codeowners`} />
    );
  if (preview.status === "broken") {
    return (
      <section
        className="approval-policy__preview approval-policy__preview--broken"
        aria-label={t("approvalPolicy.errorsTitle")}
        data-testid={testId}
      >
        {source}
        <h4 className="approval-policy__preview-title">{t("approvalPolicy.errorsTitle")}</h4>
        <ul className="approval-policy__errors" data-testid={`${testId}-errors`}>
          {preview.broken.problems.map((p, idx) => (
            <li key={`${String(p.line)}-${String(idx)}`} className="approval-policy__error-item">
              {t("approvalPolicy.errorLine", { line: String(p.line), message: p.message })}
            </li>
          ))}
        </ul>
      </section>
    );
  }
  return (
    <ValidPreview policy={preview.policy} gaps={preview.gaps} source={source} testId={testId} />
  );
}

function ValidPreview({
  policy,
  gaps,
  source,
  testId,
}: {
  readonly policy: ApprovalPolicy;
  readonly gaps: readonly ApprovalGap[];
  readonly source: ReactNode;
  readonly testId: string;
}) {
  return (
    <section
      className="approval-policy__preview"
      aria-label={t("approvalPolicy.preview")}
      data-testid={testId}
    >
      {source}
      <h4 className="approval-policy__preview-title">{t("approvalPolicy.preview")}</h4>
      <dl className="approval-policy__list">
        <dt>{t("approvalPolicy.modeLabel")}</dt>
        <dd data-testid={`${testId}-mode`}>
          {policy.mode === "enforce"
            ? t("approvalPolicy.modeEnforce")
            : t("approvalPolicy.modeObserve")}
        </dd>
        <dt>{t("approvalPolicy.defaultLabel")}</dt>
        <dd data-testid={`${testId}-default`}>
          {policy.default === null
            ? t("approvalPolicy.defaultUnset")
            : outcomeSummary(policy.default)}
        </dd>
        <dt>{t("approvalPolicy.rulesLabel")}</dt>
        <dd data-testid={`${testId}-rules`}>
          {policy.rules.length === 0 ? (
            <span className="approval-policy__muted">{t("approvalPolicy.rulesNone")}</span>
          ) : (
            <ul className="approval-policy__rules">
              {policy.rules.map((rule) => (
                <li key={`${String(rule.line)}-${rule.purpose}`} className="approval-policy__rule">
                  <div className="approval-policy__rule-head">
                    <span className="approval-policy__rule-purpose">{rule.purpose}</span>
                    {rule.overrides.length > 0 && (
                      <Chip tone="outline" className="approval-policy__chip">
                        {t("approvalPolicy.overridesCount", {
                          count: String(rule.overrides.length),
                        })}
                      </Chip>
                    )}
                  </div>
                  <div className="approval-policy__chips">
                    {rule.paths.map((p) => (
                      <Chip key={p} tone="neutral" className="approval-policy__chip">
                        {p}
                      </Chip>
                    ))}
                  </div>
                  <div className="approval-policy__rule-outcome">{outcomeSummary(rule)}</div>
                </li>
              ))}
            </ul>
          )}
        </dd>
        {policy.protected.length > 0 && (
          <>
            <dt>{t("approvalPolicy.protectedLabel")}</dt>
            <dd>
              <div className="approval-policy__chips">
                {policy.protected.map((p) => (
                  <Chip key={p} tone="neutral" className="approval-policy__chip">
                    {p}
                  </Chip>
                ))}
              </div>
            </dd>
          </>
        )}
      </dl>
      {gaps.length > 0 && (
        <div className="approval-policy__gaps" role="note" data-testid={`${testId}-gaps`}>
          <h5 className="approval-policy__gaps-title">{t("approvalPolicy.gapsTitle")}</h5>
          <ul className="approval-policy__gap-list">
            {gaps.map((gap, idx) => (
              <li key={`${gap.kind}-${String(idx)}`} className="approval-policy__gap">
                {gapText(gap)}
              </li>
            ))}
          </ul>
          <p className="approval-policy__gaps-note">{t("approvalPolicy.gapsProtected")}</p>
        </div>
      )}
      <p className="approval-policy__fixed">{t("approvalPolicy.protectedFixed")}</p>
    </section>
  );
}
