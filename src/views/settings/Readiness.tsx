// Repo readiness checklist (#380): the repo's forge settings against the recommended profile,
// opened from a repo row in the settings and from the activation preview. Fixes happen one item
// at a time after an inline confirmation; everything else links to the forge's settings page.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  openUrl,
  type ReadinessItem,
  type ReadinessItemId,
  type ReadinessReason,
  repoReadiness,
  repoReadinessFix,
} from "../../core/api";
import type { AccountConfig, ForgeKind } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { RepoName } from "../../ui/RepoName";
import {
  type ReadinessRow,
  type ReadinessTone,
  readinessRows,
  readinessSummary,
} from "./readinessModel";
import { Button } from "../../ui/Button";

const NAME: Record<ReadinessItemId, MessageKey> = {
  "token-permissions": "readiness.itemTokenPermissions",
  "target-branch": "readiness.itemTargetBranch",
  "merge-styles": "readiness.itemMergeStyles",
  "delete-branch-after-merge": "readiness.itemDeleteBranchAfterMerge",
  "branch-protection": "readiness.itemBranchProtection",
  "required-checks": "readiness.itemRequiredChecks",
  labels: "readiness.itemLabels",
  "merge-account": "readiness.itemMergeAccount",
  "worker-push": "readiness.itemWorkerPush",
  "reporting-checks": "readiness.itemReportingChecks",
  approvals: "readiness.itemApprovals",
  "base-push": "readiness.itemBasePush",
  "review-check": "readiness.itemReviewCheck",
  "approvals-check": "readiness.itemApprovalsCheck",
};

const FITS: Record<ReadinessItemId, MessageKey> = {
  "token-permissions": "readiness.fitsTokenPermissions",
  "target-branch": "readiness.fitsTargetBranch",
  "merge-styles": "readiness.fitsMergeStyles",
  "delete-branch-after-merge": "readiness.fitsDeleteBranchAfterMerge",
  "branch-protection": "readiness.fitsBranchProtection",
  "required-checks": "readiness.fitsRequiredChecks",
  labels: "readiness.fitsLabels",
  "merge-account": "readiness.fitsMergeAccount",
  "worker-push": "readiness.fitsWorkerPush",
  "reporting-checks": "readiness.fitsReportingChecks",
  approvals: "readiness.fitsApprovals",
  "base-push": "readiness.fitsBasePush",
  "review-check": "readiness.fitsReviewCheck",
  "approvals-check": "readiness.fitsApprovalsCheck",
};

const STEPS: Record<ReadinessItemId, MessageKey> = {
  "token-permissions": "readiness.stepsTokenPermissions",
  "target-branch": "readiness.stepsTargetBranch",
  "merge-styles": "readiness.stepsMergeStyles",
  "delete-branch-after-merge": "readiness.stepsDeleteBranchAfterMerge",
  "branch-protection": "readiness.stepsBranchProtection",
  "required-checks": "readiness.stepsRequiredChecks",
  labels: "readiness.stepsLabels",
  "merge-account": "readiness.stepsMergeAccount",
  "worker-push": "readiness.stepsWorkerPush",
  "reporting-checks": "readiness.stepsReportingChecks",
  approvals: "readiness.stepsApprovals",
  "base-push": "readiness.stepsBasePush",
  "review-check": "readiness.stepsReviewCheck",
  "approvals-check": "readiness.stepsApprovalsCheck",
};

const FIX: Partial<Record<ReadinessItemId, MessageKey>> = {
  "merge-styles": "readiness.fixMergeStyles",
  "delete-branch-after-merge": "readiness.fixDeleteBranchAfterMerge",
  "branch-protection": "readiness.fixBranchProtection",
  labels: "readiness.fixLabels",
  "merge-account": "readiness.fixMergeAccount",
  "base-push": "readiness.fixBasePush",
  "review-check": "readiness.fixReviewCheck",
  "approvals-check": "readiness.fixApprovalsCheck",
  "reporting-checks": "readiness.fixReportingChecks",
};

