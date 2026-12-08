// Adoption preview (#598): before a repo is turned on, the maintainer sees what Gitoodo would
// write to the forge and decides what happens to the issues that are already open.
import { useEffect, useRef, useState } from "react";
import { adoptionPreview, type AdoptionPreview, type Backlog } from "../../core/api";
import { t } from "../../i18n";
import { BACKLOG_CHOICES, BACKLOG_LABEL, backlogEffect } from "./backlogModel";
import { ErrorBar } from "../../ui/ErrorBar";

export function BacklogChoice({
  testId,
  account,
  repo,
  value,
  disabled,
  onChange,
  onLoaded,
}: {
  readonly testId: string;
  readonly account: string;
  readonly repo: string;
  readonly value: Backlog;
  readonly disabled: boolean;
  readonly onChange: (backlog: Backlog) => void;
  /** Called once the counts are there (true) or could not be read (false). */
  readonly onLoaded?: (ok: boolean) => void;
}) {
  const [preview, setPreview] = useState<AdoptionPreview | "loading" | "failed">("loading");
  const [round, setRound] = useState(0);
  // The parent's callback may change identity on every render; it must not reload the preview.
  const loaded = useRef(onLoaded);
  useEffect(() => {
    loaded.current = onLoaded;
  });
  useEffect(() => {
    let live = true;
    adoptionPreview(account, repo).then(
      (p) => {
        if (!live) return;
        setPreview(p);
        loaded.current?.(true);
      },
      () => {
        if (!live) return;
        setPreview("failed");
        loaded.current?.(false);
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  const titleId = `${testId}-title`;
  if (preview === "loading") {
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("setup.backlogLoading")}
      </p>
    );
  }
  if (preview === "failed") {
    return (
      <ErrorBar
        message={t("setup.backlogFailed", { repo })}
        actionLabel={t("setup.retry")}
        onAction={() => {
          setPreview("loading");
          setRound((r) => r + 1);
        }}
        testId={`${testId}-error`}
      />
    );
  }
  return (
    <fieldset className="backlog-choice" aria-labelledby={titleId} data-testid={testId}>
      <legend className="repo-preview__title" id={titleId}>
        {t("setup.backlogTitle", { count: preview.open_issues })}
      </legend>
      <ul className="backlog-choice__facts" data-testid={`${testId}-facts`}>
        <li>{t("setup.backlogLabels", { count: preview.labels_defined })}</li>
        {preview.milestones_set > 0 && (
          <li>{t("setup.backlogMilestones", { count: preview.milestones_set })}</li>
        )}
      </ul>
      {BACKLOG_CHOICES.map((choice) => (
        <label key={choice} className="backlog-choice__option" data-testid={`${testId}-${choice}`}>
          <input
            type="radio"
            name={`${testId}-backlog`}
            checked={value === choice}
            disabled={disabled}
            onChange={() => {
              onChange(choice);
            }}
            data-testid={`${testId}-${choice}-input`}
          />
          <span>
            <span className="backlog-choice__label">{t(BACKLOG_LABEL[choice])}</span>
            <span className="settings-switch__hint">{backlogEffect(choice, preview)}</span>
          </span>
        </label>
      ))}
    </fieldset>
  );
}
