// Bundled approvals of foreign contributions (#705): "N fremde Beiträge warten auf Freigabe",
// grouped by repo or author. Each item takes an explicit yes or no, in a row with the keyboard;
// a whole group (or everything) takes one after a confirmation that names the count. Every answer
// waits a few seconds and one undo takes back the last one, a group answer as a whole.
// The logic is in intake.ts; answers go through the normal answer path (`answer_question`).
// "Trust this author" (#916) adds a row's author to the trusted authors with one undo
// (trustAuthor.ts). With a single group its answer for all sits in the bundle's bar only; with
// several, the bar says it answers in all of them and each group keeps its own. Waiting follow-ups
// link to the repository's setting that stops asking.

import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent,
} from "react";
import { answerQuestion, trustAuthor, untrustAuthor } from "../../core/api";
import { formatAge, t, tp, type MessageKey } from "../../i18n";
import { useAnswered } from "../../state/answered";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { NoteField, noteText } from "../../ui/NoteField";
import { showModalWithOpener } from "../../ui/modalDialog";
import { HelpLink } from "../help/HelpLink";
import {
  TRUST_NOTICE_MS,
  TRUST_UNDO_MS,
  canUndo,
  createTrustStore,
  failed as trustFailed,
  mayTrust,
  shownNotice,
  started as trustStarted,
  trusted as trustDone,
  undone as trustUndone,
  withoutTrusted,
  type TrustOutcome,
} from "./trustAuthor";
import {
  GROUP_UNDO_MS,
  approvalAnswer,
  bundleAnswers,
  createOutbox,
  decide,
  decideGroup,
  decisionOf,
  focused,
  groupIntake,
  isDeletedAuthor,
  isUndecided,
  keyAction,
  move,
  pendingGroup,
  takeDue,
  undecided,
  undo,
  undoKey,
  type Decision,
  type IntakeGroup,
  type IntakeGrouping,
  type IntakeItem,
  type IntakeSession,
} from "./intake";

/**
 * Which approvals a bundle holds (#950): contributions of people without write access, or
 * follow-ups the repository's own workers proposed. The two are answered the same way, but read
 * differently: a follow-up names the issue it came from.
 */
export type IntakeVariant = "foreign" | "followUp";

/** How often waiting answers are checked for their undo window. */
const TICK_MS = 250;

/** The time of an answer; only read in event handlers and timers, never while rendering. */
const clockNow = () => Date.now();

/**
 * The answers of the bundle for the whole app session: a post that ends after the view closed
 * still lands here, so a failure shows when the view opens again (never a silent loss).
 */
const outbox = createOutbox((item, decision) =>
  answerQuestion(
    { account: item.account, repo: item.repo, number: item.number, kind: item.kind },
    item.blockId,
    approvalAnswer(decision),
    decision.note ?? null,
  ),
);

/** Who was trusted from the bundle in this app session (#916); survives the view closing. */
const trustStore = createTrustStore();

const TRUST_TEXT: Record<TrustOutcome, MessageKey> = {
  trusted: "trust.done",
  already: "trust.already",
  failed: "trust.failed",
  undone: "trust.undone",
  undoFailed: "trust.undoFailed",
};

/** The author as the bundle names it: a deleted account reads as such, not as "Ghost". */
function authorName(author: string): string {
  if (author === "") return t("questions.intakeUnknownAuthor");
  return isDeletedAuthor(author) ? t("questions.intakeDeletedAuthor") : author;
}

/** What a group answer covers; the confirmation names it. */
type Scope =
  | { readonly kind: "all" }
  | { readonly kind: "repo"; readonly name: string }
  | { readonly kind: "author"; readonly name: string };

interface Pending {
  readonly scope: Scope;
  readonly yes: boolean;
  readonly keys: readonly string[];
}

function scopeText(scope: Scope): string {
  switch (scope.kind) {
    case "all":
      return t("questions.intakeScopeAll");
    case "repo":
      return t("questions.intakeScopeRepo", { repo: scope.name });
    case "author":
      return t("questions.intakeScopeAuthor", { author: authorName(scope.name) });
  }
}

