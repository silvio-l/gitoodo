// The translation of the inquiry and of the reply into the app language (#2368), in both reply
// dialogs: a read-only panel that says it is a translation and its state (being made, outdated
// with "refresh", failed with "try again"). Only for understanding: the dialog copies and sends
// the original.

import { useId } from "react";
import { t } from "../../i18n";
import type { Lang } from "../../i18n/define";
import type { ReplyTranslation } from "./useReplyTranslation";

export function ReplyTranslated({
  title,
  titleShown = true,
  lang,
  translation,
  hint,
  testId,
}: {
  /** The panel's name: "Translation (German)". */
  readonly title: string;
  /** Shown as a heading; the reply's panel has the switch above it that says the same. */
  readonly titleShown?: boolean;
  /** The language of the translation, for the screen reader's voice. */
  readonly lang: Lang;
  readonly translation: ReplyTranslation;
  readonly hint?: string | undefined;
  readonly testId: string;
}) {
  const id = useId();
  const { state, text, refresh } = translation;
  return (
    <section
      className="reply-dialog__translated"
      aria-labelledby={titleShown ? `${id}-title` : undefined}
      aria-label={titleShown ? undefined : title}
      aria-busy={state === "busy"}
      data-state={state}
      data-testid={testId}
    >
      {titleShown && (
        <h3 className="reply-dialog__label reply-dialog__translated-title" id={`${id}-title`}>
          {title}
        </h3>
      )}
      {text !== null && (
        <div
          className="reply-dialog__translated-text"
          lang={lang}
          dir="auto"
          tabIndex={0}
          data-testid={`${testId}-text`}
        >
          {text}
        </div>
      )}
      <p className="label-dialog__hint reply-dialog__translated-state" role="status">
        {state === "busy" && <span data-testid={`${testId}-busy`}>{t("reply.translating")}</span>}
        {state === "stale" && (
          <>
            <span className="reply-dialog__stale" data-testid={`${testId}-stale`}>
              {t("reply.translationStale")}
            </span>
            {" – "}
            <button
              type="button"
              className="reply-dialog__link"
              onClick={refresh}
              data-testid={`${testId}-refresh`}
            >
              {t("reply.translationRefresh")}
            </button>
          </>
        )}
        {state === "failed" && (
          <>
            <span data-testid={`${testId}-failed`}>{t("reply.translationFailed")}</span>{" "}
            <button
              type="button"
              className="reply-dialog__link"
              onClick={refresh}
              data-testid={`${testId}-retry`}
            >
              {t("reply.translationRetry")}
            </button>
          </>
        )}
      </p>
      {hint !== undefined && <p className="label-dialog__hint">{hint}</p>}
    </section>
  );
}
