import type { OverlapWait } from "../../core/types";
import { t } from "../../i18n";

/**
 * The hover text of a queue row whose issue waits for a running branch with the same files
 * (#1576): "waits for #N, same files: a, b". `undefined` when it does not wait, so the row keeps
 * no tooltip; nothing shows without hovering.
 */
export function overlapWaitHint(wait: OverlapWait | null | undefined): string | undefined {
  if (wait === null || wait === undefined) return undefined;
  return t("dashboard.orchOverlapWait", {
    other: String(wait.other),
    files: wait.files.join(", "),
  });
}

/**
 * The hover text of a board row (#1112): its full title, which the row cuts after two lines, then
 * the overlap wait, if any, on a line of its own.
 */
export function boardItemHint(title: string, wait: OverlapWait | null | undefined): string {
  const hint = overlapWaitHint(wait);
  return hint === undefined ? title : `${title}\n${hint}`;
}