function Row({
  item,
  variant,
  index,
  session,
  isFocused,
  now,
  onAnswer,
  onUndo,
  onOpen,
  onTrust,
}: {
  readonly item: IntakeItem;
  readonly variant: IntakeVariant;
  readonly index: number;
  readonly session: IntakeSession;
  readonly isFocused: boolean;
  readonly now: number;
  readonly onAnswer: (key: string, yes: boolean) => void;
  readonly onUndo: (key: string) => void;
  readonly onOpen: (item: IntakeItem) => void;
  /** "Trust this author" (#916); absent for follow-ups and for system accounts. */
  readonly onTrust?: ((login: string) => void) | undefined;
}) {
  const decision = decisionOf(session, item.key);
  const sending = session.sending.some((d) => d.key === item.key);
  const failed = session.failed.includes(item.key);
  const author = authorName(item.author);
  const age = item.since > 0 ? formatAge(Math.max(0, now - item.since)) : "";
  const id = `${variant === "foreign" ? "intake" : "followup"}-${String(index)}`;
  return (
    <li className="intake-item" data-testid={`questions-${id}`}>
      <div
        className={`intake-row${isFocused ? " intake-row--focused" : ""}`}
        role="group"
        tabIndex={isFocused ? 0 : -1}
        data-intake-index={index}
        aria-label={t("questions.intakeRowLabel", {
          title: item.title,
          repo: item.repo,
          author,
          age,
        })}
        data-testid={`questions-${id}-row`}
      >
        <span className="intake-row__text">
          {variant === "followUp" && item.parent !== null && (
            <span className="intake-row__lead" dir="auto" data-testid={`questions-${id}-lead`}>
              {t("questions.followUpLead", { parent: item.parent })}
            </span>
          )}
          <button
            type="button"
            className="intake-row__title"
            dir="auto"
            tabIndex={isFocused ? 0 : -1}
            aria-label={t("questions.intakeOpenOf", { title: item.title })}
            onClick={() => {
              onOpen(item);
            }}
            data-testid={`questions-${id}-open`}
          >
            {item.title}
          </button>
          <span className="intake-row__meta">
            {variant === "foreign" && (
              <>
                <span dir="auto">{t("questions.intakeBy", { author })}</span>
                <span aria-hidden="true"> · </span>
              </>
            )}
            <span dir="auto">
              {item.repo} #{item.number}
            </span>
            {age !== "" && (
              <>
                <span aria-hidden="true"> · </span>
                <span>{age}</span>
              </>
            )}
            {/* Quiet until the row is pointed at or focused: one secondary action per row. */}
            {onTrust !== undefined && decision === undefined && (
              <span className="intake-row__trust">
                <span aria-hidden="true"> · </span>
                <button
                  type="button"
                  className="intake-link"
                  tabIndex={isFocused ? 0 : -1}
                  title={t("trust.actionOf", { author })}
                  onClick={() => {
                    onTrust(item.author);
                  }}
                  data-testid={`questions-${id}-trust`}
                >
                  {t("trust.action")}
                </button>
              </span>
            )}
          </span>
          {failed && decision === undefined && (
            <span className="intake-row__failed" data-testid={`questions-${id}-failed`}>
              {t("questions.intakeFailed")}
            </span>
          )}
        </span>
        {decision === undefined ? (
          <span
            className="intake-row__choice"
            role="group"
            aria-label={t("questions.intakeChoice", { title: item.title })}
          >
            {/* Neither answer is styled as the default: both are plain, equal buttons. */}
            <button
              type="button"
              className="intake-answer"
              tabIndex={isFocused ? 0 : -1}
              aria-label={t("questions.intakeYesOf", { title: item.title })}
              onClick={() => {
                onAnswer(item.key, true);
              }}
              data-testid={`questions-${id}-yes`}
            >
              {t("questions.intakeYes")}
            </button>
            <button
              type="button"
              className="intake-answer"
              tabIndex={isFocused ? 0 : -1}
              aria-label={t("questions.intakeNoOf", { title: item.title })}
              onClick={() => {
                onAnswer(item.key, false);
              }}
              data-testid={`questions-${id}-no`}
            >
              {t("questions.intakeNo")}
            </button>
          </span>
        ) : (
          <span className="intake-row__choice" data-testid={`questions-${id}-decided`}>
            <span className="intake-row__status">
              {sending
                ? t("questions.intakeSending")
                : t(decision.yes ? "questions.intakeWaitingYes" : "questions.intakeWaitingNo")}
            </span>
            {!sending && (
              <button
                type="button"
                className="intake-answer"
                aria-label={t("questions.intakeUndoOf", { title: item.title })}
                onClick={() => {
                  onUndo(item.key);
                }}
                data-testid={`questions-${id}-undo`}
              >
                {t("questions.intakeUndo")}
              </button>
            )}
          </span>
        )}
      </div>
    </li>
  );
}

