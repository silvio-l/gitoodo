import { useId } from "react";
import { Button } from "./Button";
import { Icon } from "./Icon";
import { Lockup } from "./Logo";
import { NeedsYouMark } from "./NeedsYouMark";
import { titleWhenTruncated } from "./truncation";
import "./Header.css";

/** The shape of each overall state besides "needs you" (#1064). */
const OVERALL_ICON = { ok: "check", halted: "stop", paused: "pause" } as const;

/**
 * Popover header: the same lockup on every view, so the top of the window never changes; each
 * view names itself in its own heading. The lockup is a second way to the start page (`home`),
 * named by `home.label`; the navigation's first entry is the first. Then sync status and button, the status
 * overview with its hint while a part fails (#519), detach or attach the window, settings; before
 * sync the way to the phone access (#1836). Counts
 * live on the tabs only, so every number appears once (#84). Texts come from the caller so the
 * component stays free of the catalogue.
 * `syncing` is the calm, debounced indicator; `busy` is the raw state that blocks a second sync.
 */
export function Header({
  home,
  syncing,
  busy,
  syncLabel,
  syncingLabel,
  syncNote = null,
  settingsLabel,
  detached,
  windowLabel,
  onSync,
  onSettings,
  onToggleWindow,
  statusLabel,
  statusHint,
  statusCount,
  onStatus,
  overall = null,
  stop = null,
  phone = null,
}: {
  /** The way to the start page behind the lockup: its accessible name and what a click does. */
  readonly home: {
    readonly label: string;
    readonly onOpen: () => void;
  };
  readonly syncing: boolean;
  readonly busy: boolean;
  readonly syncLabel: string;
  readonly syncingLabel: string;
  /** What a finished sync found, e.g. "1 neues Repo"; shown while no sync runs. */
  readonly syncNote?: string | null;
  readonly settingsLabel: string;
  /** The window is detached: the window button brings it back to the tray icon. */
  readonly detached: boolean;
  readonly windowLabel: string;
  readonly onSync: () => void;
  readonly onSettings: () => void;
  /** Docks or detaches the window; absent with the regular window, which has no such button. */
  readonly onToggleWindow?: (() => void) | undefined;
  /** Name of the status overview button (#519). */
  readonly statusLabel: string;
  /** Visible hint while a part of the app fails; `null` while everything is healthy. */
  readonly statusHint: string | null;
  /** Number behind `statusHint`; a narrow title bar shows it instead of the clipped hint. */
  readonly statusCount?: number;
  readonly onStatus: () => void;
  /**
   * The emergency stop (orchestrator mode only): a labelled button, "Stop all" while work may
   * run, "Resume" while everything is stopped. The state shows in text and icon, not colour only.
   */
  /**
   * The overall state (#878): everything runs, N things need the user, or everything is stopped.
   * A click goes to what needs the user. `null` while the first counts are not in.
   */
  readonly overall?: {
    readonly kind: "ok" | "needs" | "halted" | "paused";
    readonly label: string;
    readonly hint: string;
    readonly onOpen: () => void;
  } | null;
  readonly stop?: {
    readonly halted: boolean;
    readonly label: string;
    readonly hint: string;
    readonly disabled: boolean;
    readonly onToggle: () => void;
  } | null;
  /**
   * The way to the phone access (#1836): pairs a phone while none is paired, else opens its page.
   * `label` names the state; `null` where the phone access is not available.
   */
  readonly phone?: {
    readonly label: string;
    readonly onOpen: () => void;
  } | null;
}) {
  const overallHintId = useId();
  return (
    <header className="header" data-tauri-drag-region="deep" data-testid="shell-header">
      <h1 className="header__title" data-testid="shell-title">
        {/* The wordmark names the app; inside the button it is decorative (DESIGN.md, Brand). */}
        <button
          type="button"
          className="header__home"
          aria-label={home.label}
          title={home.label}
          onClick={home.onOpen}
          data-testid="shell-home"
        >
          <Lockup height={22} />
        </button>
      </h1>
      <span
        className="header__status"
        aria-live="polite"
        onPointerEnter={(event) => {
          const box = event.currentTarget;
          box.title = titleWhenTruncated(box, box.textContent);
        }}
        data-testid="shell-sync-status"
      >
        {syncing ? syncingLabel : (syncNote ?? "")}
      </span>
      {overall !== null && (
        <>
          <button
            type="button"
            className={`header__overall header__overall--${overall.kind}`}
            title={overall.hint}
            // The hint names what the number is made of (#1043); a tooltip alone never reaches
            // screen readers, so the button carries it as its description too.
            aria-describedby={overallHintId}
            onClick={overall.onOpen}
            data-kind={overall.kind}
            data-testid="shell-overall"
          >
            {/* Each state has its own shape, so it reads without colour and under forced colours
                (#1064): "needs you" the app's one mark (#919), running a tick, stopped a square,
                paused two bars. */}
            {overall.kind === "needs" ? (
              <NeedsYouMark />
            ) : (
              <span className="header__overall-icon" aria-hidden="true">
                <Icon name={OVERALL_ICON[overall.kind]} />
              </span>
            )}
            <span className="header__overall-label">{overall.label}</span>
          </button>
          {/* Outside the button, so it describes the button without becoming part of its name. */}
          <span id={overallHintId} className="visually-hidden">
            {overall.hint}
          </span>
        </>
      )}
      {stop !== null && (
        // The app's button like the banner's "Resume" (#1107): ink while everything is stopped,
        // outlined in the danger tone while work may run.
        <Button
          variant={stop.halted ? "primary" : "secondary"}
          className={`header__stop${stop.halted ? " header__stop--halted" : ""}`}
          title={stop.hint}
          aria-keyshortcuts="Meta+Shift+H Control+Shift+H"
          aria-disabled={stop.disabled}
          onClick={() => {
            if (!stop.disabled) stop.onToggle();
          }}
          data-halted={stop.halted}
          data-testid="shell-halt"
        >
          <Icon name={stop.halted ? "play" : "stop"} />
          <span className="header__stop-label">{stop.label}</span>
        </Button>
      )}
      {phone !== null && (
        <button
          type="button"
          className="header__action"
          aria-label={phone.label}
          title={phone.label}
          onClick={phone.onOpen}
          data-testid="shell-phone"
        >
          <Icon name="phone" />
        </button>
      )}
      <button
        type="button"
        className={`header__action${syncing ? " header__action--spinning" : ""}`}
        aria-label={syncLabel}
        title={syncLabel}
        aria-disabled={busy}
        aria-busy={syncing}
        data-syncing={syncing}
        onClick={() => {
          if (!busy) onSync();
        }}
        data-testid="shell-sync"
      >
        <Icon name="sync" />
      </button>
      <button
        type="button"
        className={`header__action${statusHint === null ? "" : " header__action--hint"}`}
        aria-label={statusHint === null ? statusLabel : `${statusLabel}: ${statusHint}`}
        title={statusHint ?? statusLabel}
        aria-haspopup="dialog"
        onClick={onStatus}
        data-testid="shell-status"
      >
        <Icon name="health" />
        {statusHint !== null && (
          <span className="header__hint" aria-hidden="true" data-testid="shell-status-hint">
            {statusHint}
          </span>
        )}
        {statusHint !== null && statusCount !== undefined && (
          <span className="header__hint-count" aria-hidden="true">
            {statusCount}
          </span>
        )}
      </button>
      {onToggleWindow !== undefined && (
        <button
          type="button"
          className="header__action"
          aria-label={windowLabel}
          title={windowLabel}
          aria-keyshortcuts="Meta+Shift+D Control+Shift+D"
          onClick={onToggleWindow}
          data-testid={detached ? "shell-attach" : "shell-detach"}
        >
          <Icon name={detached ? "attach" : "detach"} />
        </button>
      )}
      <button
        type="button"
        className="header__action"
        aria-label={settingsLabel}
        title={settingsLabel}
        onClick={onSettings}
        data-testid="shell-settings"
      >
        <Icon name="settings" />
      </button>
    </header>
  );
}
