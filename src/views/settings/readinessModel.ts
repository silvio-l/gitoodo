// View model of the repo readiness checklist (#380): what each item shows and which action it
// offers. Pure; the panel (Readiness.tsx) only renders it. The forge settings pages are derived
// from the account's base URL; nothing here reaches the network.

import type { ReadinessItem, ReadinessItemId, ReadinessReason } from "../../core/api";
import type { ForgeKind } from "../../core/types";
import { forgeLinks } from "../workerAccount/model";
import { inRecommendedOrder } from "./recommendedSettings";

/** What the state line says: `unreadable` splits into "forge cannot" and "token may not". */
export type ReadinessTone = "fits" | "needs-change" | "denied" | "unsupported";

/** What the user can do about an item. */
type ReadinessAction =
  /** Nothing to do. */
  | { readonly kind: "none" }
  /** Gitoodo changes it after a confirmation. */
  | { readonly kind: "fix" }
  /** The user changes it in the forge: steps plus the settings page. */
  | { readonly kind: "manual"; readonly url: string }
  /** Gitoodo cannot read it; the user may look it up in the forge. */
  | { readonly kind: "look"; readonly url: string };

export interface ReadinessRow {
  readonly id: ReadinessItemId;
  readonly tone: ReadinessTone;
  readonly action: ReadinessAction;
  readonly reason: ReadinessReason | null;
  /** Detail the reason names (current branch, fallback style, missing labels), if any. */
  readonly detail: string | null;
}

/** The web origin of the forge, without trailing slash (GitHub Enterprise drops `/api/v3`). */
export function forgeWebBase(kind: ForgeKind, baseUrl: string): string {
  const base = baseUrl.trim().replace(/\/+$/, "");
  if (kind !== "github") return base;
  if (/^(https?:\/\/)?(www\.|api\.)?github\.com$/i.test(base) || base === "") {
    return "https://github.com";
  }
  return base.replace(/\/api\/v3$/i, "");
}

/** The forge page where `item` of `repo` (full name) is set. */
export function settingsUrl(
  kind: ForgeKind,
  baseUrl: string,
  repo: string,
  item: ReadinessItemId,
): string {
  const web = forgeWebBase(kind, baseUrl);
  const home = `${web}/${repo}`;
  // Write access: the same page the worker account guide opens (#764), named in one place.
  if (item === "worker-push") return forgeLinks(kind, baseUrl).access(repo);
  switch (kind) {
    case "gitea":
      switch (item) {
        case "token-permissions":
          return `${web}/user/settings/applications`;
        case "target-branch":
        case "branch-protection":
        case "required-checks":
        case "merge-account":
        case "reporting-checks":
        case "approvals":
        case "base-push":
        case "review-check":
        case "approvals-check":
          return `${home}/settings/branches`;
        case "merge-styles":
        case "delete-branch-after-merge":
          return `${home}/settings`;
        case "labels":
          return `${home}/labels`;
      }
      break;
    case "github":
      switch (item) {
        case "token-permissions":
          return `${web}/settings/tokens`;
        case "target-branch":
        case "merge-styles":
        case "delete-branch-after-merge":
          return `${home}/settings`;
        case "branch-protection":
        case "required-checks":
        case "merge-account":
        case "reporting-checks":
        case "approvals":
        case "base-push":
        case "review-check":
        case "approvals-check":
          return `${home}/settings/branches`;
        case "labels":
          return `${home}/labels`;
      }
      break;
    case "gitlab":
      switch (item) {
        case "token-permissions":
          return `${web}/-/user_settings/personal_access_tokens`;
        case "target-branch":
        case "branch-protection":
        case "merge-account":
        case "base-push":
          return `${home}/-/settings/repository`;
        case "merge-styles":
        case "delete-branch-after-merge":
        case "required-checks":
        case "reporting-checks":
        case "approvals":
        case "review-check":
        case "approvals-check":
          return `${home}/-/settings/merge_requests`;
        case "labels":
          return `${home}/-/labels`;
      }
  }
}

/** One row per item, in the order of the shared recommended settings (#430). */
export function readinessRows(
  items: readonly ReadinessItem[],
  kind: ForgeKind,
  baseUrl: string,
  repo: string,
): ReadinessRow[] {
  return inRecommendedOrder(items).map((item) => {
    const url = settingsUrl(kind, baseUrl, repo, item.id);
    const tone: ReadinessTone =
      item.state === "unreadable"
        ? item.reason === "denied"
          ? "denied"
          : "unsupported"
        : item.state;
    let action: ReadinessAction;
    if (item.state === "fits") action = { kind: "none" };
    else if (item.state === "unreadable") action = { kind: "look", url };
    else if (item.fixable) action = { kind: "fix" };
    else action = { kind: "manual", url };
    return { id: item.id, tone, action, reason: item.reason, detail: item.detail };
  });
}

/** How many items fit, and how many were judged at all (unreadable ones are left out). */
export function readinessSummary(rows: readonly ReadinessRow[]): {
  readonly fits: number;
  readonly judged: number;
} {
  const judged = rows.filter((r) => r.tone === "fits" || r.tone === "needs-change");
  return { fits: judged.filter((r) => r.tone === "fits").length, judged: judged.length };
}
