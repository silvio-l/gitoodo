import { MobileError, type Op, type Session } from "./client";
import {
  AAD_PAIRED,
  VERSION,
  aadCall,
  aadReply,
  decode,
  encode,
  open,
  randomBytes,
  seal,
  startPairing,
  type Offer,
} from "./crypto";
import { MIN_PEER, negotiate, protocolOf } from "./protocol";
import {
  LOCAL_WAIT_MS,
  afterSync,
  bearer,
  callUrl,
  grantOf,
  order,
  usable,
  type Grant,
  type Route,
} from "./route";

/** What the page keeps after pairing (the native app keeps it in the system's secure store). */
export interface Credentials {
  readonly device: string;
  /** Device key, base64url. */
  readonly key: string;
  /** The desktop's name. */
  readonly host: string;
  /** The way through the relay while the desktop allows remote access (`relay` op). */
  readonly grant?: Grant;
}

const STORE_KEY = "gitoodo.mobile.v1";

export function loadCredentials(): Credentials | null {
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (raw === null) return null;
    const value = JSON.parse(raw) as Partial<Credentials>;
    if (
      typeof value.device !== "string" ||
      typeof value.key !== "string" ||
      typeof value.host !== "string"
    ) {
      return null;
    }
    const grant = grantOf(value.grant, Math.floor(Date.now() / 1000));
    return {
      device: value.device,
      key: value.key,
      host: value.host,
      ...(grant === null ? {} : { grant }),
    };
  } catch {
    return null;
  }
}

function saveCredentials(credentials: Credentials): void {
  try {
    localStorage.setItem(STORE_KEY, JSON.stringify(credentials));
  } catch {
    // Private mode: the pairing holds for this visit only.
  }
}

export function forgetCredentials(): void {
  try {
    localStorage.removeItem(STORE_KEY);
  } catch {
    // Nothing stored.
  }
}

/** A failed POST that did not answer: `sent` when the desktop may have seen the call. */
class Unanswered extends Error {
  constructor(readonly sent: boolean) {
    super("unanswered");
  }
}

/** The desktop's refusal in a non-2xx reply, or `null` when no desktop wrote it. */
function refusalIn(payload: unknown): MobileError | null {
  const error = (payload as { error?: unknown } | null)?.error;
  if (typeof error !== "string") return null;
  // A version refusal names the desktop's range (docs/mobile.md, "Compatibility").
  const protocol = protocolOf(payload);
  return new MobileError(error, protocol === null ? undefined : { protocol });
}

async function send(url: string, body: unknown, headers: Record<string, string> = {}) {
  let response: Response;
  try {
    response = await fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...headers },
      body: JSON.stringify(body),
      cache: "no-store",
    });
  } catch {
    throw new Unanswered(true);
  }
  let payload: unknown;
  try {
    payload = await response.json();
  } catch {
    payload = null;
  }
  return { response, payload };
}

async function post(path: string, body: unknown): Promise<unknown> {
  let reply: Awaited<ReturnType<typeof send>>;
  try {
    reply = await send(path, body);
  } catch {
    throw new MobileError("network");
  }
  if (!reply.response.ok) throw refusalIn(reply.payload) ?? new MobileError("network");
  return reply.payload;
}

/**
 * Whether the desktop's address answers within {@link LOCAL_WAIT_MS}, before the call goes out
 * there: a call already sent must not go out a second time through the relay. Any HTTP answer
 * counts (the desktop refuses `GET` with 405).
 */