/** The confirmation of a group answer: it names how many items and which ones. */
function ConfirmGroup({
  pending,
  onConfirm,
  onCancel,
}: {
  readonly pending: Pending;
  readonly onConfirm: (note: string | null) => void;
  readonly onCancel: () => void;
}) {
  const [note, setNote] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const ids = useId();
  const count = pending.keys.length;

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const close = showModalWithOpener(node);
    // Cancel is focused first: Enter right away never answers a whole group.
    cancel.current?.focus();
    return close;
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    onCancel();
  };

  return (
    <dialog
      ref={dialog}
      className="intake-confirm"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      data-testid="questions-intake-confirm"
    >
      <h2 className="intake-confirm__title" id={`${ids}-title`}>
        {tp(
          pending.yes ? "questions.intakeConfirmYesTitle" : "questions.intakeConfirmNoTitle",
          count,
        )}
      </h2>
      <div id={`${ids}-text`}>
        <p
          className="intake-confirm__scope"
          dir="auto"
          data-testid="questions-intake-confirm-scope"
        >
          {scopeText(pending.scope)}
        </p>
        <p className="intake-confirm__text">
          {t(pending.yes ? "questions.intakeConfirmYesEffect" : "questions.intakeConfirmNoEffect")}
        </p>
        <p className="intake-confirm__note">
          {t("questions.intakeConfirmUndo", { seconds: GROUP_UNDO_MS / 1000 })}
        </p>
      </div>
      {/* One note for every answer of the group, e.g. why they are declined. */}
      <NoteField
        value={note}
        onChange={setNote}
        onSubmit={() => {
          onConfirm(noteText(note));
        }}
        placeholder={t("questions.intakeConfirmNotePlaceholder")}
        testId="questions-intake-confirm-note"
      />
      <div className="intake-confirm__actions">
        <Button
          ref={cancel}
          variant="secondary"
          onClick={onCancel}
          data-testid="questions-intake-confirm-cancel"
        >
          {t("questions.intakeConfirmCancel")}
        </Button>
        <Button
          variant="primary"
          onClick={() => {
            onConfirm(noteText(note));
          }}
          data-testid="questions-intake-confirm-ok"
        >
          {tp(pending.yes ? "questions.intakeConfirmYes" : "questions.intakeConfirmNo", count)}
        </Button>
      </div>
    </dialog>
  );
}

/** Yes and no for every open item of a group (or of the whole bundle). */
function GroupActions({
  open,
  scope,
  testId,
  yes = "questions.intakeGroupYes",
  no = "questions.intakeGroupNo",
  onAsk,
}: {
  readonly open: number;
  readonly scope: Scope;
  readonly testId: string;
  readonly yes?: MessageKey;
  readonly no?: MessageKey;
  readonly onAsk: (scope: Scope, yes: boolean) => void;
}) {
  // One open item takes its own yes or no; a group answer would only repeat it.
  if (open < 2) return null;
  const vars = { scope: scopeText(scope), count: open };
  return (
    <span className="intake-group__actions">
      <button
        type="button"
        className="intake-answer"
        aria-label={tp("questions.intakeGroupYesOf", open, vars)}
        onClick={() => {
          onAsk(scope, true);
        }}
        data-testid={`${testId}-yes`}
      >
        {t(yes)}
      </button>
      <button
        type="button"
        className="intake-answer"
        aria-label={tp("questions.intakeGroupNoOf", open, vars)}
        onClick={() => {
          onAsk(scope, false);
        }}
        data-testid={`${testId}-no`}
      >
        {t(no)}
      </button>
    </span>
  );
}

