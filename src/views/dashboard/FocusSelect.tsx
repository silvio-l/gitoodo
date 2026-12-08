// What the autopilot of one repository works on (#1442): the next release, one chosen release or
// all issues. A quiet native select beside the release (release view, repo settings), saved at
// once; a choice that means something else right now (closed release, unreadable milestones)
// says so in one line under it.

import { useId, useState } from "react";
import { setReleaseFocus } from "../../core/api";
import type { PlannedRelease, ReleaseFocus, ReleaseFocusChoice } from "../../core/types";
import { t } from "../../i18n";
import { join } from "../../ui/classNames";
import { focusNote, focusOptions, focusValue } from "./releaseFocus";
import "./FocusSelect.css";

export function FocusSelect({
  account,
  repo,
  releases,
  focus,
  testId,
  onSaved,
  layout = "inline",
}: {
  readonly account: string;
  readonly repo: string;
  /** The open releases, next first. */
  readonly releases: readonly PlannedRelease[];
  readonly focus: ReleaseFocus | undefined;
  readonly testId: string;
  /** After a stored change, with the chosen option's text; the caller reloads and announces. */
  readonly onSaved?: ((choice: ReleaseFocusChoice, label: string) => void) | undefined;
  /** `inline` in a row of the release view, `field` with its label above in the settings. */
  readonly layout?: "inline" | "field";
}) {
  const id = useId();
  const stored: ReleaseFocusChoice = focus?.choice ?? { kind: "next" };
  // The choice shown while it is being saved, so the select never jumps back meanwhile; it
  // gives way as soon as the stored choice it was made over changes.
  const [pending, setPending] = useState<{
    readonly choice: ReleaseFocusChoice;
    readonly over: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const storedValue = focusValue(stored);
  const shown = pending !== null && pending.over === storedValue ? pending.choice : stored;
  const options = focusOptions(releases, shown);
  const attention =
    failed || focus?.fallback === true || focus?.unknown === true || focus?.held === true;
  // In a release row only what asks for a look gets a line; the settings explain every state.
  const note = failed
    ? t("releaseFocus.failed")
    : layout === "field" || attention
      ? focusNote(focus)
      : null;

  return (
    <span
      className={join("focus-select", `focus-select--${layout}`)}
      data-attention={attention}
      data-testid={testId}
    >
      <label className="focus-select__label" htmlFor={id}>
        {layout === "field" ? t("releaseFocus.label") : t("releaseFocus.labelShort")}
      </label>
      <select
        id={id}
        className="focus-select__input"
        value={focusValue(shown)}
        title={t("releaseFocus.hint")}
        aria-label={layout === "inline" ? t("releaseFocus.labelFor", { repo }) : undefined}
        aria-describedby={note === null ? undefined : `${id}-note`}
        aria-busy={busy}
        onChange={(event) => {
          const option = options.find((o) => o.value === event.target.value);
          if (option === undefined) return;
          setPending({ choice: option.choice, over: storedValue });
          setBusy(true);
          setFailed(false);
          setReleaseFocus(account, repo, option.choice).then(
            (saved) => {
              setBusy(false);
              onSaved?.(saved, option.label);
            },
            () => {
              setBusy(false);
              setPending(null);
              setFailed(true);
            },
          );
        }}
        data-testid={`${testId}-input`}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
      {note !== null && (
        <span className="focus-select__note" id={`${id}-note`} data-testid={`${testId}-note`}>
          {note}
        </span>
      )}
    </span>
  );
}
