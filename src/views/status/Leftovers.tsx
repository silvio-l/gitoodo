// Leftovers of the cleanup (#771): worktrees and branches with unsaved work that Gitoodo does not
// delete on its own, each with "discard" (after a confirmation) and "push as backup branch and
// remove". Shown in Settings › Storage, beside the automatic cleanup.

import { useEffect, useRef, useState } from "react";
import { hygieneRequest } from "../../core/api";
import type { Leftover, LeftoverBlocked } from "../../core/types";
import { formatAge, formatBytes, formatDateTime, formatSoon, t, tp } from "../../i18n";
import type { MessageKey } from "../../i18n";
import { useNow } from "../../state/sync";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Chip } from "../../ui/Chip";
import { SectionHeader } from "../../ui/SectionHeader";
import { errorText } from "../detail/errors";
import {
  groupLeftovers,
  leftoverFate,
  leftoverHolds,
  leftoverHost,
  leftoverKey,
  leftoverTitle,
} from "./hygiene";
import "./Leftovers.css";

/** The dispatcher takes queued decisions within about five seconds; then the list is read again. */
const REREAD_MS = 6_000;

type Pending = { readonly kind: "queued" } | { readonly kind: "failed"; readonly message: string };

/** What a leftover holds, in words. */
function holdsText(leftover: Leftover): string {
  const holds = leftoverHolds(leftover);
  if (holds.kind === "orphan") {
    return holds.files === null
      ? t("hygiene.holdsOrphan")
      : tp("hygiene.holdsOrphanFiles", holds.files);
  }
  const parts: string[] = [];
  if (holds.commits > 0) parts.push(tp("hygiene.holdsCommits", holds.commits));
  if (holds.dirty) parts.push(t("hygiene.holdsDirty"));
  return parts.length === 0 ? t("hygiene.holdsUnsaved") : parts.join(" · ");
}

/** Why a leftover cannot be saved, with what the user can do. */
const BLOCKED_TEXT: Readonly<Record<LeftoverBlocked, MessageKey>> = {
  not_git: "hygiene.blockedNotGit",
  unreadable: "hygiene.blockedUnreadable",
  repo_unknown: "hygiene.blockedRepoUnknown",
  no_branch: "hygiene.blockedNoBranch",
  failed: "hygiene.blockedFailed",
};

/** When it is saved by itself; for an older dispatcher only when it was reported. */
function FateTime({ leftover, now }: { readonly leftover: Leftover; readonly now: number }) {
  const fate = leftoverFate(leftover);
  if (fate.kind === "blocked") return null;
  const at = fate.kind === "backup" ? fate.at : leftover.since * 1000;
  if (at <= 0) return null;
  let text: string;
  if (fate.kind === "reported") {
    text = t("hygiene.reported", { age: formatAge(Math.max(0, now - at)) });
  } else if (at > now) {
    text = t("hygiene.backupAt", { time: formatSoon(at, now) });
  } else {
    text = t("hygiene.backupNext");
  }
  return (
    <time
      className="leftover__since"
      dateTime={new Date(at).toISOString()}
      title={formatDateTime(at)}
    >
      {text}
    </time>
  );
}

/** Queues a request and reads the status again once the dispatcher had time to work it off. */
function useRequests(onChanged: () => void) {
  const [pending, setPending] = useState<Readonly<Record<string, Pending>>>({});
  const timer = useRef<number | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) window.clearTimeout(timer.current);
    },
    [],
  );
  const send = (key: string, action: "discard" | "backup" | "reconcile", id = "", host = "") => {
    hygieneRequest(action, id, host).then(
      () => {
        setPending((prev) => ({ ...prev, [key]: { kind: "queued" } }));
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => {
          timer.current = null;
          // The fresh list shows what is left; a decision that did not take can be made again.
          setPending((prev) =>
            Object.fromEntries(Object.entries(prev).filter(([, p]) => p.kind !== "queued")),
          );
          onChanged();
        }, REREAD_MS);
      },
      (e: unknown) => {
        setPending((prev) => ({ ...prev, [key]: { kind: "failed", message: errorText(e) } }));
      },
    );
  };
  return { pending, send };
}

function PendingNote({
  pending,
  queued,
  testId,
}: {
  readonly pending: Pending;
  readonly queued: string;
  readonly testId: string;
}) {
  return (
    <span
      className={
        pending.kind === "failed" ? "leftover__note leftover__note--failed" : "leftover__note"
      }
      role="status"
      data-testid={testId}
    >
      {pending.kind === "queued" ? queued : t("hygiene.failed", { message: pending.message })}
    </span>
  );
}

