import { t, type MessageKey } from "../../i18n";
import type { View } from "../../state/router";

const VIEW_LABELS: Readonly<Record<View, MessageKey>> = {
  home: "overview.title",
  questions: "shell.tabQuestions",
  dashboard: "shell.tabDashboard",
  chat: "shell.tabChat",
  detail: "detail.title",
  settings: "settings.title",
  repos: "overview.side",
  repo: "overview.repoTitle",
  repoSettings: "repoSettings.title",
};

/**
 * Name of a tab; also the back label of every page opened from it (#84). Pages name themselves,
 * so Back from a page opened on top of another one names that page (#492).
 */
export function tabLabel(view: View): string {
  return t(VIEW_LABELS[view]);
}
