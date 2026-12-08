// The person's own sessions in one repository (#991): live tiles leading the workers' grid
// (#2726), set apart by a person mark and their wording. The dispatcher never sees them; this list reads them from the
// app (`own_session_list`). A click opens one large, where the person types to the agent and can
// close it; closing asks first when the session's folder holds changes. A worktree session whose
// agent is gone and whose worktree holds work shows as kept, with "Clean up…" (open the folder,
// push the branch, back it up or discard it); a clean one is gone by then. A session an app update
// cut off from the local network (macOS, its host still ran the replaced program) says so on its
// tile and offers to reconnect it: its agent starts again under a new host, resuming.

import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  ownSessionCleanup,
  ownSessionClose,
  ownSessionList,
  ownSessionReconnect,
  type CleanupAction,
  type OwnSession,
} from "../../core/agentSession";
import { AGENT_NAME } from "../../core/aiModels";
import { formatBytes, formatElapsed, t } from "../../i18n";
import { AgentIcon } from "../../ui/AgentIcon";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { isFinal, type SessionStatus } from "../dashboard/terminal";
import { TerminalView } from "../dashboard/TerminalView";
import { previewText, TilePreview, useEverShown, useOnScreen } from "../dashboard/WorkerTile";
import type { OwnGrid } from "../dashboard/WorkerDashboard";
import {
  cleanupProgress,
  holdsText,
  sessionOrder,
  startedVersion,
  subscribeStarted,
  takeStarted,
} from "./ownSessionModel";
import "../dashboard/LabelDialog.css";
import "../dashboard/WorkerDashboard.css";
import "./AgentSession.css";

/** How often the list is read: a session that ended shows so within a few seconds. */
const POLL_MS = 3000;

/** The agent of a session, "Terminal" for a plain shell, `null` for a leftover worktree. */
function whoOf(session: OwnSession): string | null {
  if (session.agent !== null) return AGENT_NAME[session.agent];
  return session.terminal === true ? t("ownSession.terminal") : null;
}

/** The mark of a session: the agent's own, a terminal for a plain shell. */
function SessionMark({ session }: { readonly session: OwnSession }) {
  if (session.agent !== null) return <AgentIcon agent={session.agent} decorative />;
  return session.terminal === true ? <Icon name="terminal" /> : null;
}

/**
 * What the session is for and where it works, e.g. "Claude Code · #12 · Worktree gitoodo/session-…".
 * The issue and the release come before the place: a worktree's long branch name is what the
 * clamped header cuts, never the version (#1146).
 */
function sessionLine(session: OwnSession): string {
  const where =
    session.workspace !== "local_copy" && session.branch !== null
      ? t("ownSession.inWorktree", { branch: session.branch })
      : t("ownSession.inCopy");
  const who = whoOf(session);
  const parts = who === null ? [] : [who];
  if (session.issue !== null) {
    parts.push(`#${String(session.issue)}`);
  }
  if (session.release != null) {
    parts.push(t("ownSession.release", { title: session.release.title }));
  }
  parts.push(where);
  return parts.join(" · ");
}

/** The name of a kept worktree in the cleanup texts: its branch, else "Your session". */
function keptName(session: OwnSession): string {
  return session.branch ?? t("ownSession.label");
}