async function reachable(path: string, wait: number): Promise<boolean> {
  const abort = new AbortController();
  const timer = setTimeout(() => {
    abort.abort();
  }, wait);
  try {
    await fetch(path, { method: "GET", cache: "no-store", signal: abort.signal });
    return true;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

/** One sealed call to the local address. */
async function postLocal(body: unknown, probe: boolean): Promise<unknown> {
  if (probe && !(await reachable("/api/call", LOCAL_WAIT_MS))) throw new Unanswered(false);
  const { response, payload } = await send("/api/call", body);
  if (response.ok) return payload;
  // Not the desktop's access: another device has this address in the network now.
  throw refusalIn(payload) ?? new Unanswered(false);
}

/**
 * One sealed call through the relay. Its own refusals (`forbidden`, `unavailable`, …) mean the
 * desktop never saw the call; only `timeout` (504) leaves that open.
 */
async function postRelay(key: Uint8Array, grant: Grant, body: unknown): Promise<unknown> {
  let credential: string;
  try {
    credential = bearer(key, grant);
  } catch {
    throw new Unanswered(false);
  }
  const { response, payload } = await send(callUrl(grant), body, {
    Authorization: `Bearer ${credential}`,
  });
  if (response.ok) return payload;
  throw new Unanswered(response.status === 504);
}

function sealedOf(payload: unknown): string {
  const sealed = (payload as { c?: unknown } | null)?.c;
  if (typeof sealed !== "string") throw new MobileError("malformed");
  return sealed;
}

/** Pairs with the scanned offer and keeps the device key. */
export async function pair(offer: Offer, name: string, now = Date.now()): Promise<Credentials> {
  const spoken = negotiate(offer.v, offer.m);
  if (typeof spoken === "string") throw new MobileError(spoken);
  if (offer.x * 1000 <= now) throw new MobileError("expired");
  const start = startPairing(offer, name, now, spoken);
  const sealed = sealedOf(await post("/api/pair", start.body));
  const welcome = open(start.key, AAD_PAIRED, sealed);
  if (welcome === null) throw new MobileError("malformed");
  const { device, host } = JSON.parse(welcome) as { device?: unknown; host?: unknown };
  if (typeof device !== "string" || typeof host !== "string") throw new MobileError("malformed");
  const credentials = { device, key: encode(start.key), host };
  start.key.fill(0);
  saveCredentials(credentials);
  return credentials;
}

/** Where the page's calls went: the way that answered last and when the local one failed. */
interface Way {
  last: Route;
  localFailedAt: number | null;
}

/**
 * Sends one sealed call the ways {@link order} names, the next one only while the call has not
 * reached the desktop, and remembers the way that worked (`send` in
 * crates/mobile-protocol/src/client.rs).
 */
async function sendCall(
  key: Uint8Array,
  grant: Grant | undefined,
  way: Way,
  body: unknown,
  now: number,
): Promise<unknown> {
  const relay = grant !== undefined && usable(grant, Math.floor(now / 1000)) ? grant : null;
  const since = way.localFailedAt === null ? null : now - way.localFailedAt;
  for (const route of order(relay !== null, way.last, since)) {
    try {
      const payload =
        route === "local"
          ? await postLocal(body, relay !== null)
          : relay !== null
            ? await postRelay(key, relay, body)
            : null;
      way.last = route;
      if (route === "local") way.localFailedAt = null;
      return payload;
    } catch (err) {
      if (!(err instanceof Unanswered)) throw err;
      if (err.sent) {
        // A browser does not tell a refused connection from a lost answer, so a relay that did
        // not answer gives the local address the first try again.
        if (route === "relay") way.last = "local";
        throw new MobileError("network");
      }
      if (route === "local") way.localFailedAt = Date.now();
    }
  }
  throw new MobileError("network");
}

/** The page's session: one encrypted call per op; the reply must name this call's id. */
export function webSession(credentials: Credentials): Session {
  let current = credentials;
  const way: Way = { last: "local", localFailedAt: null };
  const call = async <T>(op: Op): Promise<T> => {
    const credentials = current;
    const key = decode(credentials.key);
    const id = encode(randomBytes(16));
    const sealed = seal(
      key,
      aadCall(credentials.device),
      JSON.stringify({ ...op, id, ts: Date.now() }),
    );
    // The page comes from this desktop, so it speaks its version; one still open from before an
    // update is older and served all the same (docs/mobile.md, "Compatibility").
    const body = { v: VERSION, m: MIN_PEER, d: credentials.device, c: sealed };
    const payload = await sendCall(key, credentials.grant, way, body, Date.now());
    const plain = open(key, aadReply(credentials.device), sealedOf(payload));
    if (plain === null) throw new MobileError("unpaired");
    const reply = JSON.parse(plain) as {
      re?: unknown;
      ok?: unknown;
      data?: unknown;
      error?: unknown;
    };
    if (reply.re !== id) throw new MobileError("malformed");
    if (reply.ok !== true) {
      throw new MobileError(
        typeof reply.error === "string" ? reply.error : "malformed",
        reply.data,
      );
    }
    if (op.op === "sync") void followSync(reply.data);
    return reply.data as T;
  };
  /**
   * Follows a `sync` reply's capabilities with the relay grant: fetches one when the desktop
   * offers remote access and none is kept or it runs out soon, forgets it when remote access is
   * off. A failed fetch keeps what there is; the next sync tries again.
   */
  const followSync = async (data: unknown): Promise<void> => {
    const now = Math.floor(Date.now() / 1000);
    const caps = (data as { caps?: unknown } | null)?.caps;
    const step = afterSync(current.grant ?? null, caps, now);
    if (step === "keep") return;
    let grant: Grant | null = null;
    if (step === "fetch") {
      try {
        grant = grantOf(await call({ op: "relay" }), now);
      } catch {
        return;
      }
      if (grant === null) return;
    }
    const { device, key, host } = current;
    current = grant === null ? { device, key, host } : { device, key, host, grant };
    // Forgotten in the meantime: nothing to keep.
    if (loadCredentials()?.device === current.device) saveCredentials(current);
  };
  return { host: credentials.host, call, route: () => Promise.resolve(way.last) };
}
