// What "Sort with AI" found (#1852), shown for review before anything changes: each field the
// AI filled with its value; "Take over" fills the form, "Discard" leaves it as it was. Nothing
// usable (no AI, an empty answer) says so and offers only to close the note.

import { useEffect, useRef } from "react";
import type { SortedBugReport } from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { FREQUENCY_TEXT, SEVERITY_TEXT } from "./BugFields";
import { foundFields, type FoundField } from "./bugReport";

const ID = "repo-task-new";

const LABELS: Readonly<Record<FoundField["field"], MessageKey>> = {
  happened: "bugReport.happened",
  frequency: "bugReport.frequency",
  severity: "bugReport.severity",
  reporter: "bugReport.reporter",
  url: "bugReport.url",
  logs: "bugReport.logs",
};

function Value({ found }: { readonly found: FoundField }) {
  switch (found.field) {
    case "frequency":
      return <>{t(FREQUENCY_TEXT[found.value])}</>;
    case "severity":
      return <>{t(SEVERITY_TEXT[found.value])}</>;
    case "logs":
      return (
        <pre className="bug-review__log" dir="ltr">
          {found.value}
        </pre>
      );
    case "url":
      return <bdi dir="ltr">{found.value}</bdi>;
    default:
      return <bdi className="bug-review__text">{found.value}</bdi>;
  }
}

export function BugReview({
  sorted,
  disabled,
  onApply,
  onDiscard,
}: {
  /** `null`: no AI or nothing usable came back. */
  readonly sorted: SortedBugReport | null;
  readonly disabled: boolean;
  readonly onApply: (sorted: SortedBugReport) => void;
  readonly onDiscard: () => void;
}) {
  const found = sorted === null ? [] : foundFields(sorted);
  const box = useRef<HTMLElement>(null);
  // The suggestion appears below the field; brought into view and announced as it comes.
  useEffect(() => {
    box.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, []);

  if (sorted === null || found.length === 0) {
    return (
      <section
        ref={box}
        className="bug-review bug-review--empty"
        aria-label={t("bugReport.review")}
        data-testid={`${ID}-review`}
      >
        <p role="status" className="bug-review__note">
          {sorted === null ? t("bugReport.sortFailed") : t("bugReport.sortNothing")}
        </p>
        <Button
          variant="secondary"
          disabled={disabled}
          onClick={onDiscard}
          data-testid={`${ID}-review-close`}
        >
          {t("board.close")}
        </Button>
      </section>
    );
  }

  return (
    <section
      ref={box}
      className="bug-review"
      aria-labelledby={`${ID}-review-title`}
      data-testid={`${ID}-review`}
    >
      <h3 className="bug-review__title" id={`${ID}-review-title`}>
        {t("bugReport.review")}
      </h3>
      <p className="label-dialog__hint" role="status">
        {t("bugReport.reviewHint")}
      </p>
      <dl className="bug-review__fields">
        {found.map((f) => (
          <div key={f.field} className="bug-review__field" data-testid={`${ID}-review-${f.field}`}>
            <dt>{t(LABELS[f.field])}</dt>
            <dd>
              <Value found={f} />
            </dd>
          </div>
        ))}
      </dl>
      <div className="bug-review__actions">
        <Button
          variant="secondary"
          disabled={disabled}
          onClick={onDiscard}
          data-testid={`${ID}-review-discard`}
        >
          {t("bugReport.discard")}
        </Button>
        <Button
          variant="secondary"
          disabled={disabled}
          onClick={() => {
            onApply(sorted);
          }}
          data-testid={`${ID}-review-apply`}
        >
          {t("bugReport.apply")}
        </Button>
      </div>
    </section>
  );
}