/** What the fix of `id` changes on `forge`: Forgejo/Gitea also close direct pushes. */
function fixTextKey(id: ReadinessItemId, forge: ForgeKind): MessageKey {
  if (id === "base-push" && forge === "gitea") return "readiness.fixBasePushAll";
  return FIX[id] ?? "readiness.fixGeneric";
}

/** Fix buttons that say what they do; the others read "Change". */
const FIX_LABEL: Partial<Record<ReadinessItemId, MessageKey>> = {
  "merge-account": "mergeBlocks.allow",
};

/** The label of the fix button of `id`. */
export function fixLabel(id: ReadinessItemId): string {
  return t(FIX_LABEL[id] ?? "readiness.fix");
}

const STATE: Record<ReadinessTone, MessageKey> = {
  fits: "readiness.stateFits",
  "needs-change": "readiness.stateNeedsChange",
  denied: "readiness.stateDenied",
  unsupported: "readiness.stateUnsupported",
};

const MERGE: Readonly<Record<string, MessageKey>> = {
  squash: "settings.dispatcherMergeSquash",
  "fast-forward": "settings.dispatcherMergeFastForward",
  merge: "settings.dispatcherMergeMerge",
  rebase: "settings.dispatcherMergeRebase",
};

/** The plain-language line under the item name. */
export function reasonText(row: ReadinessRow): string {
  if (row.tone === "fits") return t(FITS[row.id]);
  if (row.tone === "denied") return t("readiness.reasonDenied");
  if (row.tone === "unsupported") return t("readiness.reasonUnsupported");
  const detail = row.detail;
  const reason: ReadinessReason | null = row.reason;
  switch (reason) {
    case "token-not-admin":
      return t("readiness.reasonTokenNotAdmin");
    case "target-branch-missing":
      return detail === null
        ? t("readiness.reasonTargetBranchMissingUnknown")
        : t("readiness.reasonTargetBranchMissing", { detail });
    case "method-not-allowed": {
      const key = detail === null ? undefined : MERGE[detail];
      return t("readiness.reasonMethodNotAllowed", {
        detail: key === undefined ? (detail ?? "") : t(key),
      });
    }
    case "no-method-allowed":
      return t("readiness.reasonNoMethodAllowed");
    case "branch-not-deleted":
      return t("readiness.reasonBranchNotDeleted");
    case "not-protected":
      return t("readiness.reasonNotProtected");
    case "no-required-checks":
      return t("readiness.reasonNoRequiredChecks");
    case "labels-missing":
      return detail === null
        ? t("readiness.reasonLabelsMissingUnknown")
        : t("readiness.reasonLabelsMissing", { detail: detail.split(",").join(", ") });
    case "merge-account-not-allowed":
      return t("readiness.reasonMergeAccountNotAllowed", { detail: detail ?? "" });
    case "cannot-push":
      return t("readiness.reasonCannotPush", { detail: detail ?? "" });
    case "check-never-reports":
      return t("readiness.reasonCheckNeverReports", { detail: detail ?? "" });
    case "approvals-required":
      return t("readiness.reasonApprovalsRequired", { detail: detail ?? "" });
    case "force-push-allowed":
      return detail === null
        ? t("readiness.reasonForcePushAllowedAll")
        : t("readiness.reasonForcePushAllowed", { detail });
    case "direct-push-allowed":
      return detail === null
        ? t("readiness.reasonDirectPushAllowedAll")
        : t("readiness.reasonDirectPushAllowed", { detail });
    case "check-not-required":
      return t("readiness.reasonCheckNotRequired", { detail: detail ?? "" });
    case "denied":
    case "unsupported":
    case null:
      return t(STATE[row.tone]);
  }
}

/** After this long a running read or change says that the forge answers slowly (#337). */
const SLOW_AFTER_MS = 10_000;

