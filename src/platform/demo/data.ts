// Demo data for the browser adapter (#490): invented accounts, owners and repositories on the
// reserved `.test` domain. Nothing here is real: no hosts, tokens, logins or personal data.

import type { Question, QuestionBlock } from "../../question/types";
import type {
  AccountConfig,
  ChecklistItem,
  Comment,
  ChecksState,
  ForgeWrite,
  HostWait,
  IntakeReason,
  LeaseHolder,
  LinkedPull,
  IssueRow,
  IssueState,
  Mergeable,
  PullStatus,
  QuestionEntry,
  IssueModel,
  ReadModel,
  Readiness,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReason,
  ReleaseReport,
  RepoCounts,
  RepoModel,
  Settings,
  SnapshotEvent,
  ResolverView,
  StepStatus,
  Stall,
  StallCause,
} from "../../core/types";

/** Fixed "now" offset base so relative times look alive while the data stays deterministic. */
const NOW = Date.now();
const hoursAgo = (h: number): string => new Date(NOW - h * 3_600_000).toISOString();

export const ACCOUNTS: readonly AccountConfig[] = [
  {
    id: "demo-forgejo",
    kind: "gitea",
    label: "Forgejo (demo)",
    base_url: "https://forgejo.demo.test",
    login: "alex",
  },
  {
    id: "demo-github",
    kind: "github",
    label: "GitHub (demo)",
    base_url: "https://github.demo.test",
    login: "alex-dev",
  },
  {
    id: "demo-gitlab",
    kind: "gitlab",
    label: "GitLab (demo)",
    base_url: "https://gitlab.demo.test",
    login: "alex",
  },
  {
    id: "demo-gitea",
    kind: "gitea",
    label: "Gitea (demo)",
    base_url: "https://gitea.demo.test",
    login: "alex",
  },
];

const NAMES = [
  "atlas",
  "beacon",
  "compass",
  "delta",
  "ember",
  "falcon",
  "garnet",
  "harbor",
  "iris",
  "juniper",
  "kestrel",
  "lumen",
  "meridian",
  "nimbus",
  "orbit",
  "prism",
  "quartz",
  "relay",
  "sable",
  "tundra",
];
const SUFFIXES = ["api", "web", "app", "cli", "docs", "infra", "mobile", "worker"];

interface RepoSpec {
  readonly account: string;
  readonly fullName: string;
}

const OWNERS: Readonly<Record<string, readonly string[]>> = {
  "demo-forgejo": ["alex", "homelab", "tools-team"],
  "demo-github": ["alex-dev", "open-widgets", "acme-labs"],
  "demo-gitlab": ["alex", "platform", "data-guild"],
  "demo-gitea": ["alex", "garden", "workshop"],
};

/** 60 repositories spread evenly over the accounts and their owners. */
export const REPOS: readonly RepoSpec[] = ACCOUNTS.flatMap((account, a) => {
  const owners = OWNERS[account.id] ?? [];
  return Array.from({ length: 15 }, (_, i) => {
    const owner = owners[i % owners.length] ?? "alex";
    const name = `${NAMES[(a * 5 + i * 3) % NAMES.length] ?? "demo"}-${SUFFIXES[(i + a) % SUFFIXES.length] ?? "app"}`;
    return { account: account.id, fullName: `${owner}/${name}` };
  });
});

const STATUS_ORDER: readonly IssueState[] = [
  "open",
  "in_progress",
  "in_review",
  "blocked",
  "needs_user",
];
const STATUS_LABEL: Readonly<Record<IssueState, string>> = {
  open: "status/open",
  in_progress: "status/in-progress",
  in_review: "status/in-review",
  blocked: "status/blocked",
  needs_user: "status/needs-you",
};
const CHECKS: readonly ChecksState[] = ["success", "success", "pending", "failure", "none"];
const MERGEABLE: readonly Mergeable[] = ["yes", "yes", "blocked", "conflict", "unknown"];
const TITLES = [
  "Cache the repository listing between polls",
  "Handle rate limits with a visible countdown",
  "Split the settings page by section",
  "Fix flicker when the window regains focus",
  "Add a keyboard shortcut for the next question",
  "Document the webhook setup",
  "Retry failed label changes",
  "Show the author of the last comment",
  "Reduce startup time on slow disks",
  "Support self-hosted instances behind a proxy",
];

/**
 * Issues of the first repo mirrored from an outside reporter (#1853): one pasted from a GitHub
 * notification mail, one naming an origin on a forge no demo account reaches, one reported by
 * e-mail through the bug form (#2066).
 */
const REPORTED: readonly (Pick<IssueRow, "title" | "body"> | undefined)[] = [
  {
    title: "Export button does nothing after the update",
    body: [
      "octo-reporter created an issue (acme/widget#164)",
      "",
      "Since the last update, clicking **Export** does nothing on Windows 11. No file, no error.",
      "It worked in the version before. Restarting the app does not help.",
      "",
      "—",
      "Reply to this email directly, view it on GitHub, or unsubscribe.",
      "You are receiving this because you are subscribed to this thread.",
    ].join("\n"),
  },
  {
    title: "Dark mode text is hard to read in the sidebar",
    body: [
      "Extern: https://codeberg.org/widget-fans/widget/issues/31",
      "",
      "Reported by lena-k: in dark mode the sidebar text is grey on grey and barely readable.",
    ].join("\n"),
  },
  {
    title: "Import stops halfway through large CSV files",
    body: [
      "## What happened",
      "",
      "Importing a CSV file with about 20,000 rows stops at roughly half without a message.",
      "",
      "## Source",
      "",
      "Reported externally by Tomás Pérez <tomas.perez@example.com>.",
      "Extern: mailto:tomas.perez@example.com",
    ].join("\n"),
  },
];

