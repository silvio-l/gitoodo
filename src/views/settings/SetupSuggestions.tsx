import type { SetupFileSuggestion } from "../../core/api";
import { t } from "../../i18n";

export function SetupSuggestions({
  suggestions,
}: {
  readonly suggestions: readonly SetupFileSuggestion[] | undefined;
}) {
  return suggestions?.map(({ path, content }) => (
    <details key={path} className="settings-switch__hint">
      <summary data-testid={`setup-file-suggestion-${path}`}>
        {t("projectSetup.fileSuggestion", { path })}
      </summary>
      <pre
        dir="ltr"
        style={{
          whiteSpace: "pre-wrap",
          overflowWrap: "anywhere",
          maxHeight: "18rem",
          overflow: "auto",
        }}
      >
        {content}
      </pre>
    </details>
  ));
}
