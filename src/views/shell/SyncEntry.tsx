import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { formatAge, formatDateTime, t } from "../../i18n";
import { changeState, clock, lastSyncAt, nextSyncIn, roughSeconds } from "../../state/nextSync";
import { refreshNextSync, useNextSync } from "../../state/nextSyncStore";
import { useNow, useSync } from "../../state/sync";
import "./SyncEntry.css";

/** "Greift in ~40 s" / "~2 Min." / "Greift gleich" for a change that waits for the classifier. */
export function takesEffectText(inMs: number | null): string {
  if (inMs === null) return t("startDialog.takesEffectSoon");
  const seconds = roughSeconds(inMs);
  return seconds < 120
    ? t("startDialog.takesEffectSeconds", { seconds })
    : t("startDialog.takesEffectMinutes", { minutes: Math.round(seconds / 60) });
}

/**
 * The status bar's sync entry once everything is loaded (docs/startup.md, "Next sync"): "Synced
 * 2 min ago", or, while a change the user just made waits for the classifier, when it takes
 * effect. The countdown to the next sync and "Sync now" stay on demand: in the tooltip and in the
 * small popover a click opens.
 */
export function SyncEntry({
  at,
  orchestrator,
}: {
  /** Epoch ms of the last sync shown. */
  readonly at: number;
  /** Only the orchestrator has a classifier with a poll clock. */
  readonly orchestrator: boolean;
}) {
  const { requestSync } = useSync();
  const { times, changeAt } = useNextSync(orchestrator);
  const [open, setOpen] = useState(false);
  // A second tick while something may count down on screen.
  const now = useNow(open || changeAt !== null ? 1_000 : 30_000);
  const change = changeState(times, changeAt, now);
  const next = nextSyncIn(times, now);
  const synced = lastSyncAt(at, times);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onPointer = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (panel.current?.contains(target) === true || button.current?.contains(target) === true) {
        return;
      }
      setOpen(false);
    };
    // Escape closes the panel wherever the focus is, as it does inside it.
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
    };
    window.addEventListener("pointerdown", onPointer);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", onPointer);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const nextText =
    times === null || times === undefined
      ? null
      : next === null
        ? t("startDialog.nextSyncRunning")
        : t("startDialog.nextSyncIn", { time: clock(next) });
  const exact = t("shell.syncedAt", { time: formatDateTime(synced) });
  const pending = change.kind === "pending";
  const label = pending
    ? takesEffectText(change.inMs)
    : t("shell.syncedAgo", { age: formatAge(Math.max(0, now - synced)) });
  const tooltip = [
    exact,
    pending ? t("startDialog.takesEffectHint") : null,
    nextText,
    t("startDialog.syncNow"),
  ]
    .filter((part) => part !== null)
    .join(" · ");

  const onPanelKey = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    setOpen(false);
    button.current?.focus();
  };

  return (
    <span
      className="sync-entry"
      data-testid="shell-last-sync"
      data-pending={pending || undefined}
      onBlur={(event) => {
        // Tab past the panel closes it, as in the limits popover (#1161): left open, it covered
        // the page's control that then had the focus.
        const next = event.relatedTarget;
        if (open && next instanceof Node && !event.currentTarget.contains(next)) {
          setOpen(false);
        }
      }}
    >
      <button
        ref={button}
        type="button"
        className="sync-entry__button"
        title={tooltip}
        aria-expanded={open}
        aria-controls={open ? "sync-entry-panel" : undefined}
        onClick={() => {
          setOpen((was) => !was);
          refreshNextSync();
        }}
        data-testid="shell-sync-entry"
      >
        <time dateTime={new Date(synced).toISOString()}>{label}</time>
      </button>
      {pending && (
        <span className="visually-hidden" role="status">
          {label}
        </span>
      )}
      {open && (
        <div
          ref={panel}
          id="sync-entry-panel"
          className="sync-entry__panel"
          role="dialog"
          aria-label={exact}
          onKeyDown={onPanelKey}
          data-testid="shell-sync-panel"
        >
          <p className="sync-entry__line">{exact}</p>
          {pending && <p className="sync-entry__line">{t("startDialog.takesEffectHint")}</p>}
          {nextText !== null && (
            <p className="sync-entry__line sync-entry__next" data-testid="shell-next-sync">
              {nextText}
            </p>
          )}
          <button
            type="button"
            className="sync-entry__now"
            onClick={() => {
              requestSync();
              refreshNextSync();
              setOpen(false);
              button.current?.focus();
            }}
            data-testid="shell-sync-now"
          >
            {t("startDialog.syncNow")}
          </button>
        </div>
      )}
    </span>
  );
}
