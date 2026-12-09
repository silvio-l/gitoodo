// The cards of merges held back on the phone (#3032): what the desktop shows at the top of
// "Asked of me", with the same buttons for what the phone can do (run the check, merge anyway, try
// again). They count toward the badge with the questions. Changing a repository setting stays on
// the desktop; the card links the forge page.

import type { MergeBlockAction, PhoneMergeBlock } from "./client";
import { cardActions, cardKey, cardLines, cardLinks, lineText } from "./mergeBlockModel";
import { m, mergeText } from "./texts";

/** The waiting cards, under the questions; nothing while none waits. */
export function MergeBlockCards({
  cards,
  busy,
  onAct,
}: {
  readonly cards: readonly PhoneMergeBlock[];
  /** The key of the card whose request is on its way, if any. */
  readonly busy: string | null;
  readonly onAct: (card: PhoneMergeBlock, action: MergeBlockAction, requested: string) => void;
}) {
  if (cards.length === 0) return null;
  return (
    <section
      className="m-memory"
      data-testid="mobile-merge-blocks"
      aria-labelledby="m-merge-blocks-head"
    >
      <h2 id="m-merge-blocks-head" className="m-memory-head">
        {m("mergeSection", { count: cards.length })}
      </h2>
      <ul className="m-list">
        {cards.map((card) => {
          const key = cardKey(card);
          const links = cardLinks(card);
          const testId = `mobile-merge-block-${String(card.pull)}`;
          return (
            <li key={key} className="m-card m-memory-card" data-testid={testId}>
              <p className="m-row-repo">
                {mergeText("place", { pull: card.pull, repo: card.repo, issue: card.issue })}
              </p>
              {cardLines(card).map((line) => (
                <p key={`${line.key}|${JSON.stringify(line.vars)}`} className="m-memory-text">
                  {lineText(line)}
                </p>
              ))}
              <div className="m-actions">
                {cardActions(card).map((act) => (
                  <button
                    key={act.action}
                    type="button"
                    className={act.action === "waive" ? "m-button m-quiet" : "m-button"}
                    disabled={busy !== null}
                    onClick={() => {
                      onAct(card, act.action, act.requested);
                    }}
                    data-testid={`${testId}-${act.action}`}
                  >
                    {act.label}
                  </button>
                ))}
              </div>
              <p className="m-small">
                {links.pull === null ? null : (
                  <a
                    className="m-inline-link"
                    href={links.pull}
                    target="_blank"
                    rel="noreferrer noopener"
                    data-testid={`${testId}-pull`}
                  >
                    {mergeText("openPull")}
                  </a>
                )}
                {links.pull !== null && links.setting !== null ? " · " : null}
                {links.setting === null ? null : (
                  <a
                    className="m-inline-link"
                    href={links.setting}
                    target="_blank"
                    rel="noreferrer noopener"
                    data-testid={`${testId}-setting`}
                  >
                    {mergeText("openSetting")}
                  </a>
                )}
              </p>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
