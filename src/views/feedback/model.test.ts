import { describe, expect, it } from "vitest";
import {
  buildSubmission,
  canSend,
  canSendMessage,
  fitsRelay,
  isDelivered,
  MAX_MESSAGE_CHARS,
  newMessageId,
  parseOutboxEvent,
  parseStatus,
  parseSubmit,
  detailsText,
  EMPTY_FEEDBACK,
  feedbackBody,
  isValidEmail,
  logText,
  NO_ATTACHMENTS,
  NO_REPLY,
  parseDiagnostics,
  parseDraft,
  INVALID_REPLY,
  replyAddress,
  serializeDraft,
  withoutPending,
  addScreenshot,
  replaceScreenshot,
  MAX_SCREENSHOT_BYTES,
  MAX_SCREENSHOTS,
  parseAttached,
  parseAttachment,
  parsePendingScreenshots,
  previewSource,
  screenshotBytes,
  screenshotRoom,
  screenshotsFit,
  type FeedbackMessage,
  type Screenshot,
} from "./model";

const RAW = {
  version: "0.1.0",
  os: "macos",
  arch: "aarch64",
  channel: "direct",
  log: [
    "2026-11-10T09:15:02.123Z warn sync/sync_failed",
    "2026-11-10T09:16:00Z info app/app_start",
  ],
};

const DIAGNOSTICS = parseDiagnostics(RAW);

function message(overrides: Partial<FeedbackMessage> = {}): FeedbackMessage {
  return {
    category: null,
    text: "It crashed",
    diagnostics: DIAGNOSTICS,
    attach: NO_ATTACHMENTS,
    reply: NO_REPLY,
    screenshots: [],
    ...overrides,
  };
}

/** Values the app knows but must never send. */
const SECRETS = [
  "ghp" + "_abcdefghijklmnopqrstuvwxyz0123456789",
  "https://git.example.com/alice/secret",
  "git.example.com",
  "alice",
  "/Users/alice/.claude",
  "C:\\Users\\alice",
];

describe("empty-text rule", () => {
  it.each([
    ["", false],
    ["   \n\t", false],
    ["ok", true],
  ])("%j can be sent: %s", (text, expected) => {
    expect(canSend(text)).toBe(expected);
  });
});

describe("draft storage", () => {
  it("round-trips text and category", () => {
    const draft = { category: "problem", text: "Crash", pendingId: null, pendingChoices: null };
    expect(parseDraft(serializeDraft({ ...draft, category: "problem" }))).toEqual(draft);
  });

  it("keeps the choices of a waiting message, and only while it waits", () => {
    const pendingChoices = {
      attach: { details: true, log: false },
      reply: { enabled: true, email: "me@example.org" },
    };
    const waiting = {
      category: "idea" as const,
      text: "Idea",
      pendingId: "abcd-1234",
      pendingChoices,
    };
    expect(parseDraft(serializeDraft(waiting))).toEqual(waiting);
    expect(parseDraft(serializeDraft(withoutPending(waiting)))).toEqual({
      category: "idea",
      text: "Idea",
      pendingId: null,
      pendingChoices: null,
    });
    const stray = JSON.stringify({ text: "x", pendingId: null, pendingChoices });
    expect(parseDraft(stray).pendingChoices).toBeNull();
  });

  it("drops empty drafts and unknown data", () => {
    expect(serializeDraft(EMPTY_FEEDBACK)).toBeNull();
    expect(serializeDraft({ ...EMPTY_FEEDBACK, text: "  " })).toBeNull();
    expect(parseDraft(null)).toEqual(EMPTY_FEEDBACK);
    expect(parseDraft("{")).toEqual(EMPTY_FEEDBACK);
    expect(parseDraft('{"category":"spam","text":3}')).toEqual(EMPTY_FEEDBACK);
    expect(parseDraft('{"text":"x","pendingId":"a b"}').pendingId).toBeNull();
  });
});

describe("diagnostics builder", () => {
  it("previews exactly version, OS, architecture and channel", () => {
    expect(DIAGNOSTICS).not.toBeNull();
    if (DIAGNOSTICS === null) return;
    expect(detailsText(DIAGNOSTICS)).toBe(
      "App version: 0.1.0\nOS: macos\nArchitecture: aarch64\nBuild channel: direct",
    );
    expect(logText(DIAGNOSTICS)).toBe(RAW.log.join("\n"));
  });

  it("rejects a missing answer", () => {
    expect(parseDiagnostics(null)).toBeNull();
    expect(parseDiagnostics("0.1.0")).toBeNull();
  });
});

