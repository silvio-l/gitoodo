// Agent session per repository (#433, #991): asks which coding agent starts and where it works
// (working copy or a fresh worktree), preselecting the last choices for the repo. Both are compact
// dropdowns; one line under each explains the choice, for the place also its effect and when it
// fits. In the direct
// build the session runs in the app as one of the person's own sessions and the repo's work area
// opens it large; the store builds open the system terminal instead. In the app the person may
// also start a plain shell instead of an agent, "Terminal (no agent)" (#1645); the store builds
// run no session host and leave it out.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import {
  agentSessionAgents,
  agentSessionOpen,
  agentSessionOptions,
  ownSessionList,
  ownSessionStart,
  ownTerminalStart,
  sessionErrorReason,
  sessionKey,
  type AgentChoice,
  type OwnSession,
  type SessionErrorReason,
  type SessionOptions,
} from "../../core/agentSession";
import { AGENT_NAME, stepAgent } from "../../core/aiModels";
import { agentGates } from "../../core/agentUsage";
import { getSettings } from "../../core/api";
import type { AgentKind, SessionWorkspace } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import { gateText } from "../overview/RepoSessions";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import {
  activeSelection,
  announceStarted,
  copyInUse,
  limitOf,
  preselectAgent,
  preselectWorkspace,
  readyChoices,
} from "./ownSessionModel";
import type { SessionTarget } from "./sessionStore";
import { Button } from "../../ui/Button";
import "../dashboard/LabelDialog.css";
import "./AgentSession.css";

export { preselectAgent };

/** The text of each refused session start; the release session shares them. */
export const SESSION_ERROR_KEYS: Readonly<Record<SessionErrorReason, MessageKey>> = {
  no_local_copy: "agentSession.errNoLocalCopy",
  agent_missing: "agentSession.errAgentMissing",
  no_terminal: "agentSession.errNoTerminal",
  worktree_failed: "agentSession.errWorktree",
  script_failed: "agentSession.errStart",
  spawn_failed: "agentSession.errStart",
  no_host: "ownSession.errNoHost",
  host_failed: "ownSession.errHost",
  release_missing: "releaseRun.sessionErrMissing",
  no_target_branch: "agentSession.errNoTargetBranch",
};

/**
 * Why a terminal without an agent (#1645) did not open: the reason where it helps the person
 * (no working copy, no worktree, no session host), otherwise the plain failure.
 */
export function terminalErrorText(err: unknown): string {
  const reason = sessionErrorReason(err);
  if (reason === "agent_missing") return t("ownSession.errNoShell");
  if (
    reason === "no_local_copy" ||
    reason === "worktree_failed" ||
    reason === "no_target_branch" ||
    reason === "no_host" ||
    reason === "host_failed"
  ) {
    return t(SESSION_ERROR_KEYS[reason], { agent: "" });
  }
  return t("ownSession.terminalFailed");
}

const CHOICES: readonly {
  readonly value: SessionWorkspace;
  readonly label: MessageKey;
  readonly hint: MessageKey;
}[] = [
  { value: "local_copy", label: "agentSession.localCopy", hint: "agentSession.localCopyHint" },
  { value: "worktree", label: "agentSession.worktree", hint: "agentSession.worktreeHint" },
];

const ID = "agent-session-dialog";

/** The dropdown value of "Terminal (no agent)"; no agent kind has this name. */
const TERMINAL = "terminal";

/** "Install: <command>", the command in code type and left to right in every language. */
function InstallLine({ command }: { readonly command: string }) {
  const text = t("ownSession.install", { command });
  const at = text.indexOf(command);
  return (
    <span className="agent-session-dialog__install">
      {at < 0 ? (
        text
      ) : (
        <>
          {text.slice(0, at)}
          <code dir="ltr">{command}</code>
          {text.slice(at + command.length)}
        </>
      )}
    </span>
  );
}

/** The dialog's choices; a store build or an older app knows only the ready agents. */
async function loadOptions(): Promise<SessionOptions> {
  try {
    return await agentSessionOptions();
  } catch {
    const found = await agentSessionAgents().catch((): AgentKind[] => []);
    return {
      in_app: false,
      agents: found.map((kind) => ({ kind, installed: true, ready: true, install: "" })),
    };
  }
}