/** A bundle above "Fragen an mich"; rendered only while approvals of its variant wait. */
export function IntakeBundle({
  items,
  now,
  variant = "foreign",
}: {
  readonly items: readonly IntakeItem[];
  readonly now: number;
  readonly variant?: IntakeVariant;
}) {
  const { markAnswered } = useAnswered();
  const { openDetail, openRepoSettings, openTrustedAuthors } = useRouter();
  const session = useSyncExternalStore(outbox.subscribe, outbox.get);
  const trust = useSyncExternalStore(trustStore.subscribe, trustStore.get);
  const trustUndo = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const pendingUndo = useRef<HTMLButtonElement>(null);
  const ids = useId();
  const [announce, setAnnounce] = useState("");
  const [clock, setClock] = useState(now);
  const [chosenGrouping, setChosenGrouping] = useState<IntakeGrouping>("repo");
  // Follow-ups all come from the workers' own account: grouping by author tells nothing.
  const grouping: IntakeGrouping = variant === "followUp" ? "repo" : chosenGrouping;
  const base = variant === "foreign" ? "questions-intake" : "questions-followups";
  // Groups the user opened or closed; the rest follow the default (open only when alone).
  const [toggled, setToggled] = useState<ReadonlyMap<string, boolean>>(() => new Map());
  const [pending, setPending] = useState<Pending | null>(null);

  // Every answer goes to the item it was given to, even if the list changes meanwhile.
  useEffect(() => {
    items.forEach(outbox.remember);
  }, [items]);

  // The rows of an author trusted here leave at once; the next sync drops them for good (#916).
  const shown = useMemo(
    () => (variant === "foreign" ? withoutTrusted(items, trust.hidden) : items),
    [items, variant, trust.hidden],
  );

  // The trust notice ends after its window: one render then hides it.
  const noticeAt = trust.notice?.at ?? null;
  const noticeOutcome = trust.notice?.outcome ?? null;
  useEffect(() => {
    if (noticeAt === null) return;
    const window_ = noticeOutcome === "trusted" ? TRUST_UNDO_MS : TRUST_NOTICE_MS;
    const timer = setTimeout(
      () => {
        setClock(Date.now());
      },
      Math.max(0, noticeAt + window_ - Date.now()) + 50,
    );
    return () => {
      clearTimeout(timer);
    };
  }, [noticeAt, noticeOutcome]);

  const update = useCallback((change: (s: IntakeSession) => IntakeSession) => {
    outbox.change(change);
  }, []);

  const send = useCallback(
    (decision: Decision) => {
      void outbox.send(decision, (item, at) => {
        markAnswered({ account: item.account, repo: item.repo, number: item.number }, at);
      });
    },
    [markAnswered],
  );

  const waiting = session.waiting.length > 0;
  useEffect(() => {
    if (!waiting) return;
    const timer = window.setInterval(() => {
      const at = Date.now();
      setClock(at);
      const { session: next, due } = takeDue(outbox.get(), at);
      if (due.length === 0) return;
      outbox.change(() => next);
      due.forEach(send);
    }, TICK_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [waiting, send]);

  // Leaving the view sends the answers that were given explicitly; nothing is lost or assumed.
  useEffect(
    () => () => {
      const { session: next, due } = takeDue(outbox.get(), Date.now(), true);
      outbox.change(() => next);
      due.forEach(send);
    },
    [send],
  );

  // A group with nothing left to decide leaves the list unless it is open (its rows keep their
  // undo); a group answer is taken back from the bar above.
  const groups = useMemo(
    () =>
      groupIntake(shown, grouping).filter(
        (group) =>
          toggled.get(group.key) === true ||
          group.items.some((item) => isUndecided(session, item.key)),
      ),
    [shown, grouping, toggled, session],
  );
  // Follow-ups are few (a budget per repository and hour): their rows show right away.
  const isOpen = (group: IntakeGroup) =>
    toggled.get(group.key) ?? (variant === "followUp" || groups.length === 1);
  // The rows on screen, in screen order: the keyboard moves among these.
  const visible = groups.flatMap((group) => (isOpen(group) ? group.items : []));
  const answers = bundleAnswers(groups.length, grouping);
  const current = focused(visible, session);
  const currentIndex = current === null ? -1 : visible.indexOf(current);

  // Keep the keyboard focus on the focused row once the list holds it.
  useEffect(() => {
    const list = listRef.current;
    if (!list?.contains(document.activeElement)) return;
    if (document.activeElement?.closest("[data-intake-index]") === null) return;
    const row = list.querySelector<HTMLElement>(`[data-intake-index="${String(currentIndex)}"]`);
    if (row !== null && !row.contains(document.activeElement)) row.focus();
  }, [currentIndex]);

  const titleOf = (key: string) => items.find((i) => i.key === key)?.title ?? "";

  const answer = (key: string, yes: boolean) => {
    const at = clockNow();
    update((s) => decide(visible, s, key, yes, at));
    setClock(at);
    setAnnounce(
      t(yes ? "questions.intakeAnnounceYes" : "questions.intakeAnnounceNo", {
        title: titleOf(key),
      }),
    );
  };

  const focusRow = (key: string) => {
    requestAnimationFrame(() => {
      const index = visible.findIndex((i) => i.key === key);
      if (index < 0) return;
      listRef.current
        ?.querySelector<HTMLElement>(`[data-intake-index="${String(index)}"]`)
        ?.focus();
    });
  };

  const takeBack = (key: string | null) => {
    const before = outbox.get();
    const last = before.waiting.at(-1);
    const group = key === null ? pendingGroup(before) : null;
    update((s) => (key === null ? undo(s, Date.now()) : undoKey(s, key, Date.now())));
    if (outbox.get() === before) return;
    if (group !== null) {
      setAnnounce(tp("questions.intakeAnnounceGroupUndo", group.count));
      // The bar with the undo is gone: the keyboard goes to the groups, which are back.
      requestAnimationFrame(() => {
        listRef.current?.querySelector<HTMLElement>(".intake-group__toggle")?.focus();
      });
      return;
    }
    const undone = key ?? last?.key;
    if (undone === undefined) return;
    setAnnounce(t("questions.intakeAnnounceUndo", { title: titleOf(undone) }));
    // The undone row is focused again; move the keyboard there too.
    focusRow(undone);
  };

  const ask = (scope: Scope, yes: boolean, among: readonly IntakeItem[]) => {
    const keys = among.filter((item) => isUndecided(session, item.key)).map((item) => item.key);
    if (keys.length > 0) setPending({ scope, yes, keys });
  };

  const confirm = (note: string | null) => {
    if (pending === null) return;
    const at = Date.now();
    const before = outbox.get();
    update((s) =>
      decideGroup(shown, s, pending.keys, pending.yes, at, `group-${String(at)}`, note),
    );
    const count = outbox.get().waiting.length - before.waiting.length;
    setPending(null);
    setClock(at);
    // The group's buttons are gone now: the keyboard goes to the bar's undo.
    requestAnimationFrame(() => {
      pendingUndo.current?.focus();
    });
    if (count > 0) {
      setAnnounce(
        tp(
          pending.yes ? "questions.intakeAnnounceGroupYes" : "questions.intakeAnnounceGroupNo",
          count,
        ),
      );
    }
  };

  const onKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    // Keys answer only inside a row; on a group heading they keep their usual meaning.
    const row = (event.target as HTMLElement).closest<HTMLElement>("[data-intake-index]");
    if (row === null) return;
    const action = keyAction(event);
    if (action === null) return;
    const index = Number(row.dataset["intakeIndex"]);
    const item = visible[index];
    event.preventDefault();
    switch (action) {
      case "yes":
      case "no":
        if (item !== undefined) answer(item.key, action === "yes");
        break;
      case "undo":
        takeBack(null);
        break;
      case "next":
      case "previous":
        update((s) => move(visible, s, action === "next" ? 1 : -1));
        break;
    }
  };

  const trustOf = (login: string) => {
    const before = trustStore.get();
    trustStore.change((s) => trustStarted(s, login));
    if (trustStore.get() === before) return;
    trustAuthor(login).then(
      (added) => {
        trustStore.change((s) => trustDone(s, login, added, Date.now()));
        setClock(Date.now());
        setAnnounce(t(added ? "trust.done" : "trust.already", { author: login }));
        // The row is gone: the keyboard goes to the notice's undo.
        requestAnimationFrame(() => {
          trustUndo.current?.focus();
        });
      },
      () => {
        trustStore.change((s) => trustFailed(s, login, Date.now()));
        setClock(Date.now());
        setAnnounce(t("trust.failed", { author: login }));
      },
    );
  };

  const untrust = (login: string) => {
    const before = trustStore.get();
    trustStore.change((s) => trustStarted(s, login));
    if (trustStore.get() === before) return;
    const settle = (ok: boolean) => {
      trustStore.change((s) => trustUndone(s, login, ok, Date.now()));
      setClock(Date.now());
      setAnnounce(t(ok ? "trust.undone" : "trust.undoFailed", { author: login }));
    };
    untrustAuthor(login).then(settle, () => {
      settle(false);
    });
  };

  const open = undecided(shown, session).length;
  const group = pendingGroup(session);
  const at = Math.max(now, clock);
  const left = group === null ? 0 : Math.max(1, Math.ceil((group.at + GROUP_UNDO_MS - at) / 1000));
  const indexOf = new Map(visible.map((item, index) => [item.key, index]));
  const notice = variant === "foreign" ? shownNotice(trust, at) : null;
  return (
    <section className="intake-bundle" aria-labelledby={`${ids}-heading`} data-testid={base}>
      <div className="intake-bundle__head">
        <h3
          className="intake-bundle__heading"
          id={`${ids}-heading`}
          data-testid={`${base}-heading`}
        >
          {variant === "foreign"
            ? open === 0
              ? t("questions.intakeDone")
              : tp("questions.intakeHeading", open)
            : open === 0
              ? t("questions.followUpDone")
              : tp("questions.followUpHeading", open)}
        </h3>
        {/* Who counts as trusted, where the list is kept and the help on approvals (#916). */}
        {variant === "foreign" && (
          <span className="intake-bundle__links">
            <button
              type="button"
              className="intake-link"
              onClick={openTrustedAuthors}
              data-testid={`${base}-trusted-authors`}
            >
              {t("trust.manage")}
            </button>
            <HelpLink
              target={{ topic: "questions", section: "approvals" }}
              about={t("trust.manage")}
              testId={`${base}-help`}
            />
          </span>
        )}
      </div>
      <p className="intake-bundle__hint">
        {t(variant === "foreign" ? "questions.intakeHint" : "questions.followUpHint")}
      </p>
      <div className="intake-bundle__bar">
        {variant === "foreign" && (
          <span
            className="intake-bundle__grouping"
            role="group"
            aria-label={t("questions.intakeGroupBy")}
            data-testid={`${base}-grouping`}
          >
            <span className="intake-bundle__grouping-label" aria-hidden="true">
              {t("questions.intakeGroupBy")}
            </span>
            {(["repo", "author"] as const).map((by) => (
              <button
                key={by}
                type="button"
                className="intake-toggle"
                aria-pressed={grouping === by}
                onClick={() => {
                  setChosenGrouping(by);
                  setToggled(new Map());
                }}
                data-testid={`${base}-group-${by}`}
              >
                {t(by === "repo" ? "questions.intakeByRepo" : "questions.intakeByAuthor")}
              </button>
            ))}
          </span>
        )}
        <GroupActions
          open={open}
          scope={{ kind: "all" }}
          testId={`${base}-all`}
          yes={answers.yes}
          no={answers.no}
          onAsk={(scope, yes) => {
            ask(scope, yes, shown);
          }}
        />
      </div>
      {group !== null && (
        <p className="intake-bundle__pending" data-testid={`${base}-pending`}>
          <span>
            {tp(
              group.yes ? "questions.intakePendingYes" : "questions.intakePendingNo",
              group.count,
              { seconds: left },
            )}
          </span>
          <button
            type="button"
            ref={pendingUndo}
            className="intake-answer"
            onClick={() => {
              takeBack(null);
            }}
            data-testid={`${base}-pending-undo`}
          >
            {t("questions.intakeUndo")}
          </button>
        </p>
      )}
      {notice !== null && (
        <p className="intake-bundle__pending" data-testid={`${base}-trust-notice`}>
          <span dir="auto">{t(TRUST_TEXT[notice.outcome], { author: notice.login })}</span>
          {canUndo(trust, at) && (
            <button
              type="button"
              ref={trustUndo}
              className="intake-answer"
              onClick={() => {
                untrust(notice.login);
              }}
              data-testid={`${base}-trust-undo`}
            >
              {t("questions.intakeUndo")}
            </button>
          )}
        </p>
      )}
      <p className="intake-bundle__hint" data-testid={`${base}-keys`}>
        {t("questions.intakeKeys")}
      </p>
      <ul
        ref={listRef}
        className="intake-bundle__groups"
        aria-label={t(variant === "foreign" ? "questions.intakeList" : "questions.followUpList")}
        onKeyDown={onKeyDown}
        data-testid={`${base}-list`}
      >
        {groups.map((g, groupIndex) => {
          const expanded = isOpen(g);
          const openInGroup = g.items.filter((item) => isUndecided(session, item.key)).length;
          const name = grouping === "repo" ? g.name : authorName(g.name);
          const scope: Scope =
            grouping === "repo" ? { kind: "repo", name: g.name } : { kind: "author", name: g.name };
          const rowsId = `${ids}-group-${String(groupIndex)}`;
          const testId = `${base}-group-${String(groupIndex)}`;
          const first = g.items[0];
          return (
            <li key={g.key} className="intake-group" data-testid={testId}>
              <div className="intake-group__head">
                <button
                  type="button"
                  className="intake-group__toggle"
                  aria-expanded={expanded}
                  aria-controls={expanded ? rowsId : undefined}
                  onClick={() => {
                    setToggled((map) => new Map(map).set(g.key, !expanded));
                  }}
                  data-testid={`${testId}-toggle`}
                >
                  <Icon name="chevron" />
                  <span className="intake-group__name" dir="auto">
                    {name}
                  </span>
                  <span className="intake-group__count">
                    {tp("questions.intakeGroupCount", openInGroup)}
                  </span>
                </button>
                {variant === "followUp" && first !== undefined && (
                  <button
                    type="button"
                    className="intake-link intake-group__stop"
                    title={t("questions.followUpStopAskingOf", { repo: g.name })}
                    onClick={() => {
                      openRepoSettings(first.account, first.repo, "workers");
                    }}
                    data-testid={`${testId}-stop-asking`}
                  >
                    {t("questions.followUpStopAsking")}
                  </button>
                )}
                {/* A single group is answered as a whole from the bar above; no second pair. */}
                {answers.perGroup && (
                  <GroupActions
                    open={openInGroup}
                    scope={scope}
                    testId={testId}
                    onAsk={(target, yes) => {
                      ask(target, yes, g.items);
                    }}
                  />
                )}
              </div>
              {expanded && (
                <ul id={rowsId} className="intake-bundle__rows">
                  {g.items.map((item) => {
                    const index = indexOf.get(item.key) ?? -1;
                    return (
                      <Row
                        key={item.key}
                        item={item}
                        variant={variant}
                        index={index}
                        session={session}
                        isFocused={index === currentIndex}
                        now={at}
                        onAnswer={answer}
                        onUndo={(key) => {
                          takeBack(key);
                        }}
                        onOpen={(target) => {
                          openDetail({
                            account: target.account,
                            repo: target.repo,
                            number: target.number,
                          });
                        }}
                        onTrust={
                          variant === "foreign" && mayTrust(item.author) ? trustOf : undefined
                        }
                      />
                    );
                  })}
                </ul>
              )}
            </li>
          );
        })}
      </ul>
      <span className="visually-hidden" role="status" data-testid={`${base}-status`}>
        {announce}
      </span>
      {pending !== null && (
        <ConfirmGroup
          pending={pending}
          onConfirm={confirm}
          onCancel={() => {
            setPending(null);
          }}
        />
      )}
    </section>
  );
}