describe("redaction", () => {
  it("drops unknown fields and replaces odd values", () => {
    const diagnostics = parseDiagnostics({
      version: SECRETS[1],
      os: SECRETS[4],
      arch: "x86_64 token=abc",
      channel: 3,
      token: SECRETS[0],
      user: "alice",
      log: [
        "2026-11-10T09:15:02Z warn sync/sync_failed",
        `2026-11-10T09:15:02Z warn sync/${SECRETS[1]}`,
        "2026-11-10T09:15:02Z warn sync/failed for alice",
        SECRETS[0],
        42,
      ],
    });
    expect(diagnostics).toEqual({
      version: "unknown",
      os: "unknown",
      arch: "unknown",
      channel: "unknown",
      log: ["2026-11-10T09:15:02Z warn sync/sync_failed"],
    });
  });

  it("never sends tokens, repo URLs, usernames or paths, even with everything ticked", () => {
    const raw = {
      ...RAW,
      token: SECRETS[0],
      repo: SECRETS[1],
      path: SECRETS[4],
      log: [...RAW.log, ...SECRETS],
    };
    const body = feedbackBody(
      message({
        diagnostics: parseDiagnostics(raw),
        attach: { details: true, log: true },
        reply: { enabled: true, email: "me@example.org" },
      }),
    );
    for (const secret of SECRETS) expect(body).not.toContain(secret);
  });

  it("keeps at most the 20 latest log entries", () => {
    const log = Array.from(
      { length: 30 },
      (_, i) => `2026-11-10T09:00:${String(i).padStart(2, "0")}Z info sync/run`,
    );
    const diagnostics = parseDiagnostics({ ...RAW, log });
    expect(diagnostics?.log).toHaveLength(20);
    expect(diagnostics?.log[0]).toBe(log[10]);
  });
});

describe("opt-in", () => {
  it("sends only the text when nothing is ticked", () => {
    expect(feedbackBody(message())).toBe("It crashed");
  });

  it("adds each block only when ticked, exactly as previewed", () => {
    if (DIAGNOSTICS === null) throw new Error("diagnostics");
    expect(feedbackBody(message({ attach: { details: true, log: false } }))).toBe(
      `It crashed\n\nTechnical details:\n${detailsText(DIAGNOSTICS)}`,
    );
    expect(feedbackBody(message({ attach: { details: false, log: true } }))).toBe(
      `It crashed\n\nLog:\n${logText(DIAGNOSTICS)}`,
    );
  });

  it("adds nothing for ticks without data", () => {
    const attach = { details: true, log: true };
    expect(feedbackBody(message({ diagnostics: null, attach }))).toBe("It crashed");
    const noLog = parseDiagnostics({ ...RAW, log: [] });
    expect(feedbackBody(message({ diagnostics: noLog, attach }))).not.toContain("Log:");
  });

  it("body matches the preview blocks and carries no reply line", () => {
    if (DIAGNOSTICS === null) throw new Error("diagnostics");
    const body = feedbackBody(
      message({
        attach: { details: true, log: true },
        reply: { enabled: true, email: "me@example.org" },
      }),
    );
    expect(body).toBe(
      [
        "It crashed",
        `Technical details:\n${detailsText(DIAGNOSTICS)}`,
        `Log:\n${logText(DIAGNOSTICS)}`,
      ].join("\n\n"),
    );
  });
});

describe("reply rule", () => {
  it.each([
    ["me@example.org", true],
    ["  me.name+tag@sub.example.org ", true],
    ["", false],
    ["me", false],
    ["me@example", false],
    ["me@@example.org", false],
    ["a@b.org,c@d.org", false],
    ["Me <me@example.org>", false],
    ["me@exa mple.org", false],
    [`${"a".repeat(250)}@example.org`, false],
  ])("%j is a valid address: %s", (email, expected) => {
    expect(isValidEmail(email)).toBe(expected);
  });

  it("is anonymous by default and sends no identity", () => {
    expect(NO_REPLY.enabled).toBe(false);
    expect(replyAddress(NO_REPLY)).toBeNull();
    const body = feedbackBody(message({ reply: { enabled: false, email: "me@example.org" } }));
    expect(body).not.toContain("me@example.org");
  });

  it("asks for a valid address only when switched on", () => {
    expect(replyAddress({ enabled: true, email: "nope" })).toBe(INVALID_REPLY);
    expect(canSendMessage(message({ reply: { enabled: true, email: "nope" } }))).toBe(false);
    expect(canSendMessage(message({ reply: { enabled: true, email: " me@example.org " } }))).toBe(
      true,
    );
    expect(replyAddress({ enabled: true, email: " me@example.org " })).toBe("me@example.org");
    expect(canSendMessage(message({ text: " ", reply: NO_REPLY }))).toBe(false);
  });

  it("nothing is preselected", () => {
    expect(NO_ATTACHMENTS).toEqual({ details: false, log: false });
  });
});

