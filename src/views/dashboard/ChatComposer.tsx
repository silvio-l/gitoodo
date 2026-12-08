// Composer of the orchestrator chat with typed triggers (#432): `/` commands, `#` issues and
// pull requests, `@` repositories and files, and an overview on `?`. Suggestions come from data the
// app already holds; the only fetch is the cached file list of a working copy (no network).

import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { repoFiles } from "../../core/api";
import { hostsList } from "../../core/hostsApi";
import type { IssueState } from "../../core/types";
import { track } from "../../core/usage";
import { t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { SCOPE_ALL } from "./chat";
import { sendChat, setChatScope, useChatScope } from "./chatStore";
import {
  applySuggestion,
  commandMessage,
  COMMANDS,
  commandSection,
  expandReferences,
  filesNeeded,
  findReferences,
  lookupRepo,
  parseCommand,
  parseTrigger,
  reposFromSnapshots,
  SCOPE_ALL_ARG,
  suggestionsFor,
  type AgentCommand,
  type CommandSection,
  type Reference,
  type RepoFileList,
  type Suggestion,
  type Trigger,
} from "./triggers";
import { Icon, type IconName } from "../../ui/Icon";
import { ARG_TEXT, COMMAND_TEXT } from "./commandText";
import { PromptButton } from "../prompts/PromptButton";
import { insertText } from "../prompts/promptModel";

/** One glyph per Gitoodo command, so the list scans by shape; agent commands share one. */
const COMMAND_ICON: Readonly<Record<string, IconName>> = {
  status: "overview",
  doctor: "health",
  release: "flag",
  questions: "inbox",
  pause: "pause",
  resume: "play",
  context: "repo",
  model: "layers",
  help: "help",
};

const SECTION_TEXT: Readonly<Record<CommandSection, MessageKey>> = {
  overview: "chatTriggers.groupOverview",
  control: "chatTriggers.groupControl",
  chat: "chatTriggers.groupChat",
};

const SECTIONS: readonly CommandSection[] = ["overview", "control", "chat"];

const STATE_TEXT: Readonly<Record<IssueState, MessageKey>> = {
  open: "chatTriggers.stateOpen",
  in_progress: "chatTriggers.stateInProgress",
  in_review: "chatTriggers.stateInReview",
  blocked: "chatTriggers.stateBlocked",
  needs_user: "chatTriggers.stateNeedsUser",
};

const DETAIL_TEXT = {
  repo: "chatTriggers.detailRepo",
  host: "chatTriggers.detailHost",
  milestone: "chatTriggers.detailMilestone",
  all: "chatTriggers.detailAll",
} as const satisfies Readonly<Record<string, MessageKey>>;

// Loaded once per app run: host names (local config, no connection) and working-copy file lists.
let hostsOnce: Promise<readonly string[]> | null = null;
function loadHosts(): Promise<readonly string[]> {
  hostsOnce ??= hostsList().then(
    (reply) => reply.hosts.map((h) => h.name),
    () => [],
  );
  return hostsOnce;
}
const fileLists = new Map<string, Promise<RepoFileList>>();
function loadFiles(repo: string): Promise<RepoFileList> {
  let pending = fileLists.get(repo);
  if (pending === undefined) {
    pending = repoFiles(repo).catch(() => ({ root: "", files: [] }));
    fileLists.set(repo, pending);
  }
  return pending;
}

/** A DOM- and test-safe form of a suggestion id. */
function safeId(id: string): string {
  return id.replace(/[^\w.-]+/g, "-");
}

function groupOf(s: Suggestion): MessageKey {
  switch (s.type) {
    case "command": {
      const section = s.group === "agent" ? null : commandSection(s.name);
      return section === null ? "chatTriggers.groupAgent" : SECTION_TEXT[section];
    }
    case "argument":
      return "chatTriggers.groupArgs";
    case "item":
      return "chatTriggers.groupItems";
    case "repo":
      return "chatTriggers.groupRepos";
    case "file":
      return "chatTriggers.groupFiles";
  }
}

function OptionBody({ s, trigger }: { readonly s: Suggestion; readonly trigger: Trigger }) {
  switch (s.type) {
    case "command": {
      const spec = COMMANDS.find((c) => c.name === s.name);
      const arg = s.group === "gitoodo" && spec?.arg != null ? t(ARG_TEXT[spec.arg]) : null;
      const key = COMMAND_TEXT[s.name];
      const icon = s.group === "gitoodo" ? (COMMAND_ICON[s.name] ?? "terminal") : "terminal";
      return (
        <>
          <span className="chat-trigger__main">
            <span className="chat-trigger__glyph" aria-hidden="true">
              <Icon name={icon} />
            </span>
            <code className="chat-trigger__code">/{s.name}</code>
            {arg !== null && <span className="chat-trigger__arg">{arg}</span>}
          </span>
          <span className="chat-trigger__desc">
            {s.group === "gitoodo" && key !== undefined ? t(key) : s.description}
          </span>
        </>
      );
    }
    case "argument":
      return (
        <>
          <span className="chat-trigger__main">{s.value}</span>
          <span className="chat-trigger__desc">{t(DETAIL_TEXT[s.detail])}</span>
        </>
      );
    case "item": {
      const label = s.insert.trim();
      return (
        <>
          <span className="chat-trigger__main">
            <code className="chat-trigger__code">{label}</code>
            <span className="chat-trigger__title">{s.item.title}</span>
          </span>
          <span className={`chat-trigger__badge chat-trigger__badge--${s.item.state}`}>
            {t(s.item.kind === "pull" ? "chatTriggers.kindPull" : "chatTriggers.kindIssue")}
            {s.item.kind === "issue" && ` · ${t(STATE_TEXT[s.item.state])}`}
          </span>
        </>
      );
    }
    case "repo":
      return (
        <>
          <span className="chat-trigger__main">
            <span className="chat-trigger__title">{s.repo.fullName}</span>
          </span>
          <span className="chat-trigger__desc">
            {t(trigger.kind === "mention" ? "chatTriggers.repoNextFiles" : "chatTriggers.repoNext")}
          </span>
        </>
      );
    case "file": {
      const cut = s.path.lastIndexOf("/") + 1;
      return (
        <span className="chat-trigger__main">
          <span className="chat-trigger__file">
            <span className="chat-trigger__dir">{s.path.slice(0, cut)}</span>
            {s.path.slice(cut)}
          </span>
        </span>
      );
    }
  }
}

function refTitle(ref: Reference): string {
  switch (ref.kind) {
    case "item":
      if (ref.item === null) {
        return `${ref.repo.fullName}#${String(ref.number)} – ${t("chatTriggers.refUnknown")}`;
      }
      return `${ref.repo.fullName}#${String(ref.number)} ${ref.item.title} (${
        ref.item.kind === "pull" ? t("chatTriggers.kindPull") : t(STATE_TEXT[ref.item.state])
      })`;
    case "repo":
      return t("chatTriggers.refRepo", { repo: ref.repo.fullName });
    case "file":
      return t("chatTriggers.refFile", { path: ref.path, repo: ref.repo.fullName });
  }
}

function Overview({
  onClose,
  agentCommands,
}: {
  readonly onClose: () => void;
  readonly agentCommands: readonly AgentCommand[] | undefined;
}) {
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    panel.current?.focus();
  }, []);
  const triggers: readonly [string, MessageKey][] = [
    ["/", "chatTriggers.triggerSlash"],
    ["#", "chatTriggers.triggerHash"],
    ["@", "chatTriggers.triggerAt"],
    ["?", "chatTriggers.triggerQuestion"],
  ];
  return (
    <div
      ref={panel}
      className="chat-trigger chat-trigger--overview"
      role="dialog"
      aria-labelledby="chat-trigger-overview-title"
      tabIndex={-1}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          onClose();
        }
      }}
      data-testid="chat-trigger-overview"
    >
      <div className="chat-trigger__overview-head">
        <h3 className="chat-trigger__overview-title" id="chat-trigger-overview-title">
          {t("chatTriggers.overviewTitle")}
        </h3>
        <button
          type="button"
          className="chat-chip__clear"
          aria-label={t("chatTriggers.overviewClose")}
          title={t("chatTriggers.overviewClose")}
          onClick={onClose}
          data-testid="chat-trigger-overview-close"
        >
          <svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
            <path d="M3 3l6 6M9 3l-6 6" />
          </svg>
        </button>
      </div>
      <dl className="chat-trigger__keys">
        {triggers.map(([key, text]) => (
          <div key={key} className="chat-trigger__key-row">
            <dt>
              <kbd className="chat-trigger__kbd">{key}</kbd>
            </dt>
            <dd>{t(text)}</dd>
          </div>
        ))}
      </dl>
      {SECTIONS.map((section) => (
        <div key={section} data-testid={`chat-trigger-overview-${section}`}>
          <h4 className="chat-trigger__group">{t(SECTION_TEXT[section])}</h4>
          <dl className="chat-trigger__keys">
            {COMMANDS.filter((c) => c.section === section).map((c) => (
              <div key={c.name} className="chat-trigger__key-row">
                <dt>
                  <code className="chat-trigger__code">/{c.name}</code>
                  {c.arg !== null && (
                    <span className="chat-trigger__arg"> {t(ARG_TEXT[c.arg])}</span>
                  )}
                </dt>
                <dd>{t(COMMAND_TEXT[c.name] ?? "chatTriggers.cmdHelp")}</dd>
              </div>
            ))}
          </dl>
        </div>
      ))}
      {agentCommands !== undefined && agentCommands.length > 0 && (
        <>
          <h4 className="chat-trigger__group">{t("chatTriggers.groupAgent")}</h4>
          <dl className="chat-trigger__keys">
            {agentCommands.map((c) => (
              <div key={`agent-${c.name}`} className="chat-trigger__key-row">
                <dt>
                  <code className="chat-trigger__code">/{c.name}</code>
                </dt>
                <dd>{c.description}</dd>
              </div>
            ))}
          </dl>
        </>
      )}
      <p className="chat-trigger__note">{t("chatTriggers.overviewKeys")}</p>
    </div>
  );
}

