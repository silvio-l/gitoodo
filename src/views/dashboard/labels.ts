import type { LabelChange, LabelInfo } from "../../core/api";

/** Labels the picker offers: every repo label that does not stand for a status (#201). */
export function pickable(available: readonly LabelInfo[]): readonly LabelInfo[] {
  return available.filter((label) => label.status === null);
}

/**
 * What to add and remove so the issue carries exactly `chosen` among the pickable labels.
 * Status labels are left alone (the status select sets them); names compare case-insensitively.
 */
export function labelDiff(
  current: readonly string[],
  chosen: ReadonlySet<string>,
  available: readonly LabelInfo[],
): LabelChange {
  const lower = (name: string) => name.toLowerCase();
  const has = new Set(current.map(lower));
  const picked = new Set([...chosen].map(lower));
  const names = pickable(available).map((label) => label.name);
  return {
    add: names.filter((name) => picked.has(lower(name)) && !has.has(lower(name))),
    remove: current.filter(
      (name) => !picked.has(lower(name)) && names.some((n) => lower(n) === lower(name)),
    ),
  };
}
