// Replying to an external reporter in the demo (#1853): the origin found in the issue text the way
// the core finds it (an `Extern:` line, a pasted notification mail), a canned AI draft, and a post
// that only lands in the demo's memory. Nothing leaves the browser. An e-mail reporter (#2066) is
// read from the `Extern: mailto:` line, and two closed issues of the first repository wait for a
// reply in "Asked of me".

import type {
  DraftRequest,
  PostedReply,
  ReplyContext,
  ReplyDraft,
  ReplyReminder,
  ReplyTarget,
} from "../../core/replyApi";

/** The demo GitHub account stands in for one on github.com; other hosts have no account. */
const POSTER = {
  account: "demo-github",
  label: "GitHub (demo)",
  login: "alex-dev",
  kind: "github",
} as const;

const NOTICE = /^\s*([A-Za-z0-9][\w.-]*) (?:created|opened) an issue \(([\w.-]+\/[\w.-]+)#(\d+)\)/;
const EXTERN = /^\s*(?:extern|external|origin)\s*:\s*(https?:\/\/\S+\/issues\/(\d+))/i;
const MAILTO = /^\s*(?:extern|external|origin)\s*:\s*mailto:([^\s?>]+@[^\s?>]+)/i;
const REPORTED_BY = /^\s*Reported externally by (.+)\.\s*$/;

/** The e-mail origin of the demo issue's text, or `null`. */
function mailTarget(body: string): ReplyTarget | null {
  const lines = body.split("\n");
  const address = lines.map((l) => MAILTO.exec(l)?.[1]).find((a) => a !== undefined);
  if (address === undefined) return null;
  const written = lines.map((l) => REPORTED_BY.exec(l)?.[1]).find((r) => r !== undefined);
  const name = written
    ?.replace(/<[^>]*>|\S+@\S+/g, "")
    .replace(/[()]/g, "")
    .trim();
  return {
    origin: {
      url: `mailto:${address}`,
      web: "",
      path: "",
      number: 0,
      gitlab: false,
      reporter: name === undefined || name === "" ? address : name,
      found: "email",
      email: address,
    },
    same_issue: false,
    poster: null,
  };
}

/** The origin the demo issue's text names, or `null`. */
export function demoReplyTarget(body: string): ReplyTarget | null {
  for (const line of body.split("\n")) {
    const extern = EXTERN.exec(line);
    if (extern?.[1] !== undefined) {
      const url = extern[1];
      const parsed = new URL(url);
      return {
        origin: {
          url,
          web: parsed.origin,
          path: parsed.pathname.replace(/\/issues\/\d+$/, "").slice(1),
          number: Number(extern[2]),
          gitlab: false,
          reporter: null,
          found: "extern_line",
        },
        same_issue: false,
        poster: parsed.host === "github.com" ? POSTER : null,
      };
    }
    const notice = NOTICE.exec(line);
    if (notice?.[2] !== undefined) {
      return {
        origin: {
          url: `https://github.com/${notice[2]}/issues/${notice[3] ?? "0"}`,
          web: "https://github.com",
          path: notice[2],
          number: Number(notice[3]),
          gitlab: false,
          reporter: notice[1] ?? null,
          found: "pasted_notice",
        },
        same_issue: false,
        poster: POSTER,
      };
    }
  }
  return mailTarget(body);
}

/** The reporter's text without the mirror and mail lines, as `pasted_source` gives it. */
function pastedText(body: string): string {
  return (
    body
      .split("\n")
      .filter(
        (line) =>
          !NOTICE.test(line) && !EXTERN.test(line) && !MAILTO.test(line) && !REPORTED_BY.test(line),
      )
      .join("\n")
      .split(/\n[—-]{1,2}\s*\n/)[0]
      ?.trim() ?? ""
  );
}

/** The context of the reply: the GitHub origin "reads" with one comment, others the pasted text. */
export function demoReplyContext(target: ReplyTarget, body: string): ReplyContext {
  if (target.origin.found === "email") {
    const name = target.origin.reporter;
    return {
      target,
      source: {
        reporter: name !== null && !name.includes("@") ? name : null,
        text: pastedText(body),
        comments: [],
        from: "mail",
      },
      read_error: null,
    };
  }
  const reporter = target.origin.reporter ?? "lena-k";
  if (target.poster === null) {
    return {
      target,
      source: { reporter, text: pastedText(body), comments: [], from: "pasted" },
      read_error: null,
    };
  }
  return {
    target,
    source: {
      reporter,
      text: pastedText(body),
      comments: [{ author: "someone-else", body: "Same here on Windows 10." }],
      from: "origin",
    },
    read_error: null,
  };
}

const STATE: Readonly<Record<string, string>> = {
  new: "We have it on our list and will look at it soon.",
  triaged: "We could reproduce it and it is planned.",
  in_progress: "We are working on a fix right now.",
  in_review: "A fix is ready and being reviewed.",
  merged: "The fix is merged and comes with the next release.",
  done: "This is fixed.",
  not_planned: "We decided not to change this, sorry.",
};

/** A canned draft: greeting, the state, the release; shorter on "shorter". */
export function demoReplyDraft(request: DraftRequest): string {
  const reporter = request.source.reporter;
  const mail = request.source.from === "mail";
  const hello = reporter === null ? "Hi," : mail ? `Hi ${reporter},` : `Hi @${reporter},`;
  const release = request.facts.release;
  const when =
    release === null
      ? ""
      : ` It is planned for version ${release.version}${
          request.facts.name_due && release.due !== null ? `, due ${release.due}` : ""
        }.`;
  const need =
    request.template === "need_info"
      ? "\n\nCould you tell us which version you use and whether an error appears in the log?"
      : "";
  // A done issue gets no promise of news; an e-mail has no "here" to post to.
  const finished = request.facts.stage === "done" || request.facts.stage === "not_planned";
  const closing = finished
    ? "Let us know if it still happens."
    : mail
      ? "We will write again once there is news."
      : "We will post here again once there is news.";
  const short = request.instruction?.toLowerCase().includes("short") === true;
  if (short) return `${hello}\n\nthanks! ${STATE[request.facts.stage] ?? ""}${when}`;
  return `${hello}\n\nthanks a lot for the clear report, that helps! ${
    STATE[request.facts.stage] ?? ""
  }${when}${need}\n\n${closing}`;
}

/**
 * The demo's draft as the command answers it: for an e-mail with a subject in the reply's
 * language (the demo writes English, like a reporter who wrote in English), else none (#2066).
 */
export function demoReplyDrafted(request: DraftRequest): ReplyDraft {
  const title = request.title?.trim() ?? "";
  return {
    text: demoReplyDraft(request) + "\n\nBest regards,\nThe project team",
    subject: request.source.from === "mail" && title !== "" ? `Re: your report – ${title}` : null,
  };
}

/** The posted reply's address: the origin with a comment anchor. */
export function demoReplyPosted(originUrl: string): PostedReply {
  return { url: `${originUrl}#issuecomment-1`, note: "posted", note_error: null };
}

/** Reminders the person settled in this demo session ("Sent", posted, "No reply needed"). */
const settled = new Set<string>();

const key = (account: string, repo: string, number: number) =>
  `${account}/${repo}#${String(number)}`;

/** Ends the reminder of one demo issue. */
export function demoSettleReminder(account: string, repo: string, number: number): void {
  settled.add(key(account, repo, number));
}

/**
 * The closed issues of `repo` whose reporter waits for a reply: the e-mail one and the one
 * pasted from a notification mail (`REPORTED_CLOSED` in items.ts).
 */
export function demoReplyReminders(account: string, repo: string): readonly ReplyReminder[] {
  const since = Math.floor(Date.parse("2026-11-20T10:00:00Z") / 1000);
  const all: ReplyReminder[] = [
    {
      account,
      repo,
      number: 101,
      title: "Fixed crash on start",
      reporter: "Jana Weber",
      mail: true,
      state: "due",
      since,
    },
    {
      account,
      repo,
      number: 103,
      title: "Settings page forgets the theme",
      reporter: "octo-reporter",
      mail: false,
      state: "due",
      since: since + 3600,
    },
  ];
  return all.filter((r) => !settled.has(key(r.account, r.repo, r.number)));
}
