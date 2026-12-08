import { t } from "../i18n";
import "./UnseenDot.css";

/**
 * Neutral ink dot for an item not seen yet. Deliberately quiet: magenta already means "waits",
 * red is never used in the app (design decision 3). Screen readers hear "Neu"/"New".
 */
export function UnseenDot({ testId }: { readonly testId: string }) {
  return (
    <span className="unseen-dot" data-testid={testId}>
      <span className="visually-hidden">{t("shell.unseen")}</span>
    </span>
  );
}