describe("relay payload", () => {
  it("is exactly category, previewed body, version and the id", () => {
    const payload = buildSubmission(
      message({ category: "idea", text: "  Dark mode  " }),
      "id-12345678",
    );
    expect(payload).toEqual({
      id: "id-12345678",
      category: "idea",
      message: "Dark mode",
      email: null,
      anonymous: true,
      app_version: "0.1.0",
      attachments: [],
    });
  });

  it("adds the reply address only when reply contact is on", () => {
    const on = buildSubmission(
      message({ reply: { enabled: true, email: " me@example.org " } }),
      "id-12345678",
    );
    expect(on.email).toBe("me@example.org");
    expect(on.anonymous).toBe(false);
    const off = buildSubmission(
      message({ reply: { enabled: false, email: "me@example.org" } }),
      "id-12345678",
    );
    expect(off.email).toBeNull();
    expect(off.anonymous).toBe(true);
    expect(off.message).not.toContain("me@example.org");
  });

  it("generates ids the relay accepts, a new one per message", () => {
    const a = newMessageId();
    expect(a).toMatch(/^[A-Za-z0-9_-]{8,128}$/);
    expect(newMessageId()).not.toBe(a);
  });

  it("blocks a text the relay would refuse", () => {
    expect(fitsRelay("x".repeat(MAX_MESSAGE_CHARS))).toBe(true);
    expect(fitsRelay("x".repeat(MAX_MESSAGE_CHARS + 1))).toBe(false);
    expect(canSendMessage(message({ text: "x".repeat(MAX_MESSAGE_CHARS + 1) }))).toBe(false);
  });
});

describe("send states", () => {
  it("shows a receipt only for an accepted message with a reference", () => {
    expect(parseSubmit({ kind: "accepted", reference: "FB-ABC123XYZ0" })).toEqual({
      kind: "sent",
      reference: "FB-ABC123XYZ0",
    });
    expect(isDelivered(parseSubmit({ kind: "accepted", reference: "FB-ABC123XYZ0" }))).toBe(true);
    for (const raw of [
      { kind: "accepted" },
      { kind: "accepted", reference: "<b>x</b>" },
      { kind: "rejected" },
      { kind: "other" },
      null,
      "accepted",
    ]) {
      expect(isDelivered(parseSubmit(raw))).toBe(false);
    }
  });

  it("maps queued, refused and cooldown answers", () => {
    expect(parseSubmit({ kind: "queued" })).toEqual({ kind: "queued" });
    expect(parseSubmit({ kind: "rejected" })).toEqual({ kind: "failed" });
    expect(parseSubmit({ kind: "cooldown", wait_secs: 41.2 })).toEqual({
      kind: "cooldown",
      waitSecs: 42,
    });
  });

  it("follows the outbox status of the waiting message", () => {
    expect(parseStatus({ kind: "pending" })).toEqual({ kind: "queued" });
    expect(parseStatus({ kind: "delivered", reference: "FB-ABC123XYZ0" })).toEqual({
      kind: "sent",
      reference: "FB-ABC123XYZ0",
    });
    expect(parseStatus({ kind: "expired" })).toEqual({ kind: "expired" });
    expect(parseStatus({ kind: "rejected" })).toEqual({ kind: "failed" });
    expect(parseStatus(null)).toBeNull();
  });

  it("ignores events of other messages", () => {
    const event = { id: "id-12345678", status: { kind: "delivered", reference: "FB-ABC123XYZ0" } };
    expect(parseOutboxEvent(event, "id-12345678")).toEqual({
      kind: "sent",
      reference: "FB-ABC123XYZ0",
    });
    expect(parseOutboxEvent(event, "id-other-99")).toBeNull();
    expect(parseOutboxEvent(event, null)).toBeNull();
  });
});