function webBase(account: string): string {
  return ACCOUNTS.find((a) => a.id === account)?.base_url ?? "https://forge.demo.test";
}

function repoIssues(spec: RepoSpec, seed: number): { issues: IssueRow[]; pulls: PullStatus[] } {
  const base = `${webBase(spec.account)}/${spec.fullName}`;
  const count = 2 + (seed % 5);
  const issues: IssueRow[] = Array.from({ length: count }, (_, i) => {
    const status = STATUS_ORDER[(seed + i) % STATUS_ORDER.length] ?? "open";
    const number = 10 + i * 3 + (seed % 7);
    return {
      number,
      // Step 3 is coprime to the ten titles: up to ten issues of one repo never share a title.
      title: TITLES[(seed + i * 3) % TITLES.length] ?? "Demo issue",
      html_url: `${base}/issues/${number}`,
      status: { status, source: i % 2 === 0 ? "standard_label" : "mapping" },
      stale: (seed + i) % 6 === 0,
      last_movement: hoursAgo(2 + ((seed + i) % 9) * 11),
      assignees: i % 2 === 0 ? ["alex"] : [],
      labels: [STATUS_LABEL[status], i % 2 === 0 ? "kind/bug" : "kind/feature"],
      body: `Steps and context for #${String(number)}. Seen on ${i % 2 === 0 ? "macOS" : "Windows"} after the last update.`,
      ...(spec === REPOS[0] ? REPORTED[i] : undefined),
    };
  });
  const pulls: PullStatus[] = Array.from({ length: seed % 3 }, (_, i) => {
    const number = 60 + i * 4 + (seed % 5);
    const checks = CHECKS[(seed + i) % CHECKS.length] ?? "none";
    return {
      number,
      title: `Pull: ${TITLES[(seed + i + 3) % TITLES.length] ?? "change"}`,
      html_url: `${base}/pulls/${number}`,
      linked_issues: [issues[i]?.number ?? 10],
      checks,
      failed_checks:
        checks === "failure"
          ? [
              {
                name: "ci/test",
                description: "Failing after 2m",
                url: `${base}/actions/runs/${String(number)}`,
              },
            ]
          : [],
      mergeable: MERGEABLE[(seed + i) % MERGEABLE.length] ?? "unknown",
      body: `Closes #${String(issues[i]?.number ?? 10)}.`,
      labels: ["kind/feature"],
      updated_at: hoursAgo(1 + i * 5),
    };
  });
  return { issues, pulls };
}

/**
 * The seed of a repo's demo issues. The dashboard rows (the repo page's list) and the read model
 * (the sidebar's lines, the workers) use the same one, so both name the same issues.
 */
function seedOf(spec: RepoSpec): number {
  return REPOS.filter((r) => r.account === spec.account).indexOf(spec) + spec.account.length;
}

/** The demo issues of `spec`, as the dashboard and the read model both see them. */
const demoIssues = (spec: RepoSpec) => repoIssues(spec, seedOf(spec));

function dashboardRow(spec: RepoSpec): RepoCounts {
  const { issues, pulls } = demoIssues(spec);
  const base = `${webBase(spec.account)}/${spec.fullName}`;
  return {
    full_name: spec.fullName,
    counts: STATUS_ORDER.map((status) => ({
      label: STATUS_LABEL[status],
      open: issues.filter((i) => i.status.status === status).length,
      url: `${base}/issues?labels=${STATUS_LABEL[status]}`,
    })),
    pulls,
    issues,
  };
}

const q = (
  number: number,
  text: string,
  options: readonly [string, string][],
  recommended: readonly string[],
  kind: "single" | "multiple" = "single",
): Question => ({
  number,
  kind,
  text,
  recommended,
  options: options.map(([label, consequence], i) => ({
    key: (["a", "b", "c", "d"] as const)[i] ?? "a",
    label,
    consequence,
  })),
});

const block = (
  id: string,
  kind: QuestionBlock["kind"],
  context: readonly string[],
  questions: readonly Question[],
  deadline?: string,
): QuestionBlock => ({
  version: 2,
  id,
  kind,
  origin: "strict",
  mention: "alex",
  addressee: undefined,
  context,
  deadline,
  questions,
});

const comment = (
  id: number,
  author: string,
  body: string,
  hours: number,
  url: string,
): Comment => ({
  id,
  author,
  body,
  created_at: hoursAgo(hours),
  html_url: `${url}#comment-${id}`,
});

function questionFor(
  spec: RepoSpec,
  number: number,
  title: string,
  blocks: readonly QuestionBlock[],
  waitingHours: number,
  kind: "issue" | "pull" = "issue",
): QuestionEntry {
  const url = `${webBase(spec.account)}/${spec.fullName}/${kind === "pull" ? "pulls" : "issues"}/${number}`;
  return {
    repo: spec.fullName,
    number,
    title,
    url,
    last_commenter: "worker-claude",
    waiting_since: hoursAgo(waitingHours),
    blocks,
    kind,
    body: `The worker is blocked on a decision.\n\nSee the question below; it needs one answer from you.`,
    comments: [comment(900 + number, "worker-claude", workerComment(blocks), waitingHours, url)],
  };
}

/**
 * The worker's comment that holds the block, with the explanation a card shows beside it (#949).
 * Only the marker matters here; the parsed blocks come with the entry.
 */
