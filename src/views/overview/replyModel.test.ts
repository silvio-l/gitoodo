import { beforeEach, describe, expect, it } from "vitest";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import { setLanguage } from "../../i18n";
import {
  demoReplyContext,
  demoReplyDraft,
  demoReplyDrafted,
  demoReplyReminders,
  demoReplyTarget,
  demoSettleReminder,
} from "../../platform/demo/reply";
import {
  MAX_MAILTO,
  MAX_SUBJECT,
  draftSubject,
  mailSubject,
  mailtoLink,
  originRef,
  replyRelease,
  replyStage,
} from "./replyModel";

function item(number: number, state: ReleaseItem["state"], repo?: string): ReleaseItem {
  return {
    number,
    title: "x",
    html_url: "",
    state,
    reason: "milestone",
    ...(repo === undefined ? {} : { repo }),
  };
}

const RELEASES: readonly PlannedRelease[] = [
  { id: 1, title: "v1.4.0", due: "2026-12-01", next: true, items: [item(7, "merged")] },
  { id: 2, title: "v1.5.0", items: [item(9, "open"), item(12, "open", "acme/other")] },
];

describe("reply facts (#1853)", () => {
  const open = { bucket: "open", status: "open", labels: [] } as const;

  it("reads the stage from the issue, its pulls and its release", () => {
    expect(replyStage(open, false, 0, null)).toBe("done");
    expect(replyStage(open, true, 0, "merged")).toBe("merged");
    expect(replyStage(open, true, 1, null)).toBe("in_review");
    expect(replyStage({ ...open, bucket: "inProgress" }, true, 0, null)).toBe("in_progress");
    expect(replyStage(open, true, 0, "in-progress")).toBe("in_progress");
    expect(replyStage({ ...open, labels: ["status/ready"] }, true, 0, null)).toBe("triaged");
    expect(replyStage({ ...open, labels: ["priority/high"] }, true, 0, null)).toBe("triaged");
    expect(replyStage({ ...open, labels: ["status/open"] }, true, 0, null)).toBe("new");
  });

  it("finds the release the issue is planned in, with its due date", () => {
    expect(replyRelease(RELEASES, 7)).toEqual({
      release: { version: "v1.4.0", due: "2026-12-01", shipped: false },
      state: "merged",
    });
    expect(replyRelease(RELEASES, 9)?.release).toEqual({
      version: "v1.5.0",
      due: null,
      shipped: false,
    });
    // A dependency of another repo with the same number is not this issue.
    expect(replyRelease(RELEASES, 12)).toBeNull();
    expect(replyRelease(null, 7)).toBeNull();
  });
});

describe("reply starters and origin (#1853)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("shows an origin as host, repository and number", () => {
    expect(originRef({ url: "https://github.com/acme/widget/issues/164", number: 164 })).toBe(
      "github.com/acme/widget#164",
    );
    expect(
      originRef({ url: "https://gitlab.example.org/group/sub/proj/-/issues/3", number: 3 }),
    ).toBe("gitlab.example.org/group/sub/proj#3");
    expect(originRef({ url: "not a url", number: 1 })).toBe("not a url");
  });
});

describe("the demo's reply (#1853)", () => {
  it("finds a pasted notification and an Extern line, and drafts from facts", () => {
    const pasted = demoReplyTarget(
      "octo-reporter created an issue (acme/widget#164)\n\nExport is broken.\n\n—\nReply to this email directly",
    );
    expect(pasted?.origin).toMatchObject({
      url: "https://github.com/acme/widget/issues/164",
      reporter: "octo-reporter",
      found: "pasted_notice",
    });
    expect(pasted?.poster?.login).toBe("alex-dev");
    const extern = demoReplyTarget("Extern: https://codeberg.org/fans/widget/issues/31\n\nDark.");
    expect(extern?.poster).toBeNull();
    expect(demoReplyTarget("Plain issue.")).toBeNull();
    if (pasted === null) return;
    const context = demoReplyContext(
      pasted,
      "octo-reporter created an issue (acme/widget#164)\n\nExport is broken.\n\n—\nReply",
    );
    expect(context.source.text).toBe("Export is broken.");
    const draft = demoReplyDraft({
      source: context.source,
      facts: {
        stage: "merged",
        release: { version: "v1.4.0", due: "2026-12-01", shipped: false },
        name_due: false,
      },
      template: null,
      previous: null,
      instruction: null,
    });
    expect(draft).toContain("@octo-reporter");
    expect(draft).toContain("v1.4.0");
    expect(draft).not.toContain("2026-12-01");
  });
});