/** Leftovers with their two decisions; nothing when the list is empty. */
function LeftoverList({
  leftovers,
  testId,
  onChanged,
  compact = false,
}: {
  readonly leftovers: readonly Leftover[];
  readonly testId: string;
  readonly onChanged: () => void;
  /** Rows for what Gitoodo saves by itself (#1812): the buttons beside the text, short words. */
  readonly compact?: boolean;
}) {
  const now = useNow();
  const [confirming, setConfirming] = useState<string | null>(null);
  const { pending, send } = useRequests(onChanged);
  if (leftovers.length === 0) return null;
  return (
    <Card as="ul" className="leftovers" data-testid={testId}>
      {leftovers.map((leftover, index) => {
        const key = leftoverKey(leftover);
        const name = leftoverTitle(leftover);
        const host = leftoverHost(leftover);
        const rowId = `${testId}-${String(index)}`;
        const state = pending[key];
        const queued = state?.kind === "queued";
        const fate = leftoverFate(leftover);
        return (
          <li
            key={key}
            className={compact ? "leftover leftover--compact" : "leftover"}
            data-testid={rowId}
          >
            <div className="leftover__head">
              <span className="leftover__name" title={leftover.path ?? leftover.checkout}>
                {name}
              </span>
              <FateTime leftover={leftover} now={now} />
            </div>
            <p className="leftover__meta">
              <span data-testid={`${rowId}-holds`}>{holdsText(leftover)}</span>
              {leftover.branch && (
                <span className="leftover__branch">
                  {t("hygiene.branch", { branch: leftover.branch })}
                </span>
              )}
              {host !== null && <span>{t("hygiene.onHost", { host })}</span>}
              {leftover.bytes !== undefined && leftover.bytes !== null && leftover.bytes > 0 && (
                <span data-testid={`${rowId}-size`}>{formatBytes(leftover.bytes)}</span>
              )}
            </p>
            {fate.kind === "blocked" && (
              <p className="leftover__why" data-testid={`${rowId}-why`}>
                {t(BLOCKED_TEXT[fate.why])}
              </p>
            )}
            {confirming === key ? (
              <div className="leftover__confirm" role="group" data-testid={`${rowId}-confirm`}>
                <span>{t("hygiene.confirmDiscard", { name })}</span>
                <div className="leftover__actions">
                  <Button
                    variant="secondary"
                    onClick={() => {
                      setConfirming(null);
                    }}
                    data-testid={`${rowId}-confirm-cancel`}
                  >
                    {t("hygiene.cancel")}
                  </Button>
                  <Button
                    variant="primary"
                    onClick={() => {
                      setConfirming(null);
                      send(key, "discard", leftover.id, leftover.host);
                    }}
                    data-testid={`${rowId}-confirm-discard`}
                  >
                    {t("hygiene.confirmDiscardAction")}
                  </Button>
                </div>
              </div>
            ) : (
              <div className="leftover__actions">
                {leftover.can_backup && (
                  <Button
                    variant="secondary"
                    disabled={queued}
                    aria-label={t("hygiene.backupLabel", { name })}
                    onClick={() => {
                      send(key, "backup", leftover.id, leftover.host);
                    }}
                    data-testid={`${rowId}-backup`}
                  >
                    {t(compact ? "hygiene.backupNow" : "hygiene.backup")}
                  </Button>
                )}
                <Button
                  variant="secondary"
                  disabled={queued}
                  aria-label={t("hygiene.discardLabel", { name })}
                  onClick={() => {
                    setConfirming(key);
                  }}
                  data-testid={`${rowId}-discard`}
                >
                  {t("hygiene.discard")}
                </Button>
                {state !== undefined && (
                  <PendingNote
                    pending={state}
                    queued={t("hygiene.queued")}
                    testId={`${rowId}-note`}
                  />
                )}
              </div>
            )}
          </li>
        );
      })}
    </Card>
  );
}

/**
 * "Leftovers" in Settings › Storage (#771, #933), nothing while there are none. Only what needs a
 * decision gets a card with "discard" and "push as backup branch and remove" (#1812); what
 * Gitoodo saves by itself is one folded line with the time the last of it is saved, its compact
 * rows and buttons inside.
 */
export function LeftoverSection({
  leftovers,
  now,
  onChanged,
}: {
  readonly leftovers: readonly Leftover[];
  readonly now: number;
  readonly onChanged: () => void;
}) {
  if (leftovers.length === 0) return null;
  const { decide, auto, autoBy } = groupLeftovers(leftovers);
  const testId = "settings-storage-leftovers";
  return (
    <section className="settings-section" aria-labelledby={`${testId}-title`} data-testid={testId}>
      <SectionHeader title={t("hygiene.boardTitle")} id={`${testId}-title`}>
        {decide.length > 0 && (
          <Chip tone="waiting" data-testid={`${testId}-count`}>
            {tp("hygiene.leftovers", decide.length)}
          </Chip>
        )}
      </SectionHeader>
      {decide.length > 0 && (
        <>
          <p className="settings-switch__hint">{t("hygiene.decideIntro")}</p>
          <LeftoverList leftovers={decide} testId={`${testId}-item`} onChanged={onChanged} />
        </>
      )}
      {autoBy !== null && (
        <details className="leftovers__auto" data-testid={`${testId}-auto`}>
          <summary className="leftovers__auto-summary" data-testid={`${testId}-auto-toggle`}>
            {autoBy > now
              ? tp("hygiene.autoLine", auto.length, { time: formatSoon(autoBy, now) })
              : tp("hygiene.autoLineNext", auto.length)}
          </summary>
          <LeftoverList
            leftovers={auto}
            compact
            testId={`${testId}-auto-item`}
            onChanged={onChanged}
          />
        </details>
      )}
    </section>
  );
}

/** "Clean up now": asks the dispatcher for a cleanup round at once (disk low, #771). */
export function CleanUpButton({
  testId,
  onChanged,
}: {
  readonly testId: string;
  readonly onChanged: () => void;
}) {
  const { pending, send } = useRequests(onChanged);
  const state = pending["reconcile"];
  return (
    <span className="leftover__actions">
      <Button
        variant="secondary"
        disabled={state?.kind === "queued"}
        onClick={() => {
          send("reconcile", "reconcile");
        }}
        data-testid={testId}
      >
        {t("hygiene.cleanUp")}
      </Button>
      {state !== undefined && (
        <PendingNote
          pending={state}
          queued={t("hygiene.cleanUpQueued")}
          testId={`${testId}-note`}
        />
      )}
    </span>
  );
}
