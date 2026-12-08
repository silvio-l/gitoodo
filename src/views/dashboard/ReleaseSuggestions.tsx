// The suggestions of the assignment rules (rule 5, #1147): a rule that only suggests puts nothing
// into a release by itself; the person takes each suggestion over or declines it here. A declined
// one does not come back for that release.

import { useEffect, useId, useState } from "react";
import {
  approveSuggestion,
  dismissSuggestion,
  namedByTemplate,
  releaseTemplates,
  type AssignmentRule,
  type RuleSuggestion,
} from "../../core/releaseSetup";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import { RULE_TEMPLATE_TEXT } from "./ReleaseRulesEditor";
import "./ReleaseView.css";

/** The waiting suggestions of one repository, each with "Übernehmen" and "Ablehnen". */
export function ReleaseSuggestionsDialog({
  target,
  suggestions,
  onChanged,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly suggestions: readonly RuleSuggestion[];
  /** A suggestion was taken over or declined; the view reads again. */
  readonly onChanged: (note: string) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  // Answered here; they stay out until the next read has them gone too.
  const [answered, setAnswered] = useState<ReadonlySet<number>>(() => new Set());
  const [working, setWorking] = useState<number | null>(null);
  const [failed, setFailed] = useState(false);
  const shown = suggestions.filter((s) => !answered.has(s.issue));
  // A template's rule is named by its template until the person renames it, in the app's language,
  // as in the settings.
  const [templates, setTemplates] = useState<readonly AssignmentRule[]>([]);
  useEffect(() => {
    let live = true;
    releaseTemplates().then(
      (all) => {
        if (live) setTemplates(all.rules);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const ruleName = (s: RuleSuggestion) => {
    const template = namedByTemplate(s.template, s.rule_name, templates);
    if (template !== null) return t(RULE_TEMPLATE_TEXT[template]);
    return s.rule_name ?? s.rule;
  };

  const answer = (suggestion: RuleSuggestion, take: boolean) => {
    if (working !== null) return;
    const { accountId, fullName } = target;
    const item = `#${String(suggestion.issue)}`;
    setWorking(suggestion.issue);
    setFailed(false);
    const done = (note: string) => {
      setAnswered((a) => new Set(a).add(suggestion.issue));
      setWorking(null);
      onChanged(note);
    };
    const call = take
      ? approveSuggestion(accountId, fullName, suggestion.issue).then((into) => {
          done(
            into === null
              ? t("releaseSetup.suggestionGone", { item })
              : t("releaseSetup.suggestionTaken", { item, release: into.release }),
          );
        })
      : dismissSuggestion(accountId, fullName, suggestion.issue).then(() => {
          done(t("releaseSetup.suggestionDeclined", { item }));
        });
    call.catch(() => {
      setWorking(null);
      setFailed(true);
    });
  };

  return (
    <Sheet
      testId="release-suggestions-dialog"
      busy={working !== null}
      titleId={`${ids}-title`}
      wide
      onClose={onClose}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {t("releaseSetup.suggestionsTitle")}
      </h2>
      <p className="release-dialog__repo">{target.fullName}</p>
      <p className="label-dialog__hint">{t("releaseSetup.suggestionsHint")}</p>
      {shown.length === 0 ? (
        <p className="label-dialog__hint" role="status" data-testid="release-suggestions-empty">
          {t("releaseSetup.suggestionsNone")}
        </p>
      ) : (
        <ul className="release-suggestions" data-testid="release-suggestions">
          {shown.map((s) => {
            const item = `#${String(s.issue)}`;
            const why = ruleName(s);
            return (
              <li
                key={s.issue}
                className="release-suggestion"
                data-testid={`release-suggestion-${String(s.issue)}`}
              >
                <span className="release-suggestion__text">
                  <span className="release-suggestion__title">
                    <span className="release-suggestion__number">{item}</span> <bdi>{s.title}</bdi>
                  </span>
                  <span className="release-suggestion__why">
                    {t("releaseSetup.suggestionInto", { release: s.release, rule: why })}
                  </span>
                </span>
                <span className="release-suggestion__actions">
                  <Button
                    variant="secondary"
                    busy={working !== null}
                    aria-label={t("releaseSetup.declineFor", { item })}
                    onClick={() => {
                      answer(s, false);
                    }}
                    data-testid={`release-suggestion-${String(s.issue)}-decline`}
                  >
                    {t("releaseSetup.decline")}
                  </Button>
                  <Button
                    variant="primary"
                    busy={working !== null}
                    aria-label={t("releaseSetup.takeFor", { item, release: s.release })}
                    onClick={() => {
                      answer(s, true);
                    }}
                    data-testid={`release-suggestion-${String(s.issue)}-take`}
                  >
                    {t("releaseSetup.take")}
                  </Button>
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {failed && (
        <ErrorBar message={t("releaseSetup.answerFailed")} testId="release-suggestions-error" />
      )}
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={working !== null}
          onClick={onClose}
          data-testid="release-suggestions-close"
        >
          {t("releaseSetup.close")}
        </Button>
      </div>
    </Sheet>
  );
}
