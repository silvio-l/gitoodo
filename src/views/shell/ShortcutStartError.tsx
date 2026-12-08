import { useEffect, useState } from "react";
import { getSettings } from "../../core/api";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { storedShortcutText } from "../settings/ShortcutPage";

/**
 * The start-up error of the global shortcut (#1380, WCAG 3.3.1/3.3.3): names the stored shortcut
 * that is invalid or taken and leads to the shortcut page, where it is replaced or removed.
 */
export function ShortcutStartError({
  kind,
  onFix,
  testId,
}: {
  readonly kind: string;
  readonly onFix: () => void;
  readonly testId: string;
}) {
  const [shortcut, setShortcut] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setShortcut(settings.global_shortcut);
      },
      () => {
        // Without the settings the bar names no shortcut and still leads to its page.
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const named = shortcut === null ? "" : storedShortcutText(shortcut);
  const key =
    kind === "shortcut_conflict" ? "shell.startupShortcutConflict" : "shell.startupShortcutInvalid";
  return (
    <ErrorBar
      message={t(key, { shortcut: named }).replace(/\s{2,}/g, " ")}
      actionLabel={t("shell.shortcutFix")}
      onAction={onFix}
      log
      testId={testId}
    />
  );
}
