// The contact widget's model: relay settings, request building, answer handling and the status
// texts. Pure (no DOM, no fetch), so exactly what leaves the page is tested without a browser;
// contactWidget.ts wires it to the markup from render.ts.
//
// Contract: the relay's "Website use (browser, CORS)" interface. The page posts JSON to
// `POST /v1/feedback` with the browser sender `gitoodo-web` (production) or `gitoodo-web-test`
// (local preview); the relay mails it to the team and answers with a reference.

/** Address of the team's relay; the same service the app's feedback uses. */
const RELAY_URL = "https://relay.silvio-und-maik.de/v1/feedback";

/** Browser senders the relay knows; the test one marks its mails with [TEST]. */
const SENDER_PRODUCTION = "gitoodo-web";
const SENDER_TEST = "gitoodo-web-test";

/** Where the widget posts; set at build time (site/build.ts). */
export interface RelayConfig {
  readonly url: string;
  readonly sender: string;
}

/**
 * Relay settings of one build. `npm run site:build` targets the test sender (local preview);
 * `--production` the real one. GITOODO_SITE_RELAY_URL and GITOODO_SITE_RELAY_SENDER override
 * both, e.g. for a fork with its own relay.
 */
export function resolveRelay(
  production: boolean,
  env: Readonly<Record<string, string | undefined>>,
): RelayConfig {
  const url = env["GITOODO_SITE_RELAY_URL"]?.trim() ?? "";
  const sender = env["GITOODO_SITE_RELAY_SENDER"]?.trim() ?? "";
  return {
    url: url === "" ? RELAY_URL : url,
    sender: sender === "" ? (production ? SENDER_PRODUCTION : SENDER_TEST) : sender,
  };
}

export const CATEGORIES = ["problem", "idea", "other"] as const;
type Category = (typeof CATEGORIES)[number];

/** Limits of the browser senders (the relay's sender configuration). */
export const MAX_MESSAGE = 5000;
export const MAX_EMAIL = 254;
const MAX_LANG = 35;
const MAX_PAGE = 200;

/** What the visitor typed; kept as is across errors and closing the panel. */
export interface Draft {
  readonly category: Category | null;
  readonly message: string;
  readonly email: string;
  /** The honeypot `website`: hidden from people, sent unchanged. */
  readonly website: string;
}

/** Page context sent along, so the team knows which language and page the message came from. */
export interface Context {
  readonly lang: string;
  readonly path: string;
  /** One key per draft, so a retried send never mails twice (relay idempotency). */
  readonly idempotencyKey: string;
}

/** Field the visitor has to fix before anything is sent. */
export type InvalidField = "message" | "email";

/** Same check the relay applies; the browser's own `type=email` check is looser. */
const EMAIL = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function checkDraft(draft: Draft): InvalidField | null {
  const message = draft.message.trim();
  if (message === "" || message.length > MAX_MESSAGE) return "message";
  const email = draft.email.trim();
  if (email !== "" && (email.length > MAX_EMAIL || !EMAIL.test(email))) return "email";
  return null;
}

