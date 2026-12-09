// The card for a published release that still holds open issues (#2994) in the browser demo: the
// first repository has a release that is out already, with two issues left in it. Moving them
// closes the release and the card goes, like the core does on the forge.

import type { Finding, RepoModel } from "../../core/types";

type Args = Readonly<Record<string, unknown>>;

const MILESTONE = { id: 901, title: "v1.4.0" } as const;
const NEXT = { id: 902, title: "v1.5.0" } as const;
const ISSUES: readonly number[] = [104, 109];

/** The ids of the repositories whose card was settled in this session. */
const settled = new Set<string>();

/** The core's `stale` refusal: the repository changed since the card was shown. */
class Stale extends Error {
  readonly kind = "orchestrator";
  readonly reason = "stale";
}

const key = (account: string, repo: string) => `${account}\n${repo}`;

/** The demo's finding, as the core sends it. */
export const DEMO_PUBLISHED_FINDING: Finding = {
  kind: "published_release",
  fingerprint: `published-release:${String(MILESTONE.id)}=${MILESTONE.title}@open:${ISSUES.join(",")}`,
  subjects: [{ id: MILESTONE.id, title: MILESTONE.title }],
  issues: ISSUES,
  options: [
    {
      id: `move:${String(NEXT.id)}`,
      action: "move_open",
      subject: { id: NEXT.id, title: NEXT.title },
      recommended: true,
    },
    { id: "move:none", action: "move_open", subject: null, recommended: false },
    { id: "leave", action: "leave", subject: null, recommended: false },
  ],
};

/** `repo` with the demo's card, unless it was moved on already or is not the first repository. */
export function withDemoFinding(repo: RepoModel, first: boolean): RepoModel {
  if (!first || settled.has(key(repo.account_id, repo.full_name))) return repo;
  return { ...repo, findings: [...(repo.findings ?? []), DEMO_PUBLISHED_FINDING] };
}

/** `apply_finding` of the demo: the number of issues moved; a stale print is refused. */
export function applyDemoFinding(args: Args): number {
  const account = String(args["account"]);
  const repo = String(args["repo"]);
  if (args["option"] === "leave") return 0;
  if (
    args["kind"] !== DEMO_PUBLISHED_FINDING.kind ||
    args["fingerprint"] !== DEMO_PUBLISHED_FINDING.fingerprint ||
    settled.has(key(account, repo))
  ) {
    throw new Stale("the repository changed");
  }
  settled.add(key(account, repo));
  return ISSUES.length;
}

/** Forgets what was settled (tests). */
export function resetDemoFindings(): void {
  settled.clear();
}
