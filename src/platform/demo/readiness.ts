// Repo readiness in the browser demo (#380, #942). One GitHub repo, observed at first, has a base
// branch rule that holds the autopilot back: the merge account is missing from the push
// restrictions, and two approvals are required. Switching its autopilot on shows the setup check
// notice; "Allow the merge account" works there (the demo token is an admin of that repo). Every
// other repo returns an empty checklist, as before.

import type { ReadinessItem, ReadinessItemId } from "../../core/api";
import { REPOS } from "./data";

/** The repo whose rule needs a change; the second GitHub repo, which starts out observed. */
const SETUP_CHECK_REPO = REPOS.filter((r) => r.account === "demo-github")[1];

const FITTING: readonly ReadinessItemId[] = [
  "token-permissions",
  "target-branch",
  "merge-styles",
  "delete-branch-after-merge",
  "branch-protection",
  "required-checks",
  "labels",
  "worker-push",
  "reporting-checks",
];

let allowed = false;

function fits(id: ReadinessItemId): ReadinessItem {
  return { id, state: "fits", reason: null, detail: null, fixable: false };
}

function checklist(): readonly ReadinessItem[] {
  return [
    ...FITTING.map(fits),
    allowed
      ? fits("merge-account")
      : {
          id: "merge-account",
          state: "needs-change",
          reason: "merge-account-not-allowed",
          detail: "gitoodo-bot",
          fixable: true,
        },
    {
      id: "approvals",
      state: "needs-change",
      reason: "approvals-required",
      detail: "2",
      fixable: false,
    },
  ];
}

function ours(args: Readonly<Record<string, unknown>>): boolean {
  return (
    SETUP_CHECK_REPO !== undefined &&
    args["account"] === SETUP_CHECK_REPO.account &&
    args["repo"] === SETUP_CHECK_REPO.fullName
  );
}

export const readinessHandlers: Readonly<
  Record<string, (args: Readonly<Record<string, unknown>>) => unknown>
> = {
  repo_readiness: (args) => (ours(args) ? checklist() : []),
  repo_readiness_fix: (args) => {
    if (!ours(args)) return [];
    if (args["item"] === "merge-account") allowed = true;
    return checklist();
  },
};
