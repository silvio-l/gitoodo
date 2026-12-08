import { openUrl } from "../../core/api";
import { t } from "../../i18n";
import { MarkdownView, type MarkdownHost } from "./MarkdownView";

function open(href: string) {
  void openUrl(href).catch(() => {
    // The core opens only http(s); there is nothing to recover here.
  });
}

/** The desktop's words and link opener for the shared view (built per call: the language may change). */
export const desktopHost = (): MarkdownHost => ({
  onOpen: open,
  detailsSummary: t("detail.detailsSummary"),
  taskDone: t("detail.checkTicked"),
  taskOpen: t("detail.checkOpen"),
});

/** Sanitized Markdown of untrusted issue text; links open in the browser via the core. */
export function Markdown({
  text,
  withoutQuestions,
  testId,
}: {
  readonly text: string;
  readonly withoutQuestions: boolean;
  readonly testId: string;
}) {
  return (
    <MarkdownView
      text={text}
      withoutQuestions={withoutQuestions}
      testId={testId}
      host={desktopHost()}
    />
  );
}