function workerComment(blocks: readonly QuestionBlock[]): string {
  const first = blocks[0];
  if (first === undefined) return "Waiting for your decision.";
  return [
    "I read the code and the issue before asking. Both ways work today; they differ in what the next change costs.",
    "",
    "The details are in the options below; nothing is changed until you answer.",
    "",
    `<!-- gitoodo:questions v2 id="${first.id}" kind="worker" -->`,
    "<!-- /gitoodo:questions -->",
  ].join("\n");
}

/** The box of a task-list line, as `checklist` in crates/core/src/human_task.rs reads it. */
const TASK_ITEM = /^\s*(?:[-*+]|\d{1,9}[.)]) {1,4}\[([ xX])\](?:\s+(.*))?$/;

/** Task-list items of a demo body (the demo has no code fences or comments in them). */
export function demoChecklist(body: string): readonly ChecklistItem[] {
  const items: { index: number; text: string; checked: boolean }[] = [];
  for (const line of body.split("\n")) {
    const match = TASK_ITEM.exec(line);
    if (match === null) continue;
    items.push({
      index: items.length,
      text: (match[2] ?? "").trim(),
      checked: match[1] !== " ",
    });
  }
  return items;
}

/** The one step a demo task names (#949); only the first task carries one. */
function toDo(url: string, number: number): Comment[] {
  if (number !== 838) return [];
  return [
    comment(
      950 + number,
      "worker-claude",
      "Everything I can do is done.\n\n**To do:** sign in to the developer portal and delete the two old App IDs.",
      20,
      url,
    ),
  ];
}

/**
 * A task for the human: `needs-human` without a question block (a hands-on step, not a decision).
 * Its acceptance checklist is the body's task list.
 */
function taskFor(
  spec: RepoSpec,
  number: number,
  title: string,
  body: string,
  waitingHours: number,
) {
  const entry = questionFor(spec, number, title, [], waitingHours);
  return { ...entry, body, checklist: demoChecklist(body), comments: toDo(entry.url, number) };
}

function tasksOf(account: string): QuestionEntry[] {
  const repos = REPOS.filter((r) => r.account === account);
  const at = (i: number): RepoSpec => repos[i % repos.length] ?? { account, fullName: "alex/demo" };
  switch (account) {
    case "demo-forgejo":
      return [
        taskFor(
          at(0),
          838,
          "Delete the old App IDs and profiles after the new build is confirmed",
          [
            "The new bundle ID is live. Remove what the old one left behind in the developer portal; only a person with the account can do this.",
            "",
            "## Acceptance",
            "",
            "- [x] New build confirmed on TestFlight",
            "- [ ] Old App IDs deleted in the developer portal",
            "- [ ] Old provisioning profiles revoked",
            "- [ ] Old keychain entries removed on the build Mac",
          ].join("\n"),
          30,
        ),
      ];
    case "demo-github":
      return [
        taskFor(
          at(2),
          241,
          "Renew the signing certificate before it expires",
          "The release certificate expires on 2026-12-01. Create a new one in the developer account and store it in the CI secrets. No agent has access to the account.",
          74,
        ),
      ];
    default:
      return [];
  }
}

function questionsOf(account: string): QuestionEntry[] {
  const repos = REPOS.filter((r) => r.account === account);
  const at = (i: number): RepoSpec => repos[i % repos.length] ?? { account, fullName: "alex/demo" };
  switch (account) {
    case "demo-forgejo":
      return [
        questionFor(
          at(0),
          41,
          "Which storage backend for the cache?",
          [
            block(
              "b1",
              "worker",
              ["The cache needs to survive restarts.", "Two options were prototyped."],
              [
                q(
                  1,
                  "Which backend should hold the cache?",
                  [
                    ["SQLite file", "Simple, one file, no extra service."],
                    ["Embedded key-value store", "Faster, but adds a dependency."],
                    ["Keep it in memory", "No persistence; cold start after every restart."],
                  ],
                  ["a"],
                ),
                q(2, "Should stale entries be purged on start?", [], ["yes"]),
              ].map((x, i) =>
                i === 1
                  ? { number: 2, kind: "yesno" as const, text: x.text, recommended: x.recommended }
                  : x,
              ),
              "2026-12-01",
            ),
          ],
          5,
        ),
        questionFor(
          at(2),
          17,
          "Release the 2.0 migration this week?",
          [
            block(
              "b1",
              "approval",
              ["The migration is reviewed and green."],
              [
                {
                  number: 1,
                  kind: "yesno",
                  text: "Approve the release of the 2.0 migration?",
                  recommended: ["yes"],
                },
              ],
            ),
          ],
          26,
        ),
      ];
    case "demo-github":
      return [
        questionFor(
          at(1),
          233,
          "Naming of the public API",
          [
            block(
              "b1",
              "clarification",
              ["The issue does not say whether routes are plural."],
              [
                q(
                  1,
                  "How should the routes be named?",
                  [
                    ["Plural nouns", "/widgets, /widgets/{id}"],
                    ["Singular nouns", "/widget, /widget/{id}"],
                  ],
                  ["a"],
                ),
                {
                  number: 2,
                  kind: "text",
                  text: "Anything else the worker should know about versioning?",
                  recommended: [],
                },
              ],
            ),
          ],
          3,
        ),
        questionFor(
          at(4),
          87,
          "Which platforms to test on?",
          [
            block(
              "b1",
              "worker",
              ["CI minutes are limited."],
              [
                q(
                  1,
                  "Which targets should run on every push?",
                  [
                    ["Linux", "Fastest runner."],
                    ["macOS", "Slower, covers the desktop build."],
                    ["Windows", "Slowest, catches path bugs."],
                  ],
                  ["a", "b"],
                  "multiple",
                ),
              ],
            ),
          ],
          52,
          "pull",
        ),
      ];
    case "demo-gitlab":
      return [
        questionFor(
          at(3),
          12,
          "Delete the legacy export?",
          [
            block(
              "b1",
              "approval",
              ["No caller was found in the last 90 days."],
              [
                {
                  number: 1,
                  kind: "yesno",
                  text: "Remove the legacy CSV export?",
                  recommended: ["yes"],
                },
              ],
            ),
          ],
          8,
        ),
      ];
    default:
      return [
        questionFor(
          at(5),
          5,
          "Pick the logo variant",
          [
            block(
              "b1",
              "clarification",
              ["Two drafts exist."],
              [
                q(
                  1,
                  "Which logo goes into the README?",
                  [
                    ["Round badge", "Works at small sizes."],
                    ["Wordmark", "Needs more width."],
                  ],
                  [],
                ),
              ],
            ),
          ],
          70,
        ),
      ];
  }
}

