// Accessible name of a row in "Fragen an mich" (#1067): it carries every state word the row shows.

import { t } from "../../i18n";

export interface RowNameParts {
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  /** The row shows the unseen dot. */
  readonly unseen: boolean;
  /** The row shows the "Aufgabe" / "Task" tag. */
  readonly task: boolean;
  /** The row shows the "Überfällig" / "Overdue" tag. */
  readonly overdue: boolean;
  /** Relative age as the row shows it ("3 days ago"), empty when unknown. */
  readonly age: string;
}

/**
 * The name in the order a sighted user reads the row: unseen, title, tags, age. The age keeps the
 * relative wording of the row and sits in "asked {age}" (and its translations), so it never reads
 * "waiting since 3 days ago".
 */
export function questionRowName(parts: RowNameParts): string {
  const { repo, number, title } = parts;
  return [
    parts.unseen ? t("shell.unseen") : null,
    t("questions.rowLabel", { repo, number, title }),
    parts.task ? t("tasks.title") : null,
    parts.overdue ? t("reminder.overdue") : null,
    parts.age === "" ? null : t("questions.rowAsked", { age: parts.age }),
  ]
    .filter((part) => part !== null)
    .join(", ");
}
