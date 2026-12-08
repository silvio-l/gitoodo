// The detail page's context (#2114): the item's text at the top (folded when long) and its whole
// history with author and time, older comments on request. Both render through the desktop's
// Markdown view, and the desktop sends them from its own list (`item`), never from the forge.

import { useEffect, useId, useRef, useState } from "react";

import { ExplanationView } from "../views/detail/ExplanationView";
import { MarkdownView, type MarkdownHost } from "../views/detail/MarkdownView";
import { bodyKind } from "../views/detail/markdown";
import { MobileError, itemPage, type MobileItem, type Session } from "./client";
import {
  FIRST_SHOWN,
  MORE_SHOWN,
  fromItem,
  historyKey,
  oldestId,
  textFolds,
  visible,
  withPage,
  type History,
} from "./historyModel";
import type { Capability } from "./protocol";
import { formatDate, m } from "./texts";

const asError = (err: unknown): MobileError =>
  err instanceof MobileError ? err : new MobileError("failed");

/** The phone's words and link opener for the desktop's Markdown view. */
export function phoneHost(openLink: (url: string) => void): MarkdownHost {
  return {
    onOpen: openLink,
    detailsSummary: m("detailsSummary"),
    taskDone: m("checkTicked"),
    taskOpen: m("checkOpen"),
  };
}

/** The phone's explanation of a question block or a task, folded when long, as on the desktop. */
export function Explanation({
  text,
  host,
  testId,
}: {
  readonly text: string;
  readonly host: MarkdownHost;
  readonly testId: string;
}) {
  return (
    <ExplanationView
      text={text}
      host={host}
      testId={testId}
      texts={{ more: m("explanationMore"), less: m("explanationLess") }}
    />
  );
}

export interface ItemHistoryState {
  /** `null` while the first page loads. */
  readonly history: History | null;
  readonly loadingOlder: boolean;
  readonly olderFailed: boolean;
  readonly loadOlder: () => void;
}

/**
 * The item's history from the desktop: the first page whenever the item changed in the list, an
 * older one on request. A desktop without `history`, or a failed first page, gives the list
 * item's latest comments.
 */
export function useItemHistory(
  session: Session,
  item: MobileItem,
  caps: readonly Capability[],
  onLost: (error: MobileError) => void,
): ItemHistoryState {
  const supported = caps.includes("history");
  const key = historyKey(item);
  const [history, setHistory] = useState<History | null>(() => (supported ? null : fromItem(item)));
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [olderFailed, setOlderFailed] = useState(false);
  // The latest values for the callbacks, without fetching again on every render.
  const latest = useRef({ item, onLost, history });
  useEffect(() => {
    latest.current = { item, onLost, history };
  }, [item, onLost, history]);

  useEffect(() => {
    const current = latest.current.item;
    if (!supported) {
      setHistory(fromItem(current));
      return;
    }
    let live = true;
    itemPage(session, current, null).then(
      (page) => {
        if (live) setHistory((previous) => withPage(previous, page));
      },
      (err: unknown) => {
        if (!live) return;
        const failure = asError(err);
        if (failure.category === "unpaired") latest.current.onLost(failure);
        else setHistory((previous) => previous ?? fromItem(current));
      },
    );
    return () => {
      live = false;
    };
  }, [session, supported, key]);

  const loadOlder = () => {
    const shown = latest.current.history;
    const before = shown === null ? null : oldestId(shown);
    if (shown === null || before === null || shown.older === 0 || loadingOlder) return;
    setLoadingOlder(true);
    setOlderFailed(false);
    itemPage(session, latest.current.item, before).then(
      (page) => {
        setLoadingOlder(false);
        setHistory((previous) => withPage(previous, page));
      },
      (err: unknown) => {
        setLoadingOlder(false);
        const failure = asError(err);
        if (failure.category === "unpaired") latest.current.onLost(failure);
        else setOlderFailed(true);
      },
    );
  };
  return { history, loadingOlder, olderFailed, loadOlder };
}