/** Authors of the demo's foreign contributions: the forge's Actions bot, deleted accounts, people. */
const INTAKE_AUTHORS = [
  "forgejo-actions",
  "Ghost",
  "Ghost",
  "sam-contrib",
  "forgejo-actions",
  "lee",
];

/**
 * `?intake=N`: N open approvals of foreign contributions (#705) in the first Forgejo account, for
 * the bundled approvals with many items; every fifth is a follow-up a worker proposed (#950). Off
 * by default.
 */
function intakeDemo(account: string): QuestionEntry[] {
  const search = typeof location === "undefined" ? "" : location.search;
  const count = Number(new URLSearchParams(search).get("intake") ?? "0");
  if (account !== "demo-forgejo" || !Number.isFinite(count) || count <= 0) return [];
  const repos = REPOS.filter((r) => r.account === account).slice(0, 4);
  return Array.from({ length: Math.min(count, 500) }, (_, i) => {
    const spec = repos[i % repos.length] ?? { account, fullName: "alex/demo" };
    const followUp = i % 5 === 4;
    const author = followUp ? "gitoodo-bot" : (INTAKE_AUTHORS[i % INTAKE_AUTHORS.length] ?? "lee");
    const title = followUp
      ? `Cache the parsed config between runs (${String(i + 1)})`
      : author === "forgejo-actions"
        ? `Full run lab/full-ubu red on dev (${String(i + 1)})`
        : `Contribution ${String(i + 1)}: improve the setup notes`;
    const entry = questionFor(
      spec,
      300 + i,
      title,
      [
        block(
          `intake-approval-1`,
          "approval",
          [
            followUp
              ? "A Gitoodo worker proposed this follow-up while working on another issue."
              : "A maintainer decides before an AI agent works on it.",
          ],
          [
            {
              number: 1,
              kind: "yesno",
              text: `Should Gitoodo work on "${title}"?`,
              recommended: [],
            },
          ],
        ),
      ],
      2 + (i % 40),
    );
    const body = followUp
      ? `${entry.body}\n\n<!-- gitoodo:follow-up parent=${String(299 + i)} -->`
      : entry.body;
    return { ...entry, author, body, last_commenter: "gitoodo-bot" };
  });
}

/** A query number of the demo's address (`?followUps=4`), 0 when absent or invalid. */
function queryCount(name: string): number {
  const search = typeof location === "undefined" ? "" : location.search;
  const count = Number(new URLSearchParams(search).get(name) ?? "0");
  return Number.isFinite(count) && count > 0 ? Math.min(Math.floor(count), 500) : 0;
}

/**
 * `?followUps=N&followUpRepos=K`: N follow-ups workers proposed, waiting for approval in the
 * first K repositories (default 1) of the first Forgejo account, for the follow-up card with one
 * or several repository groups. Off by default.
 */
function followUpDemo(account: string): QuestionEntry[] {
  const count = queryCount("followUps");
  if (account !== "demo-forgejo" || count === 0) return [];
  const repos = followUpDemoRepos();
  return Array.from({ length: count }, (_, i) => {
    const spec = REPOS.find((r) => r.fullName === repos[i % repos.length]) ?? {
      account,
      fullName: "alex/demo",
    };
    const title = FOLLOW_UP_TITLES[i % FOLLOW_UP_TITLES.length] ?? "Follow-up";
    const entry = questionFor(
      spec,
      400 + i,
      title,
      [
        block(
          `intake-approval-1`,
          "approval",
          ["A Gitoodo worker proposed this follow-up while working on another issue."],
          [
            {
              number: 1,
              kind: "yesno",
              text: `Should Gitoodo work on "${title}"?`,
              recommended: [],
            },
          ],
        ),
      ],
      1 + (i % 12),
    );
    const body = `${entry.body}\n\n<!-- gitoodo:follow-up parent=${String(120 + i)} -->`;
    return { ...entry, author: "gitoodo-bot", body, last_commenter: "gitoodo-bot" };
  });
}

const FOLLOW_UP_TITLES = [
  "Cache the parsed config between runs",
  "Add a test for the empty label list",
  "Document the retry limit of the sync",
  "Split the settings loader into two steps",
  "Remove the unused retry flag",
];

/** The repositories that hold the demo's waiting follow-ups (`?followUps`); they ask for approval. */
export function followUpDemoRepos(): readonly string[] {
  if (queryCount("followUps") === 0) return [];
  const repos = REPOS.filter((r) => r.account === "demo-forgejo");
  const wanted = Math.max(1, Math.min(queryCount("followUpRepos"), repos.length));
  return repos.slice(0, wanted).map((r) => r.fullName);
}

