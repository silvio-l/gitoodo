// Repository findings in the overview (#477): which ones still show, how a dismissal is kept and
// how a failed repair reads. Pure apart from the device storage, so the rules are tested without UI.

import type { Finding, RepairOption, RepoModel } from "../../core/types";

const STORAGE_KEY = "gitoodo.dismissedFindings";

/** Why a repair did not happen; `forge` carries the forge's own message. */
export type RepairFailure =
  | { readonly reason: "stale"; readonly detail: null }
  | { readonly reason: "forge"; readonly detail: string | null };

/** Key of a dismissal: the repository and the state the user saw. */
export function dismissalKey(repo: Pick<RepoModel, "account_id" | "full_name">, finding: Finding) {
  return `${repo.account_id}/${repo.full_name}#${finding.kind}:${finding.fingerprint}`;
}

/** Dismissed keys of this device; an empty set when storage is unavailable. */
export function loadDismissed(): ReadonlySet<string> {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    return new Set(
      Array.isArray(parsed) ? parsed.filter((k): k is string => typeof k === "string") : [],
    );
  } catch {
    return new Set();
  }
}

export function saveDismissed(keys: ReadonlySet<string>): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify([...keys]));
  } catch {
    // Without storage the finding shows again after a restart; nothing else depends on it.
  }
}

/**
 * The findings of a repository that are not dismissed. A changed state has a new fingerprint, so
 * its dismissal no longer matches and the finding shows again.
 */
export function visibleFindings(
  repo: RepoModel,
  dismissed: ReadonlySet<string>,
): readonly Finding[] {
  return (repo.findings ?? []).filter((f) => !dismissed.has(dismissalKey(repo, f)));
}

/** The options that change something; "leave as is" is a dismissal handled by the view. */
export function repairOptions(finding: Finding): readonly RepairOption[] {
  return finding.options.filter((o) => o.action !== "leave");
}

/** Maps a failed `apply_finding` call. `stale` means the repository changed since it was shown. */
export function repairFailure(err: unknown): RepairFailure {
  if (typeof err !== "object" || err === null) return { reason: "forge", detail: null };
  const { kind, reason, message } = err as { kind?: unknown; reason?: unknown; message?: unknown };
  if (kind === "orchestrator" && reason === "stale") return { reason: "stale", detail: null };
  const detail = typeof message === "string" && message.trim() !== "" ? message.trim() : null;
  return { reason: "forge", detail };
}

/**
 * Title of the milestone an option keeps open. Rust sends the whole subject; the finding's own
 * subject list is the fallback, so a button never reads "keep “” open" (#1218).
 */
export function keptTitle(finding: Finding, option: RepairOption): string {
  const kept = option.subject;
  if (kept === undefined || kept === null) return "";
  if (kept.title !== "") return kept.title;
  return finding.subjects.find((s) => s.id === kept.id)?.title ?? "";
}
