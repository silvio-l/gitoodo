// Merges a repository setting refuses (#942): one card per pull request at the top of "Fragen an
// mich". It names the cause, offers "Allow the merge account" where that fixes it, and otherwise
// links the exact forge setting. A refusal no rule explains and a run of server errors (#1880)
// say what was checked and found fine, quote the forge, and offer "Open PR" and "Try again". A
// required check that did not run for the head says what Gitoodo tried and offers "Start the check
// again"; one that reports nowhere explains the choices and opens the repository's setup check.
// The dispatcher writes the entries; the logic is in mergeBlockModel.ts.

import { useState } from "react";
import {
  mergeBlockFix,
  mergeBlockPromiseRerun,
  mergeBlockPromiseWaive,
  mergeBlockRetry,
  openUrl,
  type MergeBlockEntry,
} from "../../core/api";
import { helpConfig } from "../../core/buildConfig";
import { t, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import {
  blockKey,
  canAllow,
  canRetry,
  causeLine,
  fineLines,
  fixFailure,
  guidanceLines,
  guideLabel,
  guideUrl,
  hintLine,
  inSettings,
  linksSetting,
  messageLine,
  opensPull,
  opensSetup,
  promiseActions,
  promiseLines,
  pullUrl,
  retryTexts,
  shownBlocks,
  triedLine,
} from "./mergeBlockModel";
import { setMergeBlocks, useMergeBlockEntries } from "./mergeBlockStore";

type FixState =
  | { readonly kind: "idle" }
  | { readonly kind: "busy" }
  | { readonly kind: "done" }
  | { readonly kind: "failed"; readonly key: MessageKey };

type RetryState = "idle" | "busy" | "failed";

const IDLE: FixState = { kind: "idle" };

function open(url: string) {
  void openUrl(url).catch(() => undefined);
}

function Card({
  entry,
  state,
  retry,
  onAllow,
  onRetry,
  onPromise,
  onSetup,
}: {
  readonly entry: MergeBlockEntry;
  readonly state: FixState;
  readonly retry: RetryState;
  readonly onAllow: () => void;
  readonly onRetry: () => void;
  readonly onPromise: (action: "rerun" | "waive") => void;
  readonly onSetup: () => void;
}) {
  const cause = causeLine(entry);
  const hint = hintLine(entry);
  const fine = fineLines(entry);
  const message = messageLine(entry);
  const tried = triedLine(entry);
  const held = promiseLines(entry);
  const [what, choices, ...options] = guidanceLines(entry);
  const pull = pullUrl(entry);
  const allow = canAllow(entry) && state.kind !== "failed";
  const retryable = canRetry(entry);
  const retryText = retryTexts(entry);
  const promising = promiseActions(entry);
  return (
    <li className="merge-block" data-testid="merge-block" data-cause={entry.block.cause}>
      <p className="merge-block__place" data-testid="merge-block-place">
        {t("mergeBlocks.place", {
          pull: String(entry.pull),
          repo: entry.repo,
          issue: String(entry.issue),
        })}
      </p>
      <p className="merge-block__cause" data-testid="merge-block-cause">
        {t(cause.key, cause.vars)}
      </p>
      {message !== null && (
        <p className="merge-block__message" data-testid="merge-block-message">
          {t(message.key, message.vars)}
        </p>
      )}
      {tried !== null && (
        <p className="merge-block__message" data-testid="merge-block-tried">
          {t(tried.key, tried.vars)}
        </p>
      )}
      {held.length > 0 && (
        <ul className="merge-block__promises" data-testid="merge-block-promises">
          {held.map((line) => (
            <li key={line.vars["promise"]}>{t(line.key, line.vars)}</li>
          ))}
        </ul>
      )}
      {what !== undefined && choices !== undefined && (
        <div className="merge-block__fine" data-testid="merge-block-guidance">
          <p className="merge-block__message">{t(what.key, what.vars)}</p>
          <p className="merge-block__fine-title">{t(choices.key, choices.vars)}</p>
          <ul>
            {options.map((line) => (
              <li key={line.key}>{t(line.key, line.vars)}</li>
            ))}
          </ul>
        </div>
      )}
      {fine.length > 0 && (
        <div className="merge-block__fine" data-testid="merge-block-fine">
          <p className="merge-block__fine-title">{t("mergeBlocks.fineTitle")}</p>
          <ul>
            {fine.map((line) => (
              <li key={line.key}>{t(line.key, line.vars)}</li>
            ))}
          </ul>
        </div>
      )}
      {!allow && state.kind !== "done" && (
        <p className="merge-block__hint" data-testid="merge-block-hint">
          {t(hint.key, hint.vars)}
        </p>
      )}
      {inSettings(entry) && !entry.fixed && state.kind !== "done" && (
        <p className="merge-block__hint" data-testid="merge-block-quiet">
          {t("mergeBlocks.quiet")}
        </p>
      )}
      {state.kind === "failed" && <ErrorBar message={t(state.key)} testId="merge-block-error" />}
      {retry === "failed" && (
        <ErrorBar message={t("mergeBlocks.retryFailed")} testId="merge-block-retry-error" />
      )}
      {(state.kind === "done" || entry.fixed) && (
        <p className="merge-block__done" role="status" data-testid="merge-block-done">
          {t("mergeBlocks.allowed")}
        </p>
      )}
      {promising && entry.retry === true && (
        <p className="merge-block__done" role="status" data-testid="merge-block-promise-requested">
          {t("mergeBlocks.promiseRequested")}
        </p>
      )}
      {retryable && entry.retry === true && (
        <p className="merge-block__done" role="status" data-testid="merge-block-retrying">
          {t(retryText.requested)}
        </p>
      )}
      <div className="merge-block__actions">
        {allow && state.kind !== "done" && (
          <Button
            variant="primary"
            busy={state.kind === "busy"}
            onClick={onAllow}
            data-testid="merge-block-allow"
          >
            {state.kind === "busy" ? t("mergeBlocks.allowing") : t("mergeBlocks.allow")}
          </Button>
        )}
        {promising && (
          <>
            <Button
              variant="primary"
              busy={retry === "busy"}
              disabled={entry.retry === true}
              onClick={() => {
                onPromise("rerun");
              }}
              data-testid="merge-block-promise-rerun"
            >
              {t("mergeBlocks.promiseRerun")}
            </Button>
            <Button
              variant="secondary"
              disabled={entry.retry === true || retry === "busy"}
              onClick={() => {
                onPromise("waive");
              }}
              data-testid="merge-block-promise-waive"
            >
              {t("mergeBlocks.promiseWaive")}
            </Button>
          </>
        )}
        {opensPull(entry) && pull !== null && (
          <Button
            variant="primary"
            onClick={() => {
              open(pull);
            }}
            data-testid="merge-block-pull"
          >
            {t("mergeBlocks.openPull")}
          </Button>
        )}
        {retryable && (
          <Button
            variant="secondary"
            busy={retry === "busy"}
            disabled={entry.retry === true}
            onClick={onRetry}
            data-testid="merge-block-retry"
          >
            {t(retryText.label)}
          </Button>
        )}
        {opensSetup(entry) && (
          <Button variant="primary" onClick={onSetup} data-testid="merge-block-setup">
            {t("mergeBlocks.setupCheck")}
          </Button>
        )}
        {linksSetting(entry) && (
          <Button
            variant="secondary"
            onClick={() => {
              open(entry.block.settings_url);
            }}
            data-testid="merge-block-setting"
          >
            {t("mergeBlocks.openSetting")}
          </Button>
        )}
        <Button
          variant="secondary"
          onClick={() => {
            open(guideUrl(helpConfig.docsUrl, entry));
          }}
          data-testid="merge-block-guide"
        >
          {t(guideLabel(entry))}
        </Button>
      </div>
    </li>
  );
}

/** The cards; nothing while no merge waits. */
export function MergeBlocks() {
  // The same list the "needs you" number counts (#919).
  const entries = useMergeBlockEntries();
  const { openRepoSettings } = useRouter();
  const [states, setStates] = useState<Readonly<Record<string, FixState>>>({});
  const [retries, setRetries] = useState<Readonly<Record<string, RetryState>>>({});

  const shown = shownBlocks(entries);
  if (shown.length === 0) return null;

  const allow = (entry: MergeBlockEntry) => {
    const key = blockKey(entry);
    setStates((s) => ({ ...s, [key]: { kind: "busy" } }));
    mergeBlockFix(entry.account, entry.repo, entry.pull).then(
      (list) => {
        setMergeBlocks(list);
        setStates((s) => ({ ...s, [key]: { kind: "done" } }));
      },
      (err: unknown) => {
        setStates((s) => ({ ...s, [key]: { kind: "failed", key: fixFailure(err) } }));
      },
    );
  };

  const retry = (entry: MergeBlockEntry) => {
    const key = blockKey(entry);
    setRetries((s) => ({ ...s, [key]: "busy" }));
    mergeBlockRetry(entry.account, entry.repo, entry.pull).then(
      (list) => {
        setMergeBlocks(list);
        setRetries((s) => ({ ...s, [key]: "idle" }));
      },
      () => {
        setRetries((s) => ({ ...s, [key]: "failed" }));
      },
    );
  };

  const promise = (entry: MergeBlockEntry, action: "rerun" | "waive") => {
    const key = blockKey(entry);
    setRetries((s) => ({ ...s, [key]: "busy" }));
    const call = action === "rerun" ? mergeBlockPromiseRerun : mergeBlockPromiseWaive;
    call(entry.account, entry.repo, entry.pull).then(
      (list) => {
        setMergeBlocks(list);
        setRetries((s) => ({ ...s, [key]: "idle" }));
      },
      () => {
        setRetries((s) => ({ ...s, [key]: "failed" }));
      },
    );
  };

  return (
    <section className="intake-bundle merge-blocks" data-testid="merge-blocks">
      <h3 className="intake-bundle__heading">{t("mergeBlocks.title")}</h3>
      <ul className="intake-bundle__rows">
        {shown.map((entry) => {
          const key = blockKey(entry);
          return (
            <Card
              key={key}
              entry={entry}
              state={states[key] ?? IDLE}
              retry={retries[key] ?? "idle"}
              onAllow={() => {
                allow(entry);
              }}
              onRetry={() => {
                retry(entry);
              }}
              onPromise={(action) => {
                promise(entry, action);
              }}
              onSetup={() => {
                // The repository's setup check lists every rule that holds the autopilot back.
                openRepoSettings(entry.account, entry.repo, "forge");
              }}
            />
          );
        })}
      </ul>
    </section>
  );
}