type Load =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "stopped" }
  | { readonly state: "ready"; readonly items: readonly ReadinessItem[] };

/**
 * The checklist of one repo; `onClose` returns focus to whatever opened it. Without `onClose` the
 * panel is part of a page (the repo detail, #430): no close button, and it leaves focus alone.
 */
/** The panel's heading; the repository name stays on one line, cut rather than broken (#1343). */
function ReadinessTitle({ repo }: { readonly repo: string }) {
  const [before = "", after = ""] = t("readiness.title", { repo: "\u0000" }).split("\u0000");
  return (
    <>
      {before}
      <RepoName name={repo} className="repo-name--heading" />
      {after}
    </>
  );
}

export function ReadinessPanel({
  account,
  repo,
  onClose,
}: {
  readonly account: AccountConfig;
  readonly repo: string;
  readonly onClose?: () => void;
}) {
  const popup = onClose !== undefined;
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [busy, setBusy] = useState(true);
  const [confirming, setConfirming] = useState<ReadinessItemId | null>(null);
  const [fixFailed, setFixFailed] = useState<ReadinessItemId | null>(null);
  const [openFailed, setOpenFailed] = useState(false);
  // Each wait has its own number; `slowWait` names the wait that has run past SLOW_AFTER_MS.
  const [wait, setWait] = useState(0);
  const [slowWait, setSlowWait] = useState<number | null>(null);
  const slow = busy && slowWait === wait;
  const generation = useRef(0);
  const title = useRef<HTMLHeadingElement>(null);
  const recheck = useRef<HTMLButtonElement>(null);

  // Reads the list; only the newest request of this panel may write its result.
  const request = useCallback(
    (ticket: number) => {
      repoReadiness(account.id, repo).then(
        (items) => {
          if (ticket !== generation.current) return;
          setBusy(false);
          setLoad({ state: "ready", items });
        },
        () => {
          if (ticket !== generation.current) return;
          setBusy(false);
          setLoad({ state: "failed" });
        },
      );
    },
    [account.id, repo],
  );

  const read = () => {
    setBusy(true);
    setWait((n) => n + 1);
    setFixFailed(null);
    request(++generation.current);
  };

  // A long wait gets a visible note and, for reads, a way out (#337).
  useEffect(() => {
    if (!busy) return;
    const timer = window.setTimeout(() => {
      setSlowWait(wait);
    }, SLOW_AFTER_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [busy, wait]);

  // Stops waiting for a read; a late answer is dropped. Rows already shown stay.
  const stop = () => {
    generation.current++;
    setBusy(false);
    setLoad((prev) => (prev.state === "ready" ? prev : { state: "stopped" }));
    // "Stop" goes away with the wait; "Check again" next to it takes the focus once enabled.
    window.setTimeout(() => {
      recheck.current?.focus();
    }, 0);
  };

  useEffect(() => {
    const gen = generation;
    request(++gen.current);
    if (popup) title.current?.focus();
    return () => {
      gen.current++;
    };
  }, [request, popup]);

  const fix = (item: ReadinessItemId) => {
    const ticket = ++generation.current;
    setBusy(true);
    setWait((n) => n + 1);
    setFixFailed(null);
    repoReadinessFix(account.id, repo, item).then(
      (items) => {
        if (ticket !== generation.current) return;
        setBusy(false);
        setConfirming(null);
        setLoad({ state: "ready", items });
      },
      () => {
        if (ticket !== generation.current) return;
        setBusy(false);
        setConfirming(null);
        setFixFailed(item);
      },
    );
  };

  const open = (url: string) => {
    setOpenFailed(false);
    openUrl(url).catch(() => {
      setOpenFailed(true);
    });
  };

  const rows =
    load.state === "ready" ? readinessRows(load.items, account.kind, account.base_url, repo) : [];
  const summary = readinessSummary(rows);
  return (
    <section
      className="readiness"
      aria-labelledby="readiness-title"
      aria-busy={busy}
      onKeyDown={(e) => {
        if (onClose !== undefined && e.key === "Escape" && confirming === null && !busy) {
          e.stopPropagation();
          onClose();
        }
      }}
      data-testid="readiness-panel"
    >
      <div className="readiness__header">
        <div className="readiness__heading">
          <h4
            ref={title}
            tabIndex={-1}
            className="readiness__title"
            id="readiness-title"
            data-testid="readiness-title"
          >
            <ReadinessTitle repo={repo} />
          </h4>
          {summary.judged > 0 && (
            <span className="section-header__meta" data-testid="readiness-summary">
              {t("readiness.summary", { fits: summary.fits, judged: summary.judged })}
            </span>
          )}
        </div>
        <Button
          variant="secondary"
          ref={recheck}
          className="readiness__recheck"
          onClick={read}
          busy={busy}
          data-testid="readiness-recheck"
        >
          <Icon name="sync" />
          {t("readiness.recheck")}
        </Button>
        {popup && (
          <button
            type="button"
            className="icon-button"
            aria-label={t("readiness.close")}
            title={t("readiness.close")}
            onClick={onClose}
            data-testid="readiness-close"
          >
            <Icon name="close" />
          </button>
        )}
      </div>
      <p className="settings-switch__hint readiness__intro">{t("readiness.intro")}</p>
      {busy && (
        <div className="readiness__wait">
          <p className="settings-switch__hint" role="status" data-testid="readiness-loading">
            {confirming === null ? t("readiness.loading") : t("readiness.fixing")}
            {slow && <> {confirming === null ? t("readiness.slowRead") : t("readiness.slowFix")}</>}
          </p>
          {slow && confirming === null && (
            <Button variant="secondary" onClick={stop} data-testid="readiness-stop">
              {t("readiness.stop")}
            </Button>
          )}
        </div>
      )}
      {load.state === "stopped" && !busy && (
        <p className="settings-switch__hint" role="status" data-testid="readiness-stopped">
          {t("readiness.stopped")}
        </p>
      )}
      {load.state === "failed" && !busy && (
        <ErrorBar
          message={t("readiness.failed")}
          actionLabel={t("readiness.recheck")}
          onAction={read}
          testId="readiness-error"
        />
      )}
      {openFailed && <ErrorBar message={t("readiness.openFailed")} testId="readiness-open-error" />}
      {rows.length > 0 && (
        <ul className="readiness__list" data-testid="readiness-list">
          {rows.map((row) => (
            <ReadinessLine
              key={row.id}
              row={row}
              forge={account.kind}
              repo={repo}
              busy={busy}
              confirming={confirming === row.id}
              failed={fixFailed === row.id}
              onAsk={() => {
                setFixFailed(null);
                setConfirming(row.id);
              }}
              onCancel={() => {
                setConfirming(null);
              }}
              onConfirm={() => {
                fix(row.id);
              }}
              onOpen={open}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

function ReadinessLine({
  row,
  forge,
  repo,
  busy,
  confirming,
  failed,
  onAsk,
  onCancel,
  onConfirm,
  onOpen,
}: {
  readonly row: ReadinessRow;
  readonly forge: ForgeKind;
  readonly repo: string;
  readonly busy: boolean;
  readonly confirming: boolean;
  readonly failed: boolean;
  readonly onAsk: () => void;
  readonly onCancel: () => void;
  readonly onConfirm: () => void;
  readonly onOpen: (url: string) => void;
}) {
  const [steps, setSteps] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const fixButton = useRef<HTMLButtonElement>(null);
  const wasConfirming = useRef(false);
  useEffect(() => {
    if (confirming) cancel.current?.focus();
    else if (wasConfirming.current) fixButton.current?.focus();
    wasConfirming.current = confirming;
  }, [confirming]);

  const id = `readiness-item-${row.id}`;
  const name = t(NAME[row.id]);
  const { action } = row;
  return (
    <li className={`readiness-item readiness-item--${row.tone}`} data-testid={id}>
      <span className="readiness-item__mark" aria-hidden="true">
        {row.tone === "fits" && <Icon name="check" />}
      </span>
      <div className="readiness-item__body">
        <div className="readiness-item__head">
          <span className="readiness-item__name" id={`${id}-name`}>
            {name}
          </span>
          <span className="readiness-item__state" data-testid={`${id}-state`}>
            {t(STATE[row.tone])}
          </span>
        </div>
        <p className="readiness-item__reason" data-testid={`${id}-reason`}>
          {reasonText(row)}
        </p>
        {action.kind === "fix" && !confirming && (
          <div className="readiness-item__actions">
            <Button
              ref={fixButton}
              variant="secondary"
              aria-describedby={`${id}-name`}
              onClick={onAsk}
              busy={busy}
              data-testid={`readiness-fix-${row.id}`}
            >
              {fixLabel(row.id)}
            </Button>
          </div>
        )}
        {action.kind === "manual" && (
          <div className="readiness-item__actions">
            <button
              type="button"
              className="readiness-item__toggle"
              aria-expanded={steps}
              aria-controls={`${id}-steps`}
              onClick={() => {
                setSteps((s) => !s);
              }}
              data-testid={`readiness-steps-${row.id}`}
            >
              <span className="readiness-item__chevron" data-open={steps}>
                <Icon name="chevron" />
              </span>
              {t("readiness.steps")}
            </button>
            <button
              type="button"
              className="readiness-item__link"
              onClick={() => {
                onOpen(action.url);
              }}
              data-testid={`readiness-open-${row.id}`}
            >
              {t("readiness.openForge")}
              <Icon name="external" />
            </button>
          </div>
        )}
        {action.kind === "manual" && steps && (
          <ol className="readiness-item__steps" id={`${id}-steps`} data-testid={`${id}-steps`}>
            {t(STEPS[row.id])
              .split("\n")
              .map((step) => (
                <li key={step}>{step}</li>
              ))}
          </ol>
        )}
        {action.kind === "look" && (
          <div className="readiness-item__actions">
            <button
              type="button"
              className="readiness-item__link"
              onClick={() => {
                onOpen(action.url);
              }}
              data-testid={`readiness-open-${row.id}`}
            >
              {t("readiness.lookForge")}
              <Icon name="external" />
            </button>
          </div>
        )}
        {confirming && (
          <div
            className="readiness-confirm"
            role="alertdialog"
            aria-labelledby={`${id}-confirm-title`}
            aria-describedby={`${id}-confirm-text`}
            onKeyDown={(e) => {
              if (e.key === "Escape" && !busy) {
                e.stopPropagation();
                onCancel();
              }
            }}
            data-testid={`readiness-confirm-${row.id}`}
          >
            <p className="readiness-confirm__title" id={`${id}-confirm-title`}>
              {t("readiness.fixTitle", { item: name, repo })}
            </p>
            <p className="settings-switch__hint" id={`${id}-confirm-text`}>
              {t(fixTextKey(row.id, forge))}
            </p>
            <div className="account-confirm__actions">
              <Button
                ref={cancel}
                variant="secondary"
                onClick={onCancel}
                busy={busy}
                data-testid={`readiness-fix-cancel-${row.id}`}
              >
                {t("readiness.fixCancel")}
              </Button>
              <Button
                variant="primary"
                onClick={onConfirm}
                busy={busy}
                data-testid={`readiness-fix-confirm-${row.id}`}
              >
                {busy ? t("readiness.fixing") : t("readiness.fixConfirm")}
              </Button>
            </div>
          </div>
        )}
        {failed && (
          <ErrorBar message={t("readiness.fixFailed")} testId={`readiness-fix-error-${row.id}`} />
        )}
      </div>
    </li>
  );
}
