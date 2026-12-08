// Pure helpers for backing up and loading the settings (src-tauri/src/transfer.rs). The file
// format and its checks live in Rust; this maps their results to text keys for the UI.

import type { AccountConfig, ImportPreview } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** Why a settings file or the backup was refused, as the UI tells it. */
export type Rejection = "broken" | "foreign" | "newer" | "no_backup" | "io" | "failed";

const REASONS: Readonly<Record<string, Rejection>> = {
  not_json: "broken",
  invalid_content: "broken",
  too_large: "broken",
  foreign_file: "foreign",
  newer_version: "newer",
  no_backup: "no_backup",
  io: "io",
};

/** Maps a rejected command (`CmdError` with kind `import_rejected` and a `reason`). */
export function rejection(err: unknown): Rejection {
  if (typeof err !== "object" || err === null) return "failed";
  if (!("kind" in err) || err.kind !== "import_rejected") return "failed";
  const reason = "reason" in err && typeof err.reason === "string" ? err.reason : "";
  return REASONS[reason] ?? "failed";
}

export const REJECTION_KEYS: Readonly<Record<Rejection, MessageKey>> = {
  broken: "settings.transferBroken",
  foreign: "settings.transferForeign",
  newer: "settings.transferNewer",
  no_backup: "settings.transferNoBackup",
  io: "settings.transferIo",
  failed: "settings.transferFailed",
};

/** Setting names of `Settings::changed_keys` (crates/core) to their row labels. */
const SETTING_KEYS: Readonly<Record<string, MessageKey>> = {
  poll_interval_secs: "settings.interval",
  notifications: "settings.notifications",
  language: "settings.language",
  theme: "settings.theme",
  text_size: "settings.textSize",
  autostart: "settings.autostart",
  global_shortcut: "settings.shortcut",
  views: "settings.views",
  disabled_repos: "settings.repos",
  log_level: "settings.transferLogLevel",
  log_budget_mb: "settings.transferLogLevel",
  log_max_age_days: "settings.transferLogLevel",
  list_prefs: "settings.transferListPrefs",
};

/**
 * Labels of the settings an import changes, in a stable order and without duplicates. Accounts
 * are listed apart (added/removed); unknown names from a newer core fall back to one entry.
 */
export function changedSettingKeys(changed: readonly string[]): MessageKey[] {
  const keys: MessageKey[] = [];
  for (const name of changed) {
    if (name === "accounts") continue;
    const key = SETTING_KEYS[name] ?? "settings.transferOther";
    if (!keys.includes(key)) keys.push(key);
  }
  return keys;
}

/** True when the file would change nothing at all. */
export function previewIsEmpty(preview: ImportPreview): boolean {
  return (
    preview.accounts_added.length === 0 &&
    preview.accounts_removed.length === 0 &&
    changedSettingKeys(preview.changed_settings).length === 0
  );
}

/** Accounts of `list` whose token is missing, in list order. */
export function accountsWithoutToken(
  list: readonly AccountConfig[],
  missing: readonly string[],
): AccountConfig[] {
  const ids = new Set(missing);
  return list.filter((a) => ids.has(a.id));
}

/** Suggested file name of an export, dated in local time: `gitoodo-settings-2026-11-09.json`. */
export function exportFileName(now: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  return `gitoodo-settings-${date}.json`;
}