export function OwnSessions({
  account,
  repo,
  now,
  onZoom,
  resetRequest = 0,
  children,
}: {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  readonly now: number;
  /** Told when a session opens large or closes again. */
  readonly onZoom: (zoomed: boolean) => void;
  /** Changes when the page is opened again from the navigation: the zoom closes (#947). */
  readonly resetRequest?: number | undefined;
  /** Draws the grid the tiles go into; not called while a session is open large. */
  readonly children: (own: OwnGrid) => ReactNode;
}) {
  const [sessions, setSessions] = useState<readonly OwnSession[]>([]);
  const [zoomed, setZoomed] = useState<string | null>(null);
  const [resetSeen, setResetSeen] = useState(resetRequest);
  if (resetSeen !== resetRequest) {
    setResetSeen(resetRequest);
    setZoomed(null);
  }
  const [asking, setAsking] = useState<string | null>(null);
  const [closing, setClosing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [cleaning, setCleaning] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [reconnecting, setReconnecting] = useState<string | null>(null);
  const returnTo = useRef<string | null>(null);
  const started = useSyncExternalStore(subscribeStarted, startedVersion);
  const repoKey = `${account}/${repo}`;

  const reload = useCallback(() => {
    return ownSessionList(account, repo).then(
      (list) => {
        setSessions(list);
        return list;
      },
      (): readonly OwnSession[] => [],
    );
  }, [account, repo]);

  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = () => {
      void reload().finally(() => {
        if (live) timer = setTimeout(poll, POLL_MS);
      });
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [reload]);

  // A session started from the dialog opens large as soon as this page shows it.
  useEffect(() => {
    const id = takeStarted(repoKey);
    if (id === null) return;
    void reload().then(() => {
      setZoomed(id);
    });
  }, [started, repoKey, reload]);

  // Only a session with its agent opens large; one that became kept meanwhile shows as a tile.
  const open = zoomed === null ? null : (sessions.find((s) => s.id === zoomed && !s.kept) ?? null);
  const isOpen = open !== null;
  useEffect(() => {
    onZoom(isOpen);
  }, [isOpen, onZoom]);

  useEffect(
    () => () => {
      onZoom(false);
    },
    [onZoom],
  );

  // Back from the zoom: the tile that was open gets the focus again.
  useEffect(() => {
    if (zoomed !== null || returnTo.current === null) return;
    document
      .querySelector<HTMLElement>(`[data-grid-key="${CSS.escape(`own:${returnTo.current}`)}"]`)
      ?.focus();
    returnTo.current = null;
  }, [zoomed]);

  const close = (id: string, confirmed: boolean) => {
    if (closing) return;
    setClosing(true);
    setError(null);
    ownSessionClose(id, confirmed)
      .then((reply) => {
        if (reply.unsaved) {
          setAsking(id);
          return;
        }
        setAsking(null);
        if (zoomed === id) setZoomed(null);
        // A kept worktree stays in the list with "Clean up…".
        if (!reply.kept) setSessions((list) => list.filter((s) => s.id !== id));
        void reload();
      })
      .catch(() => {
        setAsking(null);
        setError(t("ownSession.closeFailed"));
      })
      .finally(() => {
        setClosing(false);
      });
  };

  const reconnect = (id: string) => {
    if (reconnecting !== null) return;
    setReconnecting(id);
    setError(null);
    ownSessionReconnect(id)
      .then((session) => {
        // The new session takes the old one's place, also when it is open large.
        setSessions((list) => list.map((s) => (s.id === id ? session : s)));
        setZoomed((current) => (current === id ? session.id : current));
        void reload();
      })
      .catch(() => {
        // The core text stays in the log: it can carry paths.
        setError(t("ownSession.reconnectFailed"));
      })
      .finally(() => {
        setReconnecting(null);
      });
  };

  const cleanup = (session: OwnSession, action: CleanupAction) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    ownSessionCleanup(session.id, action)
      .then((reply) => {
        if (reply.removed) {
          setCleaning(null);
          setSessions((list) => list.filter((s) => s.id !== session.id));
        }
        if (reply.pushed !== null) setNotice(t("ownSession.pushed", { branch: reply.pushed }));
        void reload();
      })
      .catch(() => {
        // The core text stays in the log: it can carry paths and server details.
        setError(t("ownSession.cleanupFailed"));
      })
      .finally(() => {
        setBusy(false);
      });
  };

  if (open !== null) {
    return (
      <div className="wdash wdash--zoom" data-testid="own-session-zoom">
        <TerminalView
          key={open.key}
          issueKey={open.key}
          agent={open.agent}
          shell={open.terminal === true}
          label={t("ownSession.label")}
          title={sessionLine(open)}
          meta={
            <p className="wdash__zoom-meta" data-testid="own-session-zoom-meta">
              <SessionMark session={open} />
              {formatElapsed(Math.max(0, now - open.started_at))}
            </p>
          }
          actions={
            <>
              {(open.network_lost === true || open.detached === true) && (
                <Button
                  variant="primary"
                  busy={reconnecting === open.id}
                  onClick={() => {
                    reconnect(open.id);
                  }}
                  data-testid="own-session-reconnect"
                >
                  {reconnecting === open.id
                    ? t("ownSession.reconnecting")
                    : t("ownSession.reconnect")}
                </Button>
              )}
              <Button
                variant="secondary"
                busy={closing}
                onClick={() => {
                  close(open.id, false);
                }}
                data-testid="own-session-close"
              >
                {closing ? t("ownSession.closing") : t("ownSession.close")}
              </Button>
            </>
          }
          backLabel={t("workers.backSessions")}
          fill
          autoFocus
          onClose={() => {
            returnTo.current = open.id;
            setZoomed(null);
          }}
        />
        {open.detached === true ? (
          <p className="own-network" role="status" data-testid="own-session-detached">
            {t("ownSession.detached")}
          </p>
        ) : (
          open.network_lost === true && (
            <p className="own-network" role="status" data-testid="own-session-network-lost">
              {t("ownSession.networkLost")}
            </p>
          )
        )}
        {open.holds_rename === true && (
          <p className="own-rename" role="status" data-testid="own-session-holds-rename">
            {t("ownSession.holdsRename", { name: open.repo })}
          </p>
        )}
        {error !== null && <ErrorBar message={error} testId="own-session-error" />}
        {asking !== null && (
          <ConfirmClose
            busy={closing}
            onConfirm={() => {
              close(asking, true);
            }}
            onCancel={() => {
              setAsking(null);
            }}
          />
        )}
      </div>
    );
  }

  const cleaningSession =
    cleaning === null ? null : (sessions.find((s) => s.id === cleaning && s.kept) ?? null);
  const tiles = sessionOrder(sessions).map((session) => ({
    id: `own:${session.id}`,
    render: (tabbable: boolean) =>
      session.kept ? (
        <KeptTile
          session={session}
          now={now}
          tabbable={tabbable}
          onCleanUp={() => {
            setError(null);
            setCleaning(session.id);
          }}
        />
      ) : (
        <OwnTile
          session={session}
          now={now}
          tabbable={tabbable}
          onOpen={() => {
            setZoomed(session.id);
          }}
          reconnecting={reconnecting === session.id}
          onReconnect={() => {
            reconnect(session.id);
          }}
          closing={closing}
          onEnd={() => {
            // Large, so a session with changes can ask before it closes.
            setZoomed(session.id);
            close(session.id, false);
          }}
        />
      ),
  }));
  const extra = (
    <>
      {error !== null && cleaningSession === null && (
        <ErrorBar message={error} testId="own-session-error" />
      )}
      <p className="own-sessions__notice" role="status" data-testid="own-session-notice">
        {notice ?? ""}
      </p>
      {cleaningSession !== null && (
        <CleanupDialog
          session={cleaningSession}
          busy={busy}
          error={error}
          onAction={(action) => {
            cleanup(cleaningSession, action);
          }}
          onClose={() => {
            setCleaning(null);
            setError(null);
          }}
        />
      )}
    </>
  );
  return children({ tiles, extra });
}