export interface ChatComposerProps {
  readonly draft: string;
  readonly onDraft: (text: string) => void;
  readonly running: boolean;
  readonly sendable: boolean;
  readonly inputRef: RefObject<HTMLTextAreaElement | null>;
  /** The agent's own commands or skills; the group is left out without a list. */
  readonly agentCommands?: readonly AgentCommand[];
  /** Milestones `/release` suggests; none are known to the app yet. */
  readonly milestones?: readonly string[];
  /** `/doctor`: runs the system check in the app. */
  readonly onDoctor: () => void;
}

export function ChatComposer({
  draft,
  onDraft,
  running,
  sendable,
  inputRef,
  agentCommands,
  milestones,
  onDoctor,
}: ChatComposerProps) {
  const { snapshots } = useSync();
  const scope = useChatScope();
  const repos = useMemo(() => reposFromSnapshots(snapshots), [snapshots]);
  const [caret, setCaret] = useState(draft.length);
  const [activeAt, setActiveAt] = useState({ list: "", index: 0 });
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [hosts, setHosts] = useState<readonly string[]>([]);
  const [files, setFiles] = useState<Readonly<Record<string, RepoFileList>>>({});
  const [overview, setOverview] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const pendingCaret = useRef<number | null>(null);

  useEffect(() => {
    let live = true;
    void loadHosts().then((names) => {
      if (live) setHosts(names);
    });
    return () => {
      live = false;
    };
  }, []);

  const focus =
    scope.kind === "all"
      ? (picked ?? (repos.length === 1 ? (repos[0]?.fullName ?? null) : null))
      : scope.repo;
  const ctx = {
    repos,
    focus,
    hosts,
    milestones: milestones ?? [],
    agentCommands: agentCommands ?? [],
    files,
  };
  const trigger = running ? parseTrigger(draft, caret) : null;
  const triggerKey = trigger === null ? null : `${trigger.kind}:${String(trigger.start)}`;
  const suggestions = trigger === null ? [] : suggestionsFor(trigger, ctx);
  const wantFiles = filesNeeded(trigger, ctx);
  const loading = wantFiles !== null;
  const open =
    trigger !== null &&
    triggerKey !== dismissed &&
    !overview &&
    (suggestions.length > 0 || loading || trigger.kind !== "argument");
  // A new trigger or query starts at the top of its list.
  const listKey = `${triggerKey ?? ""}|${trigger?.query ?? ""}`;
  const activeIndex =
    activeAt.list === listKey ? Math.min(activeAt.index, Math.max(suggestions.length - 1, 0)) : 0;
  const setActive = (index: number) => {
    setActiveAt({ list: listKey, index });
  };
  const refs = findReferences(draft, ctx);

  useEffect(() => {
    if (wantFiles === null) return;
    let live = true;
    void loadFiles(wantFiles).then((list) => {
      if (live) setFiles((prev) => ({ ...prev, [wantFiles]: list }));
    });
    return () => {
      live = false;
    };
  }, [wantFiles]);

  // Put the caret after an inserted suggestion once React rendered the new draft.
  useLayoutEffect(() => {
    const at = pendingCaret.current;
    const el = inputRef.current;
    if (at === null || el === null) return;
    pendingCaret.current = null;
    el.setSelectionRange(at, at);
  });

  // Keep the active option visible while arrowing through a long list.
  useEffect(() => {
    if (!open) return;
    document
      .getElementById(`chat-trigger-opt-${String(activeIndex)}`)
      ?.scrollIntoView({ block: "nearest" });
  }, [open, activeIndex]);

  const setText = (text: string, at: number) => {
    onDraft(text);
    setCaret(at);
    pendingCaret.current = at;
  };

  const closeOverview = () => {
    setOverview(false);
    inputRef.current?.focus();
  };

  const runLocal = (name: string, arg: string): void => {
    // Usage statistics: the command name only, never its argument.
    track({ type: "slash_command", command: name });
    if (name === "help") {
      setOverview(true);
      return;
    }
    if (name === "doctor") {
      onDoctor();
      return;
    }
    // `/context`: narrows or widens the chat from its next start.
    const wanted = arg.replace(/^@/, "");
    if (wanted === "" || wanted.toLowerCase() === SCOPE_ALL_ARG) {
      setChatScope(SCOPE_ALL);
      setNotice(t("chatTriggers.contextAll"));
      return;
    }
    const found = lookupRepo(wanted, repos);
    if (found.kind !== "found") {
      const candidates = found.candidates.join(", ");
      setNotice(
        found.kind === "ambiguous"
          ? t("chatTriggers.contextAmbiguous", { repo: wanted, candidates })
          : candidates === ""
            ? t("chatTriggers.contextUnknown", { repo: wanted })
            : t("chatTriggers.contextUnknownSuggest", { repo: wanted, candidates }),
      );
      return;
    }
    const repo = found.repo;
    setChatScope({ kind: "repo", account: repo.account, repo: repo.fullName });
    setPicked(repo.fullName);
    setNotice(t("chatTriggers.contextRepo", { repo: repo.fullName }));
  };

  const pick = (s: Suggestion) => {
    if (trigger === null) return;
    if (s.type === "repo" || s.type === "item" || s.type === "file") setPicked(s.repo.fullName);
    // The agent's own commands are counted as one kind; their names stay local.
    if (s.type === "command" && s.group !== "gitoodo")
      track({ type: "slash_command", command: "agent" });
    if (s.type === "command" && s.group === "gitoodo") {
      const spec = COMMANDS.find((c) => c.name === s.name);
      if (spec?.local === true && spec.arg === null) {
        setText("", 0);
        runLocal(s.name, "");
        return;
      }
    }
    const next = applySuggestion(draft, trigger, s);
    setDismissed(s.reopen ? null : `${trigger.kind}:${String(trigger.start)}`);
    setText(next.text, next.caret);
  };

  const send = () => {
    const text = draft.trim();
    const command = parseCommand(text);
    // Commands the app runs itself also work while the agent still answers.
    if (!sendable && !(running && command?.spec.local === true)) return;
    setNotice(null);
    if (command?.spec.local === true) {
      runLocal(command.spec.name, command.arg);
    } else if (command !== null) {
      track({ type: "slash_command", command: command.spec.name });
      sendChat(commandMessage(command.spec.name, command.arg, ctx), undefined, text);
    } else {
      sendChat(expandReferences(text, ctx), undefined, text);
    }
    // A failed send puts the text back (#1303).
    setText("", 0);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (open && suggestions.length > 0) {
      const last = suggestions.length - 1;
      switch (event.key) {
        case "ArrowDown":
          event.preventDefault();
          setActive(activeIndex >= last ? 0 : activeIndex + 1);
          return;
        case "ArrowUp":
          event.preventDefault();
          setActive(activeIndex <= 0 ? last : activeIndex - 1);
          return;
        case "Enter":
        case "Tab": {
          if (event.shiftKey) break;
          const s = suggestions[activeIndex];
          if (s === undefined) break;
          event.preventDefault();
          pick(s);
          return;
        }
        default:
          break;
      }
    }
    if (open && event.key === "Escape") {
      event.preventDefault();
      setDismissed(triggerKey);
      return;
    }
    if (event.key === "?" && draft === "") {
      event.preventDefault();
      setOverview(true);
      return;
    }
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    send();
  };

  const syncCaret = () => {
    const el = inputRef.current;
    if (el !== null) setCaret(el.selectionStart);
  };

  const removeRef = (ref: Reference) => {
    const after = draft.slice(ref.end).replace(/^ /, "");
    setText(draft.slice(0, ref.start) + after, ref.start);
    inputRef.current?.focus();
  };

  // Consecutive suggestions of one kind form a labelled group.
  const groups: { key: MessageKey; items: { s: Suggestion; index: number }[] }[] = [];
  suggestions.forEach((s, index) => {
    const key = groupOf(s);
    const lastGroup = groups.at(-1);
    if (lastGroup?.key === key) lastGroup.items.push({ s, index });
    else groups.push({ key, items: [{ s, index }] });
  });

  let popup: ReactNode = null;
  if (open) {
    popup = (
      <div className="chat-trigger chat-trigger--list">
        <div
          className="chat-trigger__list"
          id="chat-trigger-popup"
          role="listbox"
          aria-label={t("chatTriggers.popupLabel")}
          data-testid="chat-trigger-popup"
        >
          {suggestions.length === 0 && (
            <p className="chat-trigger__empty" data-testid="chat-trigger-empty">
              {t(loading ? "chatTriggers.filesLoading" : "chatTriggers.empty")}
            </p>
          )}
          {groups.map((group, g) => (
            <div
              key={`${group.key}-${String(g)}`}
              role="group"
              aria-labelledby={`chat-trigger-group-${String(g)}`}
              data-testid={`chat-trigger-group-${String(g)}`}
            >
              <div
                className="chat-trigger__group"
                id={`chat-trigger-group-${String(g)}`}
                role="presentation"
              >
                {t(group.key)}
              </div>
              {group.items.map(({ s, index }) => (
                <div
                  key={s.id}
                  id={`chat-trigger-opt-${String(index)}`}
                  role="option"
                  aria-selected={index === activeIndex}
                  className={`chat-trigger__option${
                    index === activeIndex ? " chat-trigger__option--active" : ""
                  }`}
                  onMouseDown={(event) => {
                    event.preventDefault();
                  }}
                  onMouseMove={() => {
                    if (index !== activeIndex) setActive(index);
                  }}
                  onClick={() => {
                    pick(s);
                  }}
                  data-testid={`chat-trigger-option-${safeId(s.id)}`}
                >
                  <OptionBody s={s} trigger={trigger} />
                </div>
              ))}
            </div>
          ))}
        </div>
        {suggestions.length > 0 && (
          <p className="chat-trigger__foot" aria-hidden="true">
            <span className="chat-trigger__hint">
              <kbd className="chat-trigger__kbd">↑</kbd>
              <kbd className="chat-trigger__kbd">↓</kbd>
              {t("chatTriggers.keyChoose")}
            </span>
            <span className="chat-trigger__hint">
              <kbd className="chat-trigger__kbd">↵</kbd>
              {t("chatTriggers.keyPick")}
            </span>
            <span className="chat-trigger__hint">
              <kbd className="chat-trigger__kbd">Esc</kbd>
              {t("chatTriggers.keyClose")}
            </span>
          </p>
        )}
      </div>
    );
  }

  return (
    <form
      className="chat__composer"
      data-testid="chat-composer"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <label className="visually-hidden" htmlFor="chat-input">
        {t("dashboard.chatInput")}
      </label>
      <div className="chat__field">
        {popup}
        {overview && <Overview onClose={closeOverview} agentCommands={agentCommands} />}
        <div className="chat__box">
          <textarea
            ref={inputRef}
            id="chat-input"
            className="input chat__input"
            rows={2}
            value={draft}
            placeholder={t(
              running ? "dashboard.chatPlaceholder" : "dashboard.chatPlaceholderStopped",
            )}
            disabled={!running}
            role="combobox"
            aria-autocomplete="list"
            aria-haspopup="listbox"
            aria-expanded={open}
            aria-controls={open ? "chat-trigger-popup" : undefined}
            aria-activedescendant={
              open && suggestions.length > 0 ? `chat-trigger-opt-${String(activeIndex)}` : undefined
            }
            aria-describedby="chat-input-hint"
            onChange={(event) => {
              onDraft(event.target.value);
              setCaret(event.target.selectionStart);
              setDismissed(null);
            }}
            onSelect={syncCaret}
            onClick={syncCaret}
            onKeyDown={onKeyDown}
            data-testid="chat-input"
          />
          <button
            type="submit"
            className="chat__send"
            disabled={!sendable}
            aria-label={t("chatTriggers.sendLabel")}
            title={t("chatTriggers.sendLabel")}
            data-testid="chat-send"
          >
            <Icon name="send" />
          </button>
        </div>
      </div>
      {refs.length > 0 && (
        <ul className="chat__refs" aria-label={t("chatTriggers.refsLabel")} data-testid="chat-refs">
          {refs.map((ref, i) => (
            <li
              key={`${String(ref.start)}-${ref.raw}`}
              className="chat-chip chat-chip--narrowed chat-ref"
              title={refTitle(ref)}
              data-testid={`chat-ref-${String(i)}`}
            >
              <span className="chat-chip__text">{ref.raw}</span>
              <span className="visually-hidden">{refTitle(ref)}</span>
              <button
                type="button"
                className="chat-chip__clear"
                aria-label={t("chatTriggers.refRemove", { ref: ref.raw })}
                onClick={() => {
                  removeRef(ref);
                }}
                data-testid={`chat-ref-remove-${String(i)}`}
              >
                <svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true">
                  <path d="M3 3l6 6M9 3l-6 6" />
                </svg>
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="chat__hint-row">
        <p className="chat__hint" id="chat-input-hint">
          {t("dashboard.chatInputHint")}
        </p>
        <PromptButton
          target="chat"
          className="chat__prompts"
          saveText={draft}
          disabled={!running}
          onInsert={(text) => {
            const el = inputRef.current;
            const start = el?.selectionStart ?? draft.length;
            const end = el?.selectionEnd ?? start;
            const next = insertText(draft, start, end, text);
            setText(next.value, next.caret);
            el?.focus();
          }}
          testId="chat-prompts"
        />
        <button
          type="button"
          className="chat__help"
          aria-label={t("chatTriggers.helpButton")}
          title={t("chatTriggers.helpButton")}
          aria-expanded={overview}
          onClick={() => {
            if (overview) closeOverview();
            else setOverview(true);
          }}
          data-testid="chat-trigger-help"
        >
          ?
        </button>
      </div>
      <p className="visually-hidden" role="status" data-testid="chat-trigger-status">
        {open && suggestions.length > 0
          ? t("chatTriggers.count", { count: suggestions.length })
          : ""}
        {notice ?? ""}
      </p>
      {notice !== null && (
        <p className="chat__notice" data-testid="chat-trigger-notice">
          {notice}
        </p>
      )}
    </form>
  );
}