export function snapshots(): SnapshotEvent[] {
  return ACCOUNTS.map((account) => {
    const repos = REPOS.filter((r) => r.account === account.id);
    return {
      account: account.id,
      questions: [
        ...questionsOf(account.id),
        ...tasksOf(account.id),
        ...intakeDemo(account.id),
        ...followUpDemo(account.id),
      ],
      dashboard: repos.map((r) => dashboardRow(r)),
      error: null,
      repos: repos.map((r) => r.fullName),
      synced: true,
    };
  });
}

const READINESS: readonly Readiness[] = [
  "ready",
  "in-progress",
  "in-review",
  "needs-human",
  "blocked",
  "stalled",
  "needs-clarification",
];

/** Why intake decided (#566), so the board shows the reason next to the readiness. */
const REASON: Partial<Record<Readiness, IntakeReason>> = {
  ready: "trusted_author",
  "needs-human": "untrusted_author",
  "needs-clarification": "incomplete",
  "in-progress": "approved",
};

function reasonOf(readiness: Readiness): { reason?: IntakeReason } {
  const reason = REASON[readiness];
  return reason === undefined ? {} : { reason };
}

/** The pull request of an in-review issue (#583); every other repo has forge auto-merge on. */
function pullOf(
  readiness: Readiness,
  issue: { readonly number: number; readonly html_url: string },
  repo: number,
): { pull?: LinkedPull } {
  if (readiness !== "in-review") return {};
  const number = issue.number + 40;
  const html_url = issue.html_url.replace(/\/issues\/\d+$/, `/pulls/${String(number)}`);
  return { pull: { number, html_url, auto_merge: repo % 2 === 1 } };
}

/** Kind labels, so the board's label filter has something to offer. */
const KIND_LABEL: readonly string[] = ["kind/bug", "kind/feature", "kind/docs"];
/** Sizes for the demo issues (#1439). */
const DEMO_SIZES: readonly string[] = ["size:s", "size:m", "size:l", "size:xs"];

/**
 * The lease of the `k`-th issue in progress (#337): taken by this machine's dispatcher (a live
 * worker when the demo dispatcher runs it, else orphaned), held on a named worker machine, a
 * `local` lease of no known machine, or none at all; the last two are orphaned.
 */
function leaseOf(k: number): { lease?: LeaseHolder } {
  const expires_at = new Date(NOW + 2 * 3600_000).toISOString();
  const worker = `gitoodo-${String(4100 + k)}`;
  switch (k % 4) {
    case 0:
      return {
        lease: { worker, host: "local", expires_at, active: true, origin: "studio", ours: true },
      };
    case 1:
      return { lease: { worker, host: "pc840", expires_at, active: true } };
    case 2:
      return { lease: { worker, host: "local", expires_at, active: true } };
    default:
      return {};
  }
}

/** Every reason a stalled issue can carry (#919), in turn, so the demo shows each one. */
const STALL_CAUSES: readonly StallCause[] = [
  "trust_prompt",
  "merge_failed",
  "checks_failing",
  "hung",
  "no_result",
  "lease_refused",
  "login_prompt",
  "conflict",
  "update_failed",
  "base_moving",
  "checks_missing",
];

/**
 * Why the autopilot gave up on the `k`-th stalled issue (#919). `?needsYou=old`: every stall
 * predates the fix of the waiting confirmation at an agent's start (2026-11-17) and the demo
 * build, so that cause offers trying again as fixed by an update.
 */
function stallOf(k: number, old: boolean): Stall {
  const cause = STALL_CAUSES[k % STALL_CAUSES.length] ?? "hung";
  const at = old
    ? Math.floor(Date.parse("2026-11-15T07:48:00Z") / 1000) + k * 60
    : Math.floor(NOW / 1000) - 3600 * (k + 1);
  return {
    cause,
    at,
    transient: cause === "lease_refused" || cause === "base_moving",
    ...(cause === "no_result" ? { runs: 3 } : {}),
  };
}

/**
 * A stuck issue's record. `solving`: its place among the stuck issues of repositories with the
 * Autopilot on (`null` elsewhere): the resolver works on the first and has the next three in its
 * backlog.
 */
function stalledOf(
  k: number,
  old: boolean,
  solving: number | null,
): { stall: Stall; resolver?: ResolverView } {
  const stall = stallOf(k, old);
  if (solving === null || solving > 3 || old) return { stall };
  const since = Math.floor(NOW / 1000) - 240;
  return {
    stall,
    resolver:
      solving === 0
        ? { state: "running", since, agent: "codex" }
        : { state: "queued", backlog: true, since },
  };
}

/**
 * `?needsYou=hosts` (#919): the machine waits only a person can resolve, on the first ready
 * issues: a `host:` name no machine has, a machine with another system than the issue wants, a
 * machine whose agent login expired with another that can take over, and one without, missing
 * commands, and one that only fetches access files.
 */
function askedWaitOf(k: number): HostWait | null {
  const since = Math.floor(NOW / 1000) - 5 * 3600;
  switch (k) {
    case 0:
      return { since, reason: "unknown_host", host: "lab", machines: ["Mac mini", "winpc"] };
    case 1:
      return { since, reason: "os_mismatch", host: "Mac mini", os: "windows" };
    case 2:
      return {
        since,
        reason: "login_expired",
        login: { host: "Mac mini", local: false, agent: "claude_code" },
        machines: ["winpc"],
      };
    case 3:
      return {
        since,
        reason: "login_expired",
        login: { host: "studio", local: true, agent: "claude_code" },
      };
    case 4:
      return {
        since,
        reason: "tool_missing",
        tools: ["flutter", "pod"],
        unusable: ["pod"],
        machines: ["Mac mini"],
      };
    case 5:
      // A command that only fetches access files: the checkout files end it (#2636).
      return { since, reason: "tool_missing", tools: ["checkout-secrets"], machines: ["Mac mini"] };
    default:
      return null;
  }
}