/** The line saying Gitoodo removed the idle worktree's build output, if it did. */
function BuildCleared({ session }: { readonly session: OwnSession }) {
  const bytes = session.build_cleared;
  if (bytes == null || bytes <= 0) return null;
  return (
    <span className="own-build-cleared" data-testid={`own-session-build-cleared-${session.id}`}>
      {t("ownSession.buildCleared", { size: formatBytes(bytes) })}
    </span>
  );
}

/** A kept session worktree: its agent is gone, its work stays until the person cleans it up. */
function KeptTile({
  session,
  now,
  tabbable,
  onCleanUp,
}: {
  readonly session: OwnSession;
  readonly now: number;
  readonly tabbable: boolean;
  readonly onCleanUp: () => void;
}) {
  // The branch shows on its own line below, so the title names only the agent and the issue.
  const issue = session.issue === null ? "" : ` · #${String(session.issue)}`;
  const release =
    session.release == null
      ? ""
      : ` · ${t("ownSession.release", { title: session.release.title })}`;
  const who = whoOf(session);
  const line = who === null ? t("ownSession.leftover") : `${who}${issue}${release}`;
  const name = keptName(session);
  return (
    <li
      className="wtile wtile--own wtile--ended wtile--kept"
      data-testid={`own-session-${session.id}`}
    >
      <div className="wtile__open own-kept">
        <span className="wtile__head">
          <span className="wtile__own-mark" aria-hidden="true">
            <Icon name="owner" />
          </span>
          <span className="wtile__own-label">{t("ownSession.label")}</span>
          <span className="wtile__state wtile__state--ended">
            <span className="wtile__state-mark" aria-hidden="true" />
            {t("ownSession.stateKept")}
          </span>
        </span>
        <span className="wtile__title" title={line}>
          {line}
        </span>
        <span className="wtile__meta">
          {(session.agent !== null || session.terminal === true) && (
            <span>
              <SessionMark session={session} />
            </span>
          )}
          <span>{formatElapsed(Math.max(0, now - session.started_at))}</span>
        </span>
        <span className="own-kept__branch" id={`own-kept-${session.id}-branch`} title={name}>
          <bdi dir="ltr">{name}</bdi>
        </span>
        <span
          className="own-kept__holds"
          id={`own-kept-${session.id}-holds`}
          data-testid={`own-session-holds-${session.id}`}
        >
          {holdsText(session)}
        </span>
        <BuildCleared session={session} />
        <span className="own-kept__actions">
          <Button
            tabIndex={tabbable ? 0 : -1}
            data-grid-key={`own:${session.id}`}
            variant="secondary"
            aria-describedby={`own-kept-${session.id}-branch own-kept-${session.id}-holds`}
            onClick={onCleanUp}
            data-testid={`own-session-cleanup-${session.id}`}
          >
            {t("ownSession.cleanUp")}
          </Button>
        </span>
      </div>
    </li>
  );
}