describe("screenshots (#207)", () => {
  // A 1x1 PNG in Base64 (as the core hands it back, already cleaned).
  const PNG =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

  function shot(data = PNG, size?: number): Screenshot {
    const parsed = parseAttached({
      kind: "ok",
      attachment: { name: "screenshot-1.png", type: "image/png", data },
      size: 0,
    });
    if (parsed.kind !== "ok") throw new Error("not taken");
    return size === undefined ? parsed.shot : { ...parsed.shot, size };
  }

  function distinct(n: number, size: number): Screenshot {
    // Base64 of distinct content, so the duplicate check does not merge them.
    return shot(`${"A".repeat(4 * n)}${PNG}`, size);
  }

  it("nothing is attached unless the user adds it", () => {
    expect(message().screenshots).toEqual([]);
    expect(buildSubmission(message(), "id-12345678").attachments).toEqual([]);
  });

  it("takes only well-formed PNG or JPEG answers of the core and knows their size", () => {
    const s = shot();
    expect(s.attachment).toEqual({ name: "screenshot-1.png", type: "image/png", data: PNG });
    expect(s.size).toBe(69);
    expect(parseAttachment({ name: "a.svg", type: "image/svg+xml", data: PNG })).toBeNull();
    expect(parseAttachment({ name: "../x.png", type: "image/png", data: PNG })).toBeNull();
    expect(parseAttachment({ name: "a.png", type: "image/png", data: "not base64!" })).toBeNull();
    expect(parseAttachment({ name: "a.png", type: "image/png", data: "" })).toBeNull();
    expect(parseAttached({ kind: "invalid", reason: "format" })).toEqual({
      kind: "invalid",
      problem: "format",
    });
    expect(parseAttached({ kind: "invalid", reason: "too_large" })).toEqual({
      kind: "invalid",
      problem: "too_large",
    });
    // Anything unexpected counts as an image that could not be read.
    expect(parseAttached(null)).toEqual({ kind: "invalid", problem: "damaged" });
    expect(parseAttached({ kind: "ok", attachment: { name: "x" } })).toEqual({
      kind: "invalid",
      problem: "damaged",
    });
  });

  it("allows at most four screenshots", () => {
    let shots: readonly Screenshot[] = [];
    for (let n = 1; n <= MAX_SCREENSHOTS; n += 1) {
      const next = addScreenshot(shots, distinct(n, 1000));
      expect(next.problem).toBeNull();
      shots = next.shots;
    }
    expect(shots).toHaveLength(4);
    expect(screenshotRoom(shots)).toBe(0);
    const fifth = addScreenshot(shots, distinct(5, 1000));
    expect(fifth.problem).toBe("too_many");
    expect(fifth.shots).toBe(shots);
  });

  it("puts a marked-up screenshot in place while the size allows it (#1857)", () => {
    const shots = addScreenshot(
      addScreenshot([], distinct(1, 1000)).shots,
      distinct(2, 1000),
    ).shots;
    const marked = distinct(3, 2000);
    const next = replaceScreenshot(shots, 1, marked);
    expect(next.problem).toBeNull();
    expect(next.shots.map((s) => s.size)).toEqual([1000, 2000]);
    expect(next.shots[0]).toBe(shots[0]);
    const huge = replaceScreenshot(shots, 0, distinct(4, MAX_SCREENSHOT_BYTES));
    expect(huge.problem).toBe("too_large");
    expect(huge.shots).toBe(shots);
    expect(replaceScreenshot(shots, 5, marked).shots).toBe(shots);
  });

  it("allows at most 4 MB together", () => {
    const first = addScreenshot([], distinct(1, 3_000_000));
    expect(first.problem).toBeNull();
    const second = addScreenshot(first.shots, distinct(2, 1_000_001));
    expect(second.problem).toBe("too_large");
    expect(second.shots).toEqual(first.shots);
    const fits = addScreenshot(first.shots, distinct(2, 1_000_000));
    expect(fits.problem).toBeNull();
    expect(screenshotBytes(fits.shots)).toBe(MAX_SCREENSHOT_BYTES);
    expect(screenshotsFit(fits.shots)).toBe(true);
    expect(screenshotsFit([...fits.shots, distinct(3, 1)])).toBe(false);
  });

  it("keeps the same image once", () => {
    const once = addScreenshot([], shot());
    const twice = addScreenshot(once.shots, shot());
    expect(twice.problem).toBeNull();
    expect(twice.shots).toHaveLength(1);
  });

  it("does not send screenshots over the limits", () => {
    const tooLarge = [distinct(1, 3_000_000), distinct(2, 1_500_000)];
    expect(canSendMessage(message({ screenshots: tooLarge }))).toBe(false);
    expect(canSendMessage(message({ screenshots: [shot()] }))).toBe(true);
  });

  it("sends the screenshots exactly as previewed, in order", () => {
    const shots = [shot(), distinct(1, 10)];
    const payload = buildSubmission(message({ screenshots: shots }), "id-12345678");
    expect(payload.attachments).toEqual(shots.map((s) => s.attachment));
    expect(previewSource(shot().attachment)).toBe(`data:image/png;base64,${PNG}`);
    // The text body stays free of them.
    expect(payload.message).toBe("It crashed");
  });

  it("restores the screenshots of a waiting message from the outbox, within the limit", () => {
    const one = { name: "screenshot-1.png", type: "image/png", data: PNG };
    expect(parsePendingScreenshots([one, { name: "bad" }]).map((s) => s.attachment)).toEqual([one]);
    expect(parsePendingScreenshots(Array.from({ length: 6 }, () => one))).toHaveLength(4);
    expect(parsePendingScreenshots(null)).toEqual([]);
  });
});