/** An issue that waits for a machine carries the labels that ask for it, as on a forge. */
function withWaitLabels<
  T extends { readonly labels: readonly string[]; readonly host_wait?: HostWait },
>(issue: T): T {
  const wait = issue.host_wait;
  if (wait === undefined) return issue;
  const asked = [
    ...(wait.host === undefined || wait.reason === "login_expired" ? [] : [`host:${wait.host}`]),
    ...(wait.os === undefined ? [] : [`os:${wait.os}`]),
    ...(wait.tools ?? []).map((tool) => `tool:${tool}`),
  ];
  return { ...issue, labels: [...issue.labels, ...asked] };
}

/**
 * The demo repo has the autopilot on by default: every third of its account, as
 * `demoRepoState` in src/platform/browser.ts decides, so the machine waits land where they count.
 */
function autopilotOn(repo: (typeof REPOS)[number]): boolean {
  return REPOS.filter((r) => r.account === repo.account).indexOf(repo) % 3 === 0;
}

/**
 * Triage's status (#1471): a call runs on an issue of the first repository with the Autopilot on,
 * which has two issues waiting and works through its older ones; the others are done with
 * theirs. `?triage=exhausted` shows the day's calls used up instead.
 */
export function demoTriageStatus(): StepStatus {
  const search = new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "");
  const exhausted = search.get("triage") === "exhausted";
  const on = REPOS.filter(autopilotOn);
  const first = on[0];
  const now = Math.floor(Date.now() / 1000);
  const key = (r: RepoSpec) => `${r.account}/${r.fullName}`;
  const number = first === undefined ? 1 : (demoIssues(first).issues[0]?.number ?? 1);
  return {
    on: true,
    last_issue: first === undefined ? null : `${key(first)}#${String(number + 1)}`,
    last_at: now - 180,
    waiting: 2,
    fault: null,
    current: exhausted || first === undefined ? null : `${key(first)}#${String(number)}`,
    triage: {
      resets_at: Math.ceil((now + 1) / 86_400) * 86_400,
      repos: on.map((r, i) =>
        i === 0
          ? {
              repo: key(r),
              used: exhausted ? 200 : 117,
              // The demo runs without a cap; `?triage=exhausted` shows a chosen one used up.
              ...(exhausted ? { limit: 200, held: "budget" } : {}),
              exhausted,
              waiting: exhausted ? 2 : 0,
              waiting_since: exhausted ? now - 120 : 0,
              backlog: exhausted
                ? { done: 120, left: 112, held: "budget", at: now - 60 }
                : { done: 53, left: 88, at: now - 60, since: now - 660, from: 20 },
            }
          : {
              repo: key(r),
              used: 3 + (i % 5),
              exhausted: false,
              waiting: 0,
              waiting_since: 0,
              backlog: { done: 20 + i, left: 0, at: now - 600 },
            },
      ),
    },
  };
}