const CLEANUP_CHOICES: readonly {
  readonly action: Exclude<CleanupAction, "discard">;
  readonly label: "ownSession.openFolder" | "ownSession.push" | "hygiene.backup";
  readonly hint: "ownSession.openFolderHint" | "ownSession.pushHint" | "ownSession.backupHint";
}[] = [
  { action: "open", label: "ownSession.openFolder", hint: "ownSession.openFolderHint" },
  { action: "push", label: "ownSession.push", hint: "ownSession.pushHint" },
  { action: "backup", label: "hygiene.backup", hint: "ownSession.backupHint" },
];

/** "Clean up…": the four choices for a kept worktree; discarding asks once more. */
function CleanupDialog({
  session,
  busy,
  error,
  onAction,
  onClose,
}: {
  readonly session: OwnSession;
  readonly busy: boolean;
  readonly error: string | null;
  readonly onAction: (action: CleanupAction) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [confirming, setConfirming] = useState(false);
  // The choice that runs: its button and the status line say so, a push can take a while.
  const [running, setRunning] = useState<CleanupAction | null>(null);
  const name = keptName(session);
  const switched =
    session.holds?.switched_to != null && session.holds.switched_to !== session.branch
      ? session.holds.switched_to
      : null;
  const act = (action: CleanupAction) => {
    setRunning(action);
    onAction(action);
  };
  const progress = busy ? cleanupProgress(running) : "";
  // The agent may have switched the worktree to another branch: that one gets pushed.
  const branch = session.holds?.switched_to ?? session.branch ?? name;
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  const cancel = () => {
    if (busy) return;
    if (confirming) setConfirming(false);
    else onClose();
  };
  return (
    <dialog
      ref={dialog}
      className="label-dialog own-cleanup"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        cancel();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        cancel();
      }}
      data-testid="own-session-cleanup"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        <bdi>{t("ownSession.cleanupTitle", { name })}</bdi>
      </h2>
      <p className="label-dialog__hint" id={`${ids}-text`}>
        {confirming ? t("hygiene.confirmDiscard", { name }) : t("ownSession.cleanupIntro")}
      </p>
      {!confirming && (
        <>
          <p className="own-cleanup__holds">{holdsText(session)}</p>
          {switched !== null && (
            <p
              className="own-cleanup__hint own-cleanup__switched"
              data-testid="own-session-cleanup-switched"
            >
              <bdi>{t("ownSession.switchedTo", { branch: switched })}</bdi>
            </p>
          )}
          <ul className="own-cleanup__choices">
            {CLEANUP_CHOICES.map((choice) => (
              <li key={choice.action} className="own-cleanup__choice">
                <Button
                  variant="secondary"
                  busy={busy}
                  onClick={() => {
                    act(choice.action);
                  }}
                  className={busy && running === choice.action ? "own-cleanup__running" : undefined}
                  data-testid={`own-session-cleanup-${choice.action}`}
                >
                  {busy && running === choice.action ? t("ownSession.working") : t(choice.label)}
                </Button>
                <span className="own-cleanup__hint">{t(choice.hint, { branch })}</span>
              </li>
            ))}
            <li className="own-cleanup__choice">
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  setConfirming(true);
                }}
                data-testid="own-session-cleanup-discard"
              >
                {t("hygiene.discard")}
              </Button>
              <span className="own-cleanup__hint">{t("ownSession.discardHint")}</span>
            </li>
          </ul>
        </>
      )}
      {error !== null && <ErrorBar message={error} testId="own-session-cleanup-error" />}
      <p className="own-cleanup__status" role="status" data-testid="own-session-cleanup-status">
        {progress}
      </p>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={cancel}
          autoFocus
          data-testid="own-session-cleanup-cancel"
        >
          {t("ownSession.cancel")}
        </Button>
        {confirming && (
          <Button
            variant="primary"
            busy={busy}
            onClick={() => {
              act("discard");
            }}
            data-testid="own-session-cleanup-confirm-discard"
          >
            {busy ? t("ownSession.working") : t("hygiene.confirmDiscardAction")}
          </Button>
        )}
      </div>
    </dialog>
  );
}

