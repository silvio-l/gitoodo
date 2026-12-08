import { describe, expect, it, vi } from "vitest";

import {
  buildRequest,
  canSend,
  checkDraft,
  deliver,
  type Draft,
  type Fetcher,
  offersMail,
  pagePath,
  type RelayRequest,
  resolveRelay,
  retryAfterSeconds,
  statusFromResponse,
  type StatusTexts,
  statusText,
} from "./contact";
import { en } from "./copy/en";

const config = { url: "https://relay.example.test/v1/feedback", sender: "gitoodo-web-test" };
const context = {
  lang: "de",
  path: "/gitoodo/de/?utm_source=x#faq",
  idempotencyKey: "draft-key-0001",
};
const draft: Draft = { category: "idea", message: "  Eine Idee  ", email: " a@b.de ", website: "" };

function request(d: Draft = draft): RelayRequest {
  const built = buildRequest(config, d, context);
  if (!("request" in built)) throw new Error("expected a request");
  return built.request;
}

describe("resolveRelay", () => {
  it("uses the test sender for local builds and the live one for production", () => {
    expect(resolveRelay(false, {})).toEqual({
      url: "https://relay.silvio-und-maik.de/v1/feedback",
      sender: "gitoodo-web-test",
    });
    expect(resolveRelay(true, {}).sender).toBe("gitoodo-web");
  });

  it("lets the environment override both", () => {
    expect(
      resolveRelay(true, {
        GITOODO_SITE_RELAY_URL: " https://relay.fork.test/v1/feedback ",
        GITOODO_SITE_RELAY_SENDER: "fork-web",
      }),
    ).toEqual({ url: "https://relay.fork.test/v1/feedback", sender: "fork-web" });
  });
});

describe("checkDraft", () => {
  it("needs a message and accepts an empty email", () => {
    expect(checkDraft({ ...draft, message: "   " })).toBe("message");
    expect(checkDraft({ ...draft, message: "x".repeat(5001) })).toBe("message");
    expect(checkDraft({ ...draft, email: "" })).toBeNull();
    expect(checkDraft({ ...draft, email: "not-an-address" })).toBe("email");
    expect(checkDraft({ ...draft, email: `${"a".repeat(250)}@b.de` })).toBe("email");
  });
});

describe("buildRequest", () => {
  it("sends exactly the fields the relay's browser senders accept", () => {
    const r = request();
    expect(r.url).toBe(config.url);
    expect(r.init).toMatchObject({
      method: "POST",
      headers: { "Content-Type": "application/json" },
      credentials: "omit",
      mode: "cors",
    });
    expect(Object.keys(r.init.headers)).toEqual(["Content-Type"]);
    expect(JSON.parse(r.init.body)).toEqual({
      sender: "gitoodo-web-test",
      message: "Eine Idee",
      category: "idea",
      email: "a@b.de",
      lang: "de",
      page: "/gitoodo/de/",
      idempotency_key: context.idempotencyKey,
      website: "",
    });
  });

  it("leaves out empty optional fields and never sends app fields", () => {
    const body = JSON.parse(request({ ...draft, category: null, email: "" }).init.body) as Record<
      string,
      unknown
    >;
    expect(body).not.toHaveProperty("category");
    expect(body).not.toHaveProperty("email");
    expect(body).not.toHaveProperty("anonymous");
    expect(body).not.toHaveProperty("app_version");
  });

  it("passes the honeypot on unchanged", () => {
    expect(JSON.parse(request({ ...draft, website: "spam" }).init.body)).toMatchObject({
      website: "spam",
    });
  });

  it("drops an idempotency key the relay would refuse", () => {
    const built = buildRequest(config, draft, { ...context, idempotencyKey: "short" });
    expect("request" in built && JSON.parse(built.request.init.body)).not.toHaveProperty(
      "idempotency_key",
    );
  });

  it("returns the field to fix instead of a request", () => {
    expect(buildRequest(config, { ...draft, message: "" }, context)).toEqual({
      invalid: "message",
    });
  });

  it("cuts the page to a path within the relay's limit", () => {
    expect(pagePath("/a?b#c")).toBe("/a");
    expect(pagePath("")).toBe("/");
    expect(pagePath(`/${"x".repeat(300)}`)).toHaveLength(200);
  });
});