export function readModel(): ReadModel {
  const search = new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "");
  const machineWaits = search.get("queue") === "machines";
  // `?backlog`: the first repo has a long backlog, a few of it already in a release, so the
  // dialog "Issues hinzufügen" shows a list that scrolls and leaves the assigned ones out (#1807).
  const backlog = search.has("backlog");
  const needsYou = search.get("needsYou");
  let inProgress = 0;
  let stalled = 0;
  let solving = 0;
  let ready = 0;
  let triage = 0;
  const repos: RepoModel[] = REPOS.map((r, idx) => {
    const { issues } = demoIssues(r);
    // Triage still has the first two ready issues of repos with the Autopilot on in its line.
    const triageOf = (readiness: string) =>
      readiness === "ready" && autopilotOn(r) && triage < 2 ? { triage_waiting: triage++ } : {};
    return {
      account_id: r.account,
      full_name: r.fullName,
      state: idx % 7 === 0 ? "paused" : idx % 11 === 0 ? "observed" : "active",
      issues: issues
        .map((issue, i): IssueModel => ({
          number: issue.number,
          title: issue.title,
          html_url: issue.html_url,
          // Priority, size and a topic on some issues, so the release dialog's facts and filters
          // have something to show (#1439).
          // The status label is the orchestrator's own (labels.tsv), the one its readiness shows,
          // so a ready issue never carries `status/in-review` on the board.
          labels: [
            READINESS[(idx + i) % READINESS.length] ?? "ready",
            KIND_LABEL[i % KIND_LABEL.length] ?? "kind/bug",
            ...(i % 3 === 0 ? [`priority:p${String(1 + ((i / 3) % 3))}`] : []),
            ...(i % 2 === 0 ? [DEMO_SIZES[(i / 2) % DEMO_SIZES.length] ?? "size:m"] : []),
            ...(i % 4 === 1 ? ["ui"] : []),
          ],
          created_at: hoursAgo(24 * (3 + ((idx * 7 + i * 11) % 90))),
          readiness: READINESS[(idx + i) % READINESS.length] ?? "ready",
          ...reasonOf(READINESS[(idx + i) % READINESS.length] ?? "ready"),
          ...pullOf(READINESS[(idx + i) % READINESS.length] ?? "ready", issue, idx),
          ...(READINESS[(idx + i) % READINESS.length] === "in-progress"
            ? leaseOf(inProgress++)
            : {}),
          ...triageOf(READINESS[(idx + i) % READINESS.length] ?? "ready"),
          ...(READINESS[(idx + i) % READINESS.length] === "stalled"
            ? stalledOf(stalled++, needsYou === "old", autopilotOn(r) ? solving++ : null)
            : {}),
          ...(needsYou === "hosts" &&
          autopilotOn(r) &&
          READINESS[(idx + i) % READINESS.length] === "ready"
            ? ((wait) => (wait === null ? {} : { host_wait: wait }))(askedWaitOf(ready++))
            : {}),
          ...(machineWaits && READINESS[(idx + i) % READINESS.length] === "ready"
            ? {
                host_wait: {
                  os: "linux",
                  reason: "no_platform" as const,
                  since: Math.floor(NOW / 1000) - 48 * 3600,
                },
              }
            : {}),
          ...(machineWaits && READINESS[(idx + i) % READINESS.length] === "in-progress"
            ? {
                desktop_wait: {
                  target: "ubu",
                  reason: "busy" as const,
                  holder: "Gitoodo app#7",
                  since: Math.floor(NOW / 1000) - 3600,
                  updated: Math.floor(NOW / 1000),
                },
              }
            : {}),
          // The third issue needs the first: the dialog takes it along when the third is picked.
          dependencies:
            i === 2 && issues[0] !== undefined ? [`${r.fullName}#${String(issues[0].number)}`] : [],
          cycle: false,
          score: 100 - i * 7 - (idx % 10),
        }))
        .map(withWaitLabels)
        .concat(backlog && idx === 0 ? [...backlogIssues(r), releaseMemberIssue(r)] : []),
    };
  });
  // `?blockade`: the first active repo has only ready issues that all wait for a Linux machine
  // nobody connected, so its card and page say that nothing can start (#2531).
  const blockedAt = search.has("blockade") ? repos.findIndex((r) => r.state === "active") : -1;
  const shown = repos.map((repo, i): RepoModel =>
    i !== blockedAt
      ? repo
      : {
          ...repo,
          issues: repo.issues.map((issue): IssueModel => ({
            ...issue,
            labels: ["ready", "host:ubu", "os:linux"],
            readiness: "ready",
            host_wait: {
              host: "ubu",
              os: "linux",
              reason: "no_platform",
              since: Math.floor(NOW / 1000) - 3 * 3600,
            },
          })),
        },
  );
  return { polled_at: hoursAgo(0.1), repos: shown };
}

/**
 * The open member #44 of the first repo's next release (`releaseReport`) as the board knows it:
 * it needs #233 of the backlog, which needs #234, #235 and an issue of another repository, so
 * "Vorschlag" in "Issues hinzufügen" brings that chain along and names the foreign one.
 */
function releaseMemberIssue(r: RepoSpec): IssueModel {
  return {
    number: 44,
    title: TITLES[4] ?? "Release task",
    html_url: `${webBase(r.account)}/${r.fullName}/issues/44`,
    labels: ["release:next"],
    readiness: "blocked",
    release: "label",
    next_release: true,
    dependencies: [`${r.fullName}#233`],
    cycle: false,
    score: 60,
  };
}

/** The long backlog of `?backlog` (#1807): 60 open issues, every tenth in a milestone. */
function backlogIssues(r: RepoSpec): IssueModel[] {
  return Array.from({ length: 60 }, (_, i): IssueModel => {
    const number = 200 + i;
    return {
      number,
      title: `${TITLES[i % TITLES.length] ?? "Backlog item"} (${String(i + 1)})`,
      html_url: `${webBase(r.account)}/${r.fullName}/issues/${String(number)}`,
      labels: [
        KIND_LABEL[i % KIND_LABEL.length] ?? "kind/bug",
        ...(i % 4 === 0 ? [`priority:p${String(1 + (i % 3))}`] : []),
      ],
      created_at: hoursAgo(24 * (5 + i)),
      readiness: i % 3 === 0 ? "blocked" : "ready",
      ...(i % 10 === 0 ? { milestone: "v2.0.0" } : {}),
      // #205 needs #206 and #207, which needs #208 (#1824): picking #205 brings three along.
      // #233, which release member #44 needs, needs #234, #235 and one of another repository.
      dependencies: [
        ...(i === 5 ? [206, 207] : i === 7 ? [208] : i === 33 ? [234, 235] : []).map(
          (n) => `${r.fullName}#${String(n)}`,
        ),
        ...(i === 33 ? [`${REPOS[6]?.fullName ?? "demo/shared"}#12`] : []),
      ],
      cycle: false,
      score: 40 - i * 0.5,
    };
  });
}

/**
 * The autopilot of the `index`th repo of its account as `repo_states` first answers it: every
 * third one on, the others without (`demoRepoState` in browser.ts).
 */
function demoAutopilotState(repo: RepoSpec): "active" | "observed" {
  const index = REPOS.filter((r) => r.account === repo.account).indexOf(repo);
  return index % 3 === 0 ? "active" : "observed";
}

/**
 * Release planning (#310): the first repos plan a release, from just started to done; every
 * other repo has planning on with nothing in it yet, so the tree shows every kind of node. Every
 * repo is listed, with or without autopilot (docs/orchestrator/release.md, "Which repositories").
 */
