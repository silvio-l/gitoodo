// The writer's explanation around a question block (#949), for the desktop's card and the phone's
// detail page (#2114). A long text shows its start and folds out on request. Like
// `MarkdownView` it has no texts of its own: the caller passes the words and the link opener.

import { useId, useState } from "react";
import { startsFolded } from "./explain";
import { MarkdownView, type MarkdownHost } from "./MarkdownView";

export interface ExplanationTexts {
  /** The toggle that unfolds a long explanation, and the one that folds it again. */
  readonly more: string;
  readonly less: string;
}

export function ExplanationView({
  text,
  host,
  texts,
  testId = "detail-block-explanation",
}: {
  readonly text: string;
  readonly host: MarkdownHost;
  readonly texts: ExplanationTexts;
  readonly testId?: string;
}) {
  const id = useId();
  const long = startsFolded(text);
  const [open, setOpen] = useState(false);
  const folded = long && !open;
  return (
    <div className="detail-explain" data-testid={testId}>
      <div
        id={id}
        className={`detail-explain__text${folded ? " detail-explain__text--folded" : ""}`}
      >
        <MarkdownView text={text} withoutQuestions testId={`${testId}-text`} host={host} />
      </div>
      {long && (
        <button
          type="button"
          className="detail-explain__toggle"
          aria-expanded={open}
          aria-controls={id}
          onClick={() => {
            setOpen((o) => !o);
          }}
          data-testid={`${testId}-toggle`}
        >
          {open ? texts.less : texts.more}
        </button>
      )}
    </div>
  );
}