/** Rows of grey bars while the text and the history load. */
function Skeleton() {
  return (
    <div
      className="m-skeleton"
      role="status"
      aria-label={m("loading")}
      data-testid="mobile-history-loading"
    >
      {[0, 1, 2].map((row) => (
        <div key={row} className="m-skeleton-row" aria-hidden="true">
          <span />
          <span />
        </div>
      ))}
    </div>
  );
}

/** The item's text, folded when long. */
function ItemText({ history, host }: { readonly history: History; readonly host: MarkdownHost }) {
  const id = useId();
  const folds = textFolds(history.body);
  const [open, setOpen] = useState(false);
  const kind = bodyKind(history.body);
  // A text of only question blocks has nothing beyond the card below.
  if (kind === "questionsOnly") return null;
  const folded = folds && !open;
  return (
    <section className="m-text" data-testid="mobile-item-text">
      <h2 className="m-subtitle">{m("itemText")}</h2>
      {kind === "empty" ? (
        <p className="m-muted">{m("emptyText")}</p>
      ) : (
        <div id={id} className={folded ? "m-folded" : undefined}>
          <MarkdownView
            text={history.body}
            withoutQuestions
            testId="mobile-item-body"
            host={host}
          />
        </div>
      )}
      {history.bodyCut && !folded ? <p className="m-muted m-small">{m("cutText")}</p> : null}
      {folds ? (
        <button
          data-testid="mobile-item-text-toggle"
          type="button"
          className="m-link m-toggle"
          aria-expanded={open}
          aria-controls={id}
          onClick={() => {
            setOpen((o) => !o);
          }}
        >
          {open ? m("textLess") : m("textMore")}
        </button>
      ) : null}
    </section>
  );
}

/** The comments with author and time, the newest few first shown, older ones on request. */
function Comments({
  state,
  history,
  host,
}: {
  readonly state: ItemHistoryState;
  readonly history: History;
  readonly host: MarkdownHost;
}) {
  const [shown, setShown] = useState(FIRST_SHOWN);
  const { comments, hidden } = visible(history, shown);
  const showOlder = () => {
    const next = shown + MORE_SHOWN;
    setShown(next);
    // The desktop has more than the page holds so far: fetch the next older page.
    if (history.comments.length < next && history.older > 0) state.loadOlder();
  };
  return (
    <section className="m-history" data-testid="mobile-history" aria-label={m("history")}>
      <h2 className="m-subtitle">{m("history")}</h2>
      {history.partial ? <p className="m-muted m-small">{m("historyPartial")}</p> : null}
      {hidden > 0 ? (
        <button
          data-testid="mobile-history-older"
          type="button"
          className="m-button m-quiet m-older"
          disabled={state.loadingOlder}
          onClick={showOlder}
        >
          {state.loadingOlder ? m("loading") : m("showOlder", { count: hidden })}
        </button>
      ) : null}
      {state.olderFailed ? (
        <p className="m-failure" role="alert">
          {m("olderFailed")}
        </p>
      ) : null}
      {comments.length === 0 ? (
        <p className="m-muted" data-testid="mobile-history-empty">
          {m("noComments")}
        </p>
      ) : (
        <ol className="m-comments">
          {comments.map((comment) => (
            <li
              key={comment.id}
              className="m-comment"
              data-testid={`mobile-comment-${String(comment.id)}`}
            >
              <p className="m-comment-head">
                <span className="m-comment-author" dir="auto">
                  {comment.author}
                </span>{" "}
                <time className="m-muted m-small" dateTime={comment.created_at}>
                  {formatDate(new Date(comment.created_at))}
                </time>
              </p>
              <MarkdownView
                text={comment.body}
                withoutQuestions
                testId={`mobile-comment-${String(comment.id)}-body`}
                host={host}
              />
              {comment.cut === true ? <p className="m-muted m-small">{m("cutText")}</p> : null}
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

/** The text and the history of the detail page, or the skeleton while they load. */
export function ItemContext({
  state,
  host,
}: {
  readonly state: ItemHistoryState;
  readonly host: MarkdownHost;
}) {
  if (state.history === null) return <Skeleton />;
  return (
    <>
      <ItemText history={state.history} host={host} />
      <Comments state={state} history={state.history} host={host} />
    </>
  );
}
