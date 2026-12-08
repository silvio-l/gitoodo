// Settings that act only in orchestrator mode (#1372): in direct mode their group, their page and
// the AI steps the orchestrator runs say so once, with the way to the mode page. They stay
// editable, so a setup can be prepared before the switch.

import { t } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { entryLink } from "./structure";

/**
 * The note with its "Change mode" action, which opens the mode page unless `onOpenMode` says
 * otherwise (a page that first asks about unsaved edits). `testId` is the prefix: `<prefix>`,
 * `<prefix>-open`.
 */
export function OrchestratorOnlyNote({
  testId,
  onOpenMode,
}: {
  readonly testId: string;
  readonly onOpenMode?: (() => void) | undefined;
}) {
  const { openSettingsAt } = useRouter();
  const open =
    onOpenMode ??
    (() => {
      openSettingsAt(entryLink("mode"));
    });
  return (
    <div className="settings-hint" role="note" data-testid={testId}>
      <p className="settings-hint__title">{t("settingsNav.orchestratorOnly")}</p>
      <p className="settings-hint__text">{t("settingsNav.orchestratorOnlyNote")}</p>
      <div className="wizard-actions wizard-actions--start">
        <Button variant="secondary" onClick={open} data-testid={`${testId}-open`}>
          {t("settingsNav.orchestratorOnlyOpen")}
        </Button>
      </div>
    </div>
  );
}