describe("the e-mail reply (#2066)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("encodes subject and text with umlauts, special characters and line breaks", () => {
    const link = mailtoLink(
      "jana.weber@example.org",
      "Your report: Größe & Speicher?",
      "Hallo Jana,\n\n100 % behoben: a+b=c #1",
    );
    expect(link.withBody).toBe(true);
    expect(link.url).toBe(
      "mailto:jana.weber@example.org?subject=Your%20report%3A%20Gr%C3%B6%C3%9Fe%20%26%20Speicher%3F" +
        "&body=Hallo%20Jana%2C%0D%0A%0D%0A100%20%25%20behoben%3A%20a%2Bb%3Dc%20%231",
    );
    // What a mail program decodes is the text as written, with CRLF line breaks.
    const body = new URL(link.url).searchParams.get("body");
    expect(body).toBe("Hallo Jana,\r\n\r\n100 % behoben: a+b=c #1");
    // An address cannot add fields of its own.
    expect(mailtoLink("a@example.org?cc=x@example.org", "s", "b").url).toMatch(
      /^mailto:a@example\.org%3Fcc%3Dx@example\.org\?subject=/,
    );
  });

  it("leaves a too long text out of the link and keeps the subject", () => {
    const long = "ä".repeat(400);
    const link = mailtoLink("a@example.org", "Subject", long);
    expect(link.withBody).toBe(false);
    expect(link.url).toBe("mailto:a@example.org?subject=Subject");
    const fits = mailtoLink("a@example.org", "Subject", "x".repeat(100));
    expect(fits.withBody).toBe(true);
    expect(fits.url.length).toBeLessThanOrEqual(MAX_MAILTO);
    expect(mailtoLink("a@example.org", "S", "x".repeat(60), 60).withBody).toBe(false);
  });

  it("derives the subject from the title and greets by name, never by address", () => {
    expect(mailSubject("Import  stops\nhalfway")).toBe("Your report: Import stops halfway");
    expect(mailSubject("x".repeat(300)).length).toBeLessThan(140);
    setLanguage("de");
    expect(mailSubject("Absturz")).toBe("Deine Meldung: Absturz");
    expect(originRef({ url: "mailto:jana@example.org", number: 0 })).toBe("jana@example.org");
  });

  it("the demo finds the e-mail reporter and drafts without a mention", () => {
    const body =
      "## What happened\n\nIt stops.\n\n## Source\n\nReported externally by Tomás Pérez <tomas@example.com>.\nExtern: mailto:tomas@example.com";
    const target = demoReplyTarget(body);
    expect(target?.origin).toMatchObject({
      found: "email",
      email: "tomas@example.com",
      reporter: "Tomás Pérez",
      url: "mailto:tomas@example.com",
    });
    expect(target?.poster).toBeNull();
    if (target === null) return;
    const context = demoReplyContext(target, body);
    expect(context.source.from).toBe("mail");
    expect(context.source.text).not.toContain("example.com");
    const draft = demoReplyDraft({
      source: context.source,
      facts: { stage: "done", release: null, name_due: false },
      template: "fixed",
      previous: null,
      instruction: null,
    });
    expect(draft.startsWith("Hi Tomás Pérez,")).toBe(true);
    expect(draft).not.toContain("@");
    expect(demoReplyTarget("Contact: tomas@example.com")).toBeNull();
  });

  it("takes the AI's subject in the reply's language, else the app's own", () => {
    setLanguage("de");
    // The reporter writes Polish: the subject follows the reply, not the app language.
    expect(draftSubject("Twoje zgłoszenie: eksport", "Export bricht ab")).toBe(
      "Twoje zgłoszenie: eksport",
    );
    expect(draftSubject("  Re:\n  Export  ", "x")).toBe("Re: Export");
    // None, empty or too long: the localized template subject.
    expect(draftSubject(null, "Export bricht ab")).toBe("Deine Meldung: Export bricht ab");
    expect(draftSubject("   ", "Export")).toBe("Deine Meldung: Export");
    expect(draftSubject("ł".repeat(MAX_SUBJECT + 1), "Export")).toBe("Deine Meldung: Export");
    expect(draftSubject("ł".repeat(MAX_SUBJECT), "Export")).toBe("ł".repeat(MAX_SUBJECT));
  });

  it("the demo drafts a subject only for an e-mail", () => {
    const request = {
      source: { reporter: "Jana Weber", text: "x", comments: [], from: "mail" as const },
      facts: { stage: "done" as const, release: null, name_due: false },
      template: "fixed" as const,
      previous: null,
      instruction: null,
      title: "Fixed crash on start",
    };
    expect(demoReplyDrafted(request).subject).toBe("Re: your report – Fixed crash on start");
    const forge = { ...request, source: { ...request.source, from: "pasted" as const } };
    expect(demoReplyDrafted(forge).subject).toBeNull();
  });

  it("the demo's reminders go once settled", () => {
    expect(demoReplyReminders("a", "o/r").map((r) => r.number)).toEqual([101, 103]);
    demoSettleReminder("a", "o/r", 101);
    expect(demoReplyReminders("a", "o/r").map((r) => r.number)).toEqual([103]);
  });
});
