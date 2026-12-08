// The repo page's item view in the browser demo (#492): a thread for every listed issue and
// pull, with one question card and its answer, and a few closed items per repository.

import type {
  ClosedIssue,
  Comment,
  DoneList,
  ForgeIssue,
  IssuePage,
  SnapshotEvent,
} from "../../core/types";

const AT = Date.parse("2026-11-12T09:30:00Z");
const DAY = 86_400_000;

const QUESTION = [
  "I can take this on. One decision first:",
  "",
  '<!-- gitoodo:questions v2 id="demo-scope" kind="worker" -->',
  "@alex **Alex** (answer e.g. `1b`)",
  "1. Where should the setting live?",
  "   a) In the account settings",
  "   b) Per repository",
  "   Recommendation: b",
  "<!-- /gitoodo:questions -->",
].join("\n");

const ANSWER = '<!-- gitoodo:answer v2 id="demo-scope" -->\n1b\nPer repository, please.';

function comment(id: number, author: string, body: string, at: number): Comment {
  return {
    id,
    author,
    body,
    created_at: new Date(at).toISOString(),
    html_url: `https://forge.demo.test/comment/${String(id)}`,
  };
}

/** The issue or pull `repo#number` from the demo snapshot, with a short thread. */
export function demoThread(
  snaps: readonly SnapshotEvent[],
  account: string,
  repo: string,
  number: number,
  kind: "issue" | "pull",
  posted: readonly Comment[],
): { issue: ForgeIssue; comments: Comment[] } {
  const row = snaps.find((s) => s.account === account)?.dashboard.find((r) => r.full_name === repo);
  const issue = kind === "issue" ? row?.issues?.find((i) => i.number === number) : undefined;
  const pull = kind === "pull" ? row?.pulls.find((p) => p.number === number) : undefined;
  const closed = closedFor(repo).find((i) => i.number === number && i.kind === kind);
  const title = issue?.title ?? pull?.title ?? closed?.title ?? `#${String(number)}`;
  return {
    issue: {
      repo,
      number,
      kind,
      title,
      body: issue?.body ?? pull?.body ?? closed?.body ?? "",
      labels: [...(issue?.labels ?? pull?.labels ?? closed?.labels ?? [])],
      assignees: [...(issue?.assignees ?? [])],
      author: "maik",
      last_commenter: null,
      comments: 2 + posted.length,
      open: closed === undefined,
      updated_at: new Date(AT).toISOString(),
      html_url: issue?.html_url ?? pull?.html_url ?? closed?.html_url ?? "",
    },
    comments: [
      comment(number * 10 + 1, "gitoodo-bot", QUESTION, AT - 2 * DAY),
      comment(number * 10 + 2, "alex", ANSWER, AT - DAY),
      ...posted,
    ],
  };
}

/**
 * Bodies of closed issues reported from outside (#2066): one by e-mail through the bug form, one
 * pasted from a notification mail. "Asked of me" reminds to reply to both.
 */
const REPORTED_CLOSED: Readonly<Record<string, string>> = {
  "Fixed crash on start": [
    "## What happened",
    "",
    "The app closes right after the start when the last window was on a second screen.",
    "",
    "## Source",
    "",
    "Reported externally by Jana Weber <jana.weber@example.org>.",
    "Extern: mailto:jana.weber@example.org",
  ].join("\n"),
  "Settings page forgets the theme": [
    "octo-reporter created an issue (acme/widget#171)",
    "",
    "After a restart the settings page shows the light theme again although dark is chosen.",
  ].join("\n"),
};

const CLOSED: readonly { kind: ForgeIssue["kind"]; title: string; merged: boolean }[] = [
  { kind: "issue", title: "Fixed crash on start", merged: false },
  { kind: "pull", title: "Bump the build tools", merged: true },
  { kind: "issue", title: "Settings page forgets the theme", merged: false },
  { kind: "pull", title: "Try a second cache layer", merged: false },
  { kind: "issue", title: "Typo in the welcome text", merged: false },
];

/** Closed items per page: the demo shows the "load more" button once. */
const CLOSED_PAGE = 3;

function closedFor(repo: string): ClosedIssue[] {
  return CLOSED.map((c, i) => {
    const n = i + 1;
    const at = new Date(AT - n * 2 * DAY).toISOString();
    return {
      repo,
      number: 100 + n,
      kind: c.kind,
      title: c.title,
      body: REPORTED_CLOSED[c.title] ?? "Closed in the demo.",
      labels: c.kind === "pull" ? [] : ["kind/bug"],
      assignees: [],
      author: "maik",
      last_commenter: null,
      comments: 1,
      open: false,
      updated_at: at,
      closed_at: at,
      merged: c.merged,
      html_url: `https://forge.demo.test/${repo}/issues/${String(100 + n)}`,
    };
  });
}

/** One page of closed items. */
export function demoClosed(repo: string, page: number): IssuePage {
  const all = closedFor(repo);
  const from = (Math.max(1, page) - 1) * CLOSED_PAGE;
  return {
    items: all.slice(from, from + CLOSED_PAGE),
    more: from + CLOSED_PAGE < all.length,
    total: all.length,
  };
}

const DONE: readonly {
  title: string;
  labels: readonly string[];
  reason?: "completed" | "not_planned";
  pull?: number;
}[] = [
  { title: "Sign-in keeps the chosen account", labels: ["kind/bug"], pull: 241 },
  { title: "Show the release date in the header", labels: ["kind/feature"], pull: 238 },
  { title: "Export as CSV", labels: ["kind/feature"], reason: "not_planned" },
  { title: "Faster start with many repositories", labels: [], pull: 233 },
  { title: "Dark theme for the settings", labels: ["kind/feature"], reason: "completed" },
  { title: "Crash when the forge answers slowly", labels: ["kind/bug"], pull: 229 },
  { title: "Duplicate of the sign-in issue", labels: [], reason: "not_planned" },
  { title: "Help text for the merge style", labels: ["docs"], pull: 224 },
];

/** Done issues per page: the demo shows "load more" once. */
const DONE_PAGE = 5;

/**
 * The "Done" group of the browser demo (#1458): closed issues of the last days, newest first,
 * some with the merged pull that closed them, one not planned; `pages` pages of them.
 */
export function demoDone(repo: string, pages: number, now: number): DoneList {
  const read = Math.max(1, Math.min(pages, Math.ceil(DONE.length / DONE_PAGE)));
  // Repos finish at different times, so only some have work done this week.
  let skew = 0;
  for (let i = 0; i < repo.length; i += 1) skew = (skew * 31 + repo.charCodeAt(i)) % 997;
  skew %= 12;
  const items = DONE.slice(0, read * DONE_PAGE).map((d, i) => {
    const number = 220 - i * 3;
    const base = `https://forge.demo.test/${repo}`;
    return {
      number,
      title: d.title,
      html_url: `${base}/issues/${String(number)}`,
      labels: [...d.labels],
      closed_at: new Date(now - (skew + i * 0.8 + 0.1) * DAY).toISOString(),
      ...(d.reason === undefined ? {} : { reason: d.reason }),
      ...(d.pull === undefined
        ? {}
        : { pull: { number: d.pull, html_url: `${base}/pulls/${String(d.pull)}` } }),
    };
  });
  return { items, pages: read, more: read * DONE_PAGE < DONE.length, stale: false };
}