export function releaseReport(): ReleaseReport {
  const states: readonly ReleaseItemState[] = ["open", "in-progress", "merged", "closed"];
  const reasons: readonly ReleaseReason[] = ["label", "label", "dependency", "priority"];
  const plans: readonly (readonly [number, number])[] = [
    // [items, finished]
    [7, 4],
    [4, 1],
    [9, 8],
    // Every member done: the next release holds and asks to be closed.
    [5, 5],
    // A docs repository: no releases.
    [3, 0],
    // Nothing can start: every open issue waits, most on one in progress (`heldChain`).
    [6, 0],
  ];
  const planned = REPOS.slice(0, plans.length).map((r, idx) => {
    const [count, finished] = plans[idx] ?? [0, 0];
    const items = Array.from({ length: count }, (_, i) => {
      const done = i < finished;
      const number = 40 + idx * 10 + i;
      return {
        number,
        title: TITLES[(idx * 3 + i) % TITLES.length] ?? "Release task",
        html_url: `https://forgejo.demo.test/${r.fullName}/issues/${String(number)}`,
        state: (done ? states[2 + (i % 2)] : states[i % 2]) ?? "open",
        reason: reasons[(idx + i) % reasons.length] ?? "label",
      };
    });
    // An open label item waits for the open dependencies of its release, like the core reports.
    const deps = items
      .filter((i) => i.reason === "dependency" && (i.state === "open" || i.state === "in-progress"))
      .map((i) => i.number);
    const withBlockers = items.map((i) =>
      i.reason === "label" && i.state === "open" && deps.length > 0 ? { ...i, blockers: deps } : i,
    );
    // A dependency joined the release with the issue waiting for it (#1824): a member listed
    // below that issue.
    const holder =
      withBlockers.find((i) => "blockers" in i) ??
      withBlockers.find((i) => i.reason !== "dependency");
    const withVia: ReleaseItem[] = withBlockers.map((i) =>
      i.reason === "dependency" && holder !== undefined
        ? { ...i, reason: "label", via: holder.number }
        : i,
    );
    // The sixth repository's release holds: its issues wait on each other and on one outside.
    if (idx === 5) {
      return {
        account_id: r.account,
        full_name: r.fullName,
        state: demoAutopilotState(r),
        release: { enabled: true, items: heldChain(items) },
      };
    }
    // The first release also needs an issue of another repo: shown, never a member (#1824).
    const other = REPOS[plans.length]?.fullName;
    if (idx === 0 && holder !== undefined && other !== undefined) {
      withVia.push({
        number: 12,
        title: TITLES[5] ?? "Shared fix",
        html_url: `https://forgejo.demo.test/${other}/issues/12`,
        state: "open",
        reason: "dependency",
        via: holder.number,
        repo: other,
      });
    }
    return {
      account_id: r.account,
      full_name: r.fullName,
      state: demoAutopilotState(r),
      release: { enabled: true, items: withVia },
    };
  });
  const idle = REPOS.slice(plans.length).map((r) => ({
    account_id: r.account,
    full_name: r.fullName,
    state: demoAutopilotState(r),
    release: { enabled: true, items: [] },
  }));
  return { polled_at: hoursAgo(0.1), repos: [...planned, ...idle] };
}

/**
 * A release where nothing can start (the queue's held card): three issues wait on one in
 * progress, directly or through another, one waits on an issue outside the release, and one
 * on that one.
 */
function heldChain(items: readonly ReleaseItem[]): ReleaseItem[] {
  const n = (i: number) => items[i]?.number ?? 0;
  const waits: readonly (readonly number[])[] = [[n(3)], [n(3)], [n(0)], [], [7], [n(4)]];
  return items.map((item, i) => {
    const blockers = waits[i] ?? [];
    return {
      ...item,
      state: i === 3 ? "in-progress" : "open",
      reason: "milestone",
      ...(blockers.length === 0 ? {} : { blockers }),
    };
  });
}

/** The forge-write log (#568): a few writes of the last hours, newest first. */
export function forgeWrites(): ForgeWrite[] {
  const [a, b] = REPOS;
  if (a === undefined || b === undefined) return [];
  const write = (
    hours: number,
    repo: string,
    item: number,
    action: string,
    detail: string | null,
    reason: string,
    ok = true,
  ): ForgeWrite => ({ v: 1, at: hoursAgo(hours), repo, item, action, detail, reason, ok });
  return [
    write(0.2, a.fullName, 14, "merge_held", null, "merge gate: held by you"),
    write(0.5, a.fullName, 12, "merge", "squash", "checks green, review approved"),
    write(0.9, b.fullName, 7, "comment", "clarification question", "description too short"),
    write(1.4, b.fullName, 9, "label", "status/in-progress", "dispatched to a worker"),
    write(2.1, a.fullName, 11, "merge", "rebase", "checks green, review approved", false),
    write(3.0, a.fullName, 10, "label", "status/ready", "trusted author"),
    // Older routine labelling, so the log is longer than its first page.
    ...Array.from({ length: 10 }, (_, i) =>
      write(
        4 + i * 1.5,
        (i % 2 === 0 ? b : a).fullName,
        20 + i,
        "label",
        "status/ready",
        "trusted author",
      ),
    ),
  ];
}

export function defaultSettings(): Settings {
  return {
    schema_version: 1,
    accounts: ACCOUNTS,
    poll_interval_secs: 120,
    notifications: ["question"],
    language: "en",
    theme: "system",
    autostart: false,
    autostart_hidden: false,
    docked: false,
    global_shortcut: null,
    views: [],
    disabled_repos: [],
    chat: { enabled: false, kind: "slack", include_text: false, digest: false, handles: {} },
    reminder: { enabled: false, lead: "day" },
    onboarding: { done: true, step: 0 },
    app_mode: "orchestrator",
  };
}
