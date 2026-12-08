// Feedback from the phone (#2116): exactly what leaves the phone, and nothing it holds besides.
import { describe, expect, it } from "vitest";

import type { Op, Session } from "./client";
import {
  EMPTY_REPORT,
  MAX_REPORT_CHARS,
  canSendReport,
  reportArgs,
  reportFacts,
  sendReport,
} from "./report";

const ANDROID = "Mozilla/5.0 (Linux; Android 11; Mi A3) AppleWebKit/537.36 Chrome/120 Mobile";
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15";

/** What a paired phone holds and must never send: its key, device id, the desktop, a question. */
const SECRETS = {
  key: "fake-device-key-of-the-phone",
  device: "dev-7f3a9c",
  host: "office-mac",
  token: "fake-forge-token-never-sent",
  question: "Which database should the import use?",
};

describe("a feedback report", () => {
  it("holds the text, the category, the reply address and three facts, nothing else", () => {
    const facts = reportFacts("app", "1.4.2", { userAgent: ANDROID, touchPoints: 5 });
    const args = reportArgs(
      { category: "problem", text: "  The list does not refresh.  ", email: " me@example.org " },
      facts,
      "0f8e6c2a-1b3d-4e5f-8a9b-0c1d2e3f4a5b",
    );
    expect(args).toEqual({
      id: "0f8e6c2a-1b3d-4e5f-8a9b-0c1d2e3f4a5b",
      category: "problem",
      text: "The list does not refresh.",
      email: "me@example.org",
      app_version: "1.4.2",
      system: "android",
      client: "app",
    });
  });

  it("carries no secret of the pairing and no question, even through the session", async () => {
    const sent: Op[] = [];
    // A session that knows everything a paired phone knows.
    const session: Session & typeof SECRETS = {
      ...SECRETS,
      host: SECRETS.host,
      route: () => Promise.resolve("local"),
      call<T>(op: Op): Promise<T> {
        sent.push(op);
        return Promise.resolve({ kind: "accepted", reference: "R-123" } as T);
      },
    };
    const facts = reportFacts("app", "1.4.2", { userAgent: IPHONE, touchPoints: 5 });
    const state = await sendReport(
      session,
      reportArgs(
        { category: "idea", text: "More gestures, please", email: "" },
        facts,
        "id-12345678",
      ),
    );
    expect(state).toEqual({ kind: "sent", reference: "R-123" });
    expect(sent).toHaveLength(1);
    const wire = JSON.stringify(sent[0]);
    for (const secret of Object.values(SECRETS)) expect(wire).not.toContain(secret);
    expect(Object.keys((sent[0] as { args: object }).args).sort()).toEqual(
      ["app_version", "category", "client", "email", "id", "system", "text"].sort(),
    );
    expect(sent[0]).toMatchObject({ op: "feedback", args: { email: null, system: "ios" } });
  });

  it("in a browser names no app version", () => {
    const facts = reportFacts("web", "ignored", { userAgent: ANDROID, touchPoints: 5 });
    expect(facts).toEqual({ version: null, system: "android", client: "browser" });
    expect(
      reportArgs({ ...EMPTY_REPORT, text: "Hi" }, facts, "id-12345678").app_version,
    ).toBeNull();
  });

  it("needs some text within the limit and a valid address when one is given", () => {
    expect(canSendReport(EMPTY_REPORT)).toBe(false);
    expect(canSendReport({ ...EMPTY_REPORT, text: "   " })).toBe(false);
    expect(canSendReport({ ...EMPTY_REPORT, text: "Hi" })).toBe(true);
    expect(canSendReport({ ...EMPTY_REPORT, text: "Hi", email: "not an address" })).toBe(false);
    expect(canSendReport({ ...EMPTY_REPORT, text: "x".repeat(MAX_REPORT_CHARS + 1) })).toBe(false);
  });

  it("shows a refused, queued or held back message as the desktop's dialog does", async () => {
    const replying = (reply: unknown): Session => ({
      host: "h",
      route: () => Promise.resolve("local"),
      call: <T>() => Promise.resolve(reply as T),
    });
    const args = reportArgs(
      { ...EMPTY_REPORT, text: "Hi" },
      reportFacts("web", null, {
        userAgent: ANDROID,
        touchPoints: 5,
      }),
      "id-12345678",
    );
    expect(await sendReport(replying({ kind: "queued" }), args)).toEqual({ kind: "queued" });
    expect(await sendReport(replying({ kind: "cooldown", wait_secs: 12 }), args)).toEqual({
      kind: "cooldown",
      waitSecs: 12,
    });
    expect(await sendReport(replying({ kind: "rejected" }), args)).toEqual({ kind: "failed" });
    expect(await sendReport(replying(null), args)).toEqual({ kind: "failed" });
  });
});