/** Path only (no query or fragment), cut to the relay's limit. */
export function pagePath(path: string): string {
  const clean = path.split(/[?#]/)[0] ?? "/";
  return (clean === "" ? "/" : clean).slice(0, MAX_PAGE);
}

export interface RelayRequest {
  readonly url: string;
  readonly init: {
    readonly method: "POST";
    readonly headers: Readonly<Record<string, string>>;
    readonly body: string;
    readonly credentials: "omit";
    readonly mode: "cors";
  };
}

/**
 * The request for a checked draft, or the field to fix. Only the fields the relay's browser
 * senders accept: sender, message, category, email, lang, page, idempotency_key and the honeypot.
 * Empty optional fields are left out instead of sent empty.
 */
export function buildRequest(
  config: RelayConfig,
  draft: Draft,
  context: Context,
): { readonly request: RelayRequest } | { readonly invalid: InvalidField } {
  const invalid = checkDraft(draft);
  if (invalid !== null) return { invalid };
  const email = draft.email.trim();
  const body: Record<string, string> = {
    sender: config.sender,
    message: draft.message.trim(),
  };
  if (draft.category !== null) body["category"] = draft.category;
  if (email !== "") body["email"] = email;
  body["lang"] = context.lang.slice(0, MAX_LANG);
  body["page"] = pagePath(context.path);
  if (/^[A-Za-z0-9_-]{8,128}$/.test(context.idempotencyKey)) {
    body["idempotency_key"] = context.idempotencyKey;
  }
  body["website"] = draft.website;
  return {
    request: {
      url: config.url,
      init: {
        method: "POST",
        // The only request header the relay allows for browsers; no cookies, no credentials.
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
        credentials: "omit",
        mode: "cors",
      },
    },
  };
}

/** States of the widget's form. */
export type Status =
  | { readonly kind: "idle" }
  | { readonly kind: "invalid"; readonly field: InvalidField }
  | { readonly kind: "sending" }
  | { readonly kind: "sent"; readonly reference: string }
  /** 429: wait until `until` (ms since epoch) before sending again. */
  | { readonly kind: "rateLimited"; readonly until: number }
  /** 400/422 (a field the relay refused) or 413 (too long): the visitor can fix it. */
  | { readonly kind: "rejected"; readonly tooLong: boolean }
  /** 503 or another server error: try again after `until` (ms since epoch). */
  | { readonly kind: "unavailable"; readonly until: number }
  /**
   * 403/415, a network error or no CORS answer (a foreign origin makes fetch throw): the relay
   * cannot be used from this page; final for this page view.
   */
  | { readonly kind: "unreachable" };

/** Seconds from a Retry-After header (delta seconds or HTTP date); 60 when missing or odd. */
export function retryAfterSeconds(header: string | null, now: number): number {
  const fallback = 60;
  if (header === null || header.trim() === "") return fallback;
  const value = header.trim();
  if (/^\d+$/.test(value)) return Math.max(1, Number(value));
  const date = Date.parse(value);
  if (Number.isNaN(date)) return fallback;
  return Math.max(1, Math.ceil((date - now) / 1000));
}

/** Reads the relay's answer into the next status. */
export function statusFromResponse(
  status: number,
  body: unknown,
  retryAfter: string | null,
  now: number,
): Status {
  if (status === 201 || status === 200) {
    const reference =
      typeof body === "object" && body !== null
        ? (body as Readonly<Record<string, unknown>>)["reference"]
        : undefined;
    return { kind: "sent", reference: typeof reference === "string" ? reference : "" };
  }
  if (status === 429) {
    return { kind: "rateLimited", until: now + retryAfterSeconds(retryAfter, now) * 1000 };
  }
  if (status === 400 || status === 422) return { kind: "rejected", tooLong: false };
  if (status === 413) return { kind: "rejected", tooLong: true };
  if (status === 403 || status === 415) return { kind: "unreachable" };
  return { kind: "unavailable", until: now + retryAfterSeconds(retryAfter, now) * 1000 };
}

/** The part of `fetch` the widget needs; tests pass a mock, never the network. */
export type Fetcher = (
  url: string,
  init: RelayRequest["init"],
) => Promise<{
  readonly status: number;
  readonly headers: { get(name: string): string | null };
  json(): Promise<unknown>;
}>;

/**
 * Sends one request and reads the answer into the next status. A thrown fetch (offline, blocked,
 * or a foreign origin the relay sends no CORS headers to) is "unreachable".
 */
export async function deliver(
  fetcher: Fetcher,
  request: RelayRequest,
  now: () => number,
): Promise<Status> {
  try {
    const res = await fetcher(request.url, request.init);
    const body: unknown = await res.json().catch(() => null);
    return statusFromResponse(res.status, body, res.headers.get("Retry-After"), now());
  } catch {
    return { kind: "unreachable" };
  }
}

/** Sending is possible unless a send is running or the wait after a 429 is not over. */
export function canSend(status: Status, now: number): boolean {
  if (status.kind === "sending") return false;
  if (status.kind === "rateLimited" || status.kind === "unavailable") return now >= status.until;
  return true;
}

/** True when the page should offer the team's mail address instead. */
export function offersMail(status: Status): boolean {
  return status.kind === "unreachable" || status.kind === "unavailable";
}

/** Texts of the status line, from the page copy. */
export interface StatusTexts {
  readonly sending: string;
  /** `{reference}` is replaced. */
  readonly sent: string;
  readonly sentNoReference: string;
  readonly invalidMessage: string;
  readonly invalidEmail: string;
  /** `{time}` is replaced by a localized duration (also in `unavailable`). */
  readonly rateLimited: string;
  readonly rejected: string;
  readonly tooLong: string;
  readonly unavailable: string;
  readonly unreachable: string;
}

/** "5 minutes" or "1 hour" in the page language; at least one minute. */
function waitText(seconds: number, lang: string): string {
  const minutes = Math.max(1, Math.ceil(seconds / 60));
  const [value, unit] = minutes >= 90 ? [Math.round(minutes / 60), "hour"] : [minutes, "minute"];
  return new Intl.NumberFormat(lang, { style: "unit", unit, unitDisplay: "long" }).format(value);
}

/** The status line for a state; empty when there is nothing to say. */
export function statusText(status: Status, texts: StatusTexts, lang: string, now: number): string {
  switch (status.kind) {
    case "idle":
      return "";
    case "invalid":
      return status.field === "message" ? texts.invalidMessage : texts.invalidEmail;
    case "sending":
      return texts.sending;
    case "sent":
      return status.reference === ""
        ? texts.sentNoReference
        : texts.sent.replace("{reference}", status.reference);
    case "rateLimited":
      return texts.rateLimited.replace(
        "{time}",
        waitText(Math.max(0, (status.until - now) / 1000), lang),
      );
    case "rejected":
      return status.tooLong ? texts.tooLong : texts.rejected;
    case "unavailable":
      return texts.unavailable.replace(
        "{time}",
        waitText(Math.max(0, (status.until - now) / 1000), lang),
      );
    case "unreachable":
      return texts.unreachable;
  }
}

/** Key of the greeting flag in localStorage: set once the greeting was shown, closed or used. */
export const GREETING_KEY = "gitoodo.site.contact.greeted";