export function AgentSessionDialog({
  target,
  onOpened,
  onClose,
}: {
  readonly target: SessionTarget;
  /** `inApp`: the session runs in the app and its repo page shows it. */
  readonly onOpened: (inApp: boolean) => void;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const { openRepo } = useRouter();
  const [workspace, setWorkspace] = useState<SessionWorkspace>("local_copy");
  const [remembered, setRemembered] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [lastAgent, setLastAgent] = useState<AgentKind | undefined>(undefined);
  const [chatAgent, setChatAgent] = useState<AgentKind>("claude_code");
  /** The person's explicit dropdown pick, kept while it stays offered. */
  const [picked, setPicked] = useState<AgentKind | typeof TERMINAL | null>(null);
  const [choices, setChoices] = useState<readonly AgentChoice[]>([]);
  const [inApp, setInApp] = useState(false);
  const [sessions, setSessions] = useState<readonly OwnSession[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const status = useDispatcherStatus().reply;
  const now = useNow();

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const closeModal = showModalWithOpener(node);
    return closeModal;
  }, []);

  useEffect(() => {
    let live = true;
    const key = sessionKey(target.account, target.repo);
    const load = async () => {
      const [settings, options] = await Promise.all([getSettings(), loadOptions()]);
      const own = options.in_app
        ? await ownSessionList(target.account, target.repo).catch((): OwnSession[] => [])
        : [];
      if (!live) return;
      setChoices(options.agents);
      setInApp(options.in_app);
      setSessions(own);
      setLastAgent(settings.ai?.session?.agents?.[key]);
      setChatAgent(stepAgent(settings.ai, "chat"));
      setLoaded(true);
      const last = settings.ai?.session?.workspaces?.[key];
      setWorkspace(preselectWorkspace(last, own));
      setRemembered(last !== undefined && !copyInUse(own));
    };
    load().catch(() => {
      if (live) {
        setChatAgent("claude_code");
        setLoaded(true);
      }
    });
    return () => {
      live = false;
    };
  }, [target.account, target.repo]);

  // Only agents installed and signed in on this computer appear in the dropdown (#2420).
  const shownAgents = readyChoices(choices, status);
  const readyKinds = shownAgents.map((c) => c.kind);
  // A repository's session only: one focused on an item opens the agent on it.
  const offerTerminal = inApp && target.issue === undefined;
  const selected = loaded
    ? activeSelection({
        ready: readyKinds,
        offerTerminal,
        picked,
        last: lastAgent,
        chat: chatAgent,
      })
    : { plain: false, agent: null };
  const { plain, agent } = selected;
  const agentName = AGENT_NAME[agent ?? "claude_code"];
  const chosen = choices.find((c) => c.kind === agent);
  const install = chosen?.install ?? "";
  const limit = agent === null || plain ? null : limitOf(agentGates(status, now), agent);
  const missing = !plain && inApp && loaded && agent !== null && !readyKinds.includes(agent);

  // One line under the agent dropdown: what the plain shell does.
  const agentHint = plain ? t("ownSession.terminalChoiceHint") : null;
  const showAgentPicker = inApp ? shownAgents.length > 0 || offerTerminal : shownAgents.length > 1;

  const fail = (err: unknown) => {
    setBusy(false);
    const reason = sessionErrorReason(err);
    if (plain) {
      setError(terminalErrorText(err));
      return;
    }
    if (reason === "agent_missing" && install !== "") {
      setError(t("ownSession.errAgentMissing", { agent: agentName, command: install }));
      return;
    }
    setError(
      reason === null
        ? t("agentSession.errUnknown")
        : t(SESSION_ERROR_KEYS[reason], { agent: agentName }),
    );
  };

  const start = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    if (!inApp) {
      agentSessionOpen(
        target.account,
        target.repo,
        workspace,
        target.issue,
        agent ?? undefined,
      ).then(() => {
        onOpened(false);
      }, fail);
      return;
    }
    const started = plain
      ? ownTerminalStart(target.account, target.repo, workspace)
      : ownSessionStart(
          target.account,
          target.repo,
          workspace,
          agent ?? "claude_code",
          target.issue,
        );
    started
      .then((session) => {
        announceStarted(session);
        openRepo(`${session.account}/${session.repo}`);
        onOpened(true);
      })
      .catch(fail);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };

  return (
    <dialog
      ref={dialog}
      className="label-dialog agent-session-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={ID}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t(inApp ? "ownSession.title" : "agentSession.title", {
          repo:
            target.issue === undefined ? target.repo : `${target.repo} #${String(target.issue)}`,
        })}
      </h2>
      <p className="label-dialog__hint" id={`${ids}-intro`}>
        {plain
          ? t("ownSession.terminalIntro")
          : t(inApp ? "ownSession.intro" : "agentSession.intro", { agent: agentName })}
      </p>
      {showAgentPicker && (
        <div className="agent-session-dialog__field" data-testid={`${ID}-agents`}>
          <label className="agent-session-dialog__legend" htmlFor={`${ids}-agent`}>
            {t("agentSession.which")}
          </label>
          <select
            id={`${ids}-agent`}
            className="input agent-session-dialog__select"
            value={plain ? TERMINAL : (agent ?? "")}
            disabled={busy}
            aria-describedby={agentHint === null ? undefined : `${ids}-agent-hint`}
            onChange={(event) => {
              const value = event.target.value;
              setPicked(value === TERMINAL ? TERMINAL : (value as AgentKind));
            }}
            data-testid={`${ID}-agent`}
          >
            {agent === null && !plain && <option value="" disabled />}
            {shownAgents.map(({ kind }) => (
              <option key={kind} value={kind} data-testid={`${ID}-agent-${kind}`}>
                {AGENT_NAME[kind]}
              </option>
            ))}
            {offerTerminal && (
              <option value={TERMINAL} data-testid={`${ID}-agent-terminal`}>
                {t("ownSession.terminalChoice")}
              </option>
            )}
          </select>
          {agentHint !== null && (
            <p
              className="agent-session-dialog__field-hint"
              id={`${ids}-agent-hint`}
              data-testid={`${ID}-agent-hint`}
            >
              {agentHint}
            </p>
          )}
        </div>
      )}
      {missing && (
        <p className="label-dialog__hint" data-testid={`${ID}-agent-hint`}>
          {chosen?.installed === true ? (
            t("assist.agentNotLoggedIn")
          ) : (
            <>
              {t("ownSession.notInstalled")}
              {install !== "" && <InstallLine command={install} />}
            </>
          )}
        </p>
      )}
      {limit !== null && (
        <p className="label-dialog__hint agent-session-dialog__limit" data-testid={`${ID}-limit`}>
          {gateText(limit, now)} {t("ownSession.limit")}
        </p>
      )}
      <div className="agent-session-dialog__field">
        <label className="agent-session-dialog__legend" htmlFor={`${ids}-workspace`}>
          {t(plain ? "ownSession.terminalWhere" : "agentSession.where")}
        </label>
        <select
          id={`${ids}-workspace`}
          className="input agent-session-dialog__select"
          value={workspace}
          disabled={busy}
          aria-describedby={`${ids}-workspace-hint`}
          onChange={(event) => {
            setWorkspace(event.target.value as SessionWorkspace);
          }}
          data-testid={`${ID}-workspace`}
        >
          {CHOICES.map((choice) => (
            <option key={choice.value} value={choice.value} data-testid={`${ID}-${choice.value}`}>
              {t(choice.label)}
            </option>
          ))}
        </select>
        <p
          className="agent-session-dialog__field-hint"
          id={`${ids}-workspace-hint`}
          data-testid={`${ID}-workspace-hint`}
        >
          {t(CHOICES.find((c) => c.value === workspace)?.hint ?? "agentSession.worktreeHint")}
        </p>
      </div>
      {inApp && workspace === "local_copy" && copyInUse(sessions) && (
        <p className="label-dialog__hint" data-testid={`${ID}-copy-busy`}>
          {t("ownSession.copyBusy")}
        </p>
      )}
      {remembered && (
        <p className="label-dialog__hint" data-testid={`${ID}-remembered`}>
          {t("agentSession.remembered")}
        </p>
      )}
      {error !== null && <ErrorBar message={error} testId={`${ID}-error`} />}
      <p className="visually-hidden" role="status">
        {busy ? t(inApp ? "ownSession.starting" : "agentSession.starting") : ""}
      </p>
      <div className="label-dialog__actions">
        <Button variant="secondary" busy={busy} onClick={onClose} data-testid={`${ID}-cancel`}>
          {t("agentSession.cancel")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          disabled={!loaded || missing}
          onClick={start}
          autoFocus
          data-testid={`${ID}-start`}
        >
          {busy
            ? t(inApp ? "ownSession.starting" : "agentSession.starting")
            : t(inApp ? "ownSession.start" : "agentSession.start")}
        </Button>
      </div>
    </dialog>
  );
}
