/** Cause of a failed item load; never the send texts of the write calls. */
import type { CmdError } from "../../core/types";
import { t } from "../../i18n";

export function loadErrorText(error: unknown): string {
  const kind =
    typeof error === "object" && error !== null && "kind" in error
      ? (error as CmdError).kind
      : undefined;
  if (kind === "forge_unreachable") return t("repoItems.sheetLoadUnreachable");
  if (kind === "token_rejected" || kind === "token_forbidden") {
    return t("repoItems.sheetLoadForbidden");
  }
  return t("repoItems.sheetLoadOther");
}