describe("statusFromResponse", () => {
  const now = 1_000_000;

  it("reads the reference of a sent message", () => {
    expect(statusFromResponse(201, { reference: "FB-123" }, null, now)).toEqual({
      kind: "sent",
      reference: "FB-123",
    });
    expect(statusFromResponse(201, null, null, now)).toEqual({ kind: "sent", reference: "" });
  });

  it("waits for Retry-After on 429 and 503", () => {
    expect(statusFromResponse(429, { error: "rate_limited" }, "120", now)).toEqual({
      kind: "rateLimited",
      until: now + 120_000,
    });
    expect(statusFromResponse(503, null, "30", now)).toEqual({
      kind: "unavailable",
      until: now + 30_000,
    });
  });

  it("maps the final errors", () => {
    expect(statusFromResponse(400, { error: "invalid_request" }, null, now)).toEqual({
      kind: "rejected",
      tooLong: false,
    });
    expect(statusFromResponse(413, null, null, now)).toEqual({ kind: "rejected", tooLong: true });
    expect(statusFromResponse(403, null, null, now)).toEqual({ kind: "unreachable" });
    expect(statusFromResponse(415, null, null, now)).toEqual({ kind: "unreachable" });
  });
});

describe("retryAfterSeconds", () => {
  const now = Date.parse("2026-11-16T12:00:00Z");
  it("reads seconds and HTTP dates, with a default", () => {
    expect(retryAfterSeconds("90", now)).toBe(90);
    expect(retryAfterSeconds("0", now)).toBe(1);
    expect(retryAfterSeconds("Mon, 16 Nov 2026 12:05:00 GMT", now)).toBe(300);
    expect(retryAfterSeconds(null, now)).toBe(60);
    expect(retryAfterSeconds("soon", now)).toBe(60);
  });
});

describe("canSend and offersMail", () => {
  it("blocks while sending and until the wait is over", () => {
    expect(canSend({ kind: "sending" }, 0)).toBe(false);
    expect(canSend({ kind: "rateLimited", until: 10 }, 5)).toBe(false);
    expect(canSend({ kind: "rateLimited", until: 10 }, 10)).toBe(true);
    expect(canSend({ kind: "unavailable", until: 10 }, 5)).toBe(false);
    expect(canSend({ kind: "rejected", tooLong: false }, 0)).toBe(true);
  });

  it("offers the mail address when the relay cannot help", () => {
    expect(offersMail({ kind: "unreachable" })).toBe(true);
    expect(offersMail({ kind: "unavailable", until: 0 })).toBe(true);
    expect(offersMail({ kind: "rateLimited", until: 0 })).toBe(false);
  });
});

describe("statusText", () => {
  const texts: StatusTexts = en.contact.status;
  it("fills the reference and the localized wait", () => {
    expect(statusText({ kind: "sent", reference: "FB-9" }, texts, "en", 0)).toContain("FB-9");
    expect(statusText({ kind: "rateLimited", until: 300_000 }, texts, "en", 0)).toContain(
      "5 minutes",
    );
    expect(statusText({ kind: "unavailable", until: 2 * 3600_000 }, texts, "de", 0)).toBe(
      texts.unavailable.replace("{time}", "2 Stunden"),
    );
    expect(statusText({ kind: "idle" }, texts, "en", 0)).toBe("");
  });
});

describe("deliver (mocked fetch, no network)", () => {
  const answer = (status: number, body: unknown, retryAfter: string | null = null) =>
    vi.fn<Fetcher>(() =>
      Promise.resolve({
        status,
        headers: { get: (name: string) => (name === "Retry-After" ? retryAfter : null) },
        json: () => Promise.resolve(body),
      }),
    );

  it("posts the built request once and returns the reference", async () => {
    const fetcher = answer(201, { reference: "FB-42" });
    const r = request();
    await expect(deliver(fetcher, r, () => 0)).resolves.toEqual({
      kind: "sent",
      reference: "FB-42",
    });
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(fetcher).toHaveBeenCalledWith(r.url, r.init);
  });

  it("reads Retry-After from a 429", async () => {
    await expect(
      deliver(answer(429, { error: "daily_limit_reached" }, "60"), request(), () => 0),
    ).resolves.toEqual({
      kind: "rateLimited",
      until: 60_000,
    });
  });

  it("treats a thrown fetch (offline or no CORS) as unreachable", async () => {
    const fetcher = vi.fn<Fetcher>(() => Promise.reject(new TypeError("Failed to fetch")));
    await expect(deliver(fetcher, request(), () => 0)).resolves.toEqual({ kind: "unreachable" });
  });

  it("copes with a body that is not JSON", async () => {
    const fetcher = vi.fn<Fetcher>(() =>
      Promise.resolve({
        status: 503,
        headers: { get: () => null },
        json: () => Promise.reject(new SyntaxError("not json")),
      }),
    );
    await expect(deliver(fetcher, request(), () => 0)).resolves.toEqual({
      kind: "unavailable",
      until: 60_000,
    });
  });
});
