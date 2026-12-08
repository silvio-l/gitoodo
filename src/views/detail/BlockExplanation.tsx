// The writer's explanation around a question block, on the card itself (#949), so the issue rarely
// has to be opened. A long text shows its start and folds out on request (`ExplanationView`, which
// the phone's detail page shares, #2114).

import { t } from "../../i18n";
import { ExplanationView } from "./ExplanationView";
import { desktopHost } from "./MarkdownText";

export function BlockExplanation({ text }: { readonly text: string }) {
  return (
    <ExplanationView
      text={text}
      host={desktopHost()}
      texts={{ more: t("detail.explanationMore"), less: t("detail.explanationLess") }}
    />
  );
}