function OwnTile({
  session,
  now,
  tabbable,
  onOpen,
  reconnecting,
  onReconnect,
  closing,
  onEnd,
}: {
  readonly session: OwnSession;
  readonly now: number;
  readonly tabbable: boolean;
  readonly onOpen: () => void;
  readonly reconnecting: boolean;
  readonly onReconnect: () => void;
  readonly closing: boolean;
  /** Closes the session, so a folder a repository rename waits for can follow (#2527). */
  readonly onEnd: () => void;
}) {
  const item = useRef<HTMLLIElement>(null);
  const onScreen = useOnScreen(item);
  const previewed = useEverShown(onScreen);
  const [status, setStatus] = useState<SessionStatus>({ kind: "connecting" });
  const [lines, setLines] = useState<readonly string[]>([]);
  // Disconnected (#2582): its host runs on, but the terminal cannot reach it.
  const detached = session.detached === true && !session.ended;
  const ended = !detached && (session.ended || isFinal(status));
  const elapsed = formatElapsed(Math.max(0, now - session.started_at));
  const line = sessionLine(session);
  const state = detached
    ? t("ownSession.stateDetached")
    : ended
      ? t("ownSession.stateEnded")
      : t("ownSession.stateYours");
  const stateKind = detached ? "detached" : ended ? "ended" : "own";
  const linesId = `own-lines-${session.id}`;
  const networkId = `own-network-${session.id}`;
  const networkLost = (session.network_lost === true || detached) && !ended;
  const renameId = `own-rename-${session.id}`;
  const holdsRename = session.holds_rename === true && !ended;
  return (
    <li
      ref={item}
      className={`wtile wtile--own${ended ? " wtile--ended" : ""}`}
      data-testid={`own-session-${session.id}`}
    >
      <button
        type="button"
        className="wtile__open"
        tabIndex={tabbable ? 0 : -1}
        data-grid-key={`own:${session.id}`}
        aria-label={[t("ownSession.label"), line, state, elapsed].join(", ")}
        aria-describedby={previewText(lines, previewed) === "" ? undefined : linesId}
        title={t("workers.zoomHint")}
        onClick={onOpen}
        data-testid={`own-session-open-${session.id}`}
      >
        <span className="wtile__head">
          <span className="wtile__own-mark" aria-hidden="true">
            <Icon name="owner" />
          </span>
          <span className="wtile__own-label">{t("ownSession.label")}</span>
          <span className={`wtile__state wtile__state--${stateKind}`}>
            <span className="wtile__state-mark" aria-hidden="true" />
            {state}
          </span>
        </span>
        <span className="wtile__title" title={line}>
          {line}
        </span>
        <span className="wtile__meta">
          <span>
            <SessionMark session={session} />
          </span>
          <span>{elapsed}</span>
        </span>
      </button>
      {networkLost && (
        <div
          className="own-network own-network--tile"
          data-testid={`own-session-${detached ? "detached" : "network-lost"}-${session.id}`}
        >
          <p className="own-network__text" id={networkId}>
            {detached ? t("ownSession.detached") : t("ownSession.networkLost")}
          </p>
          <Button
            variant="secondary"
            busy={reconnecting}
            aria-describedby={networkId}
            onClick={onReconnect}
            data-testid={`own-session-reconnect-${session.id}`}
          >
            {reconnecting ? t("ownSession.reconnecting") : t("ownSession.reconnect")}
          </Button>
        </div>
      )}
      {holdsRename && (
        <div
          className="own-rename own-network--tile"
          data-testid={`own-session-holds-rename-${session.id}`}
        >
          <p className="own-network__text" id={renameId}>
            {t("ownSession.holdsRename", { name: session.repo })}
          </p>
          <Button
            variant="secondary"
            busy={closing}
            aria-describedby={renameId}
            onClick={onEnd}
            data-testid={`own-session-end-${session.id}`}
          >
            {closing ? t("ownSession.closing") : t("ownSession.close")}
          </Button>
        </div>
      )}
      <BuildCleared session={session} />
      {onScreen ? (
        <TilePreview issueKey={session.key} onLines={setLines} onStatus={setStatus} />
      ) : (
        <div className="wtile__preview" aria-hidden="true" />
      )}
      <p id={linesId} className="visually-hidden">
        {previewText(lines, previewed)}
      </p>
    </li>
  );
}

function ConfirmClose({
  busy,
  onConfirm,
  onCancel,
}: {
  readonly busy: boolean;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  return (
    <dialog
      ref={dialog}
      className="label-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onCancel();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        if (!busy) onCancel();
      }}
      data-testid="own-session-confirm"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("ownSession.confirmTitle")}
      </h2>
      <p className="label-dialog__hint" id={`${ids}-text`}>
        {t("ownSession.confirmText")}
      </p>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onCancel}
          autoFocus
          data-testid="own-session-confirm-cancel"
        >
          {t("ownSession.cancel")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          onClick={onConfirm}
          data-testid="own-session-confirm-close"
        >
          {t("ownSession.confirm")}
        </Button>
      </div>
    </dialog>
  );
}
