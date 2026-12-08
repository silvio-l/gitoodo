// Which way the page's calls take to the desktop (docs/mobile.md, "Choosing the path"): the local
// address first with a short wait, the relay when the desktop is not in reach. The same decisions
// as crates/mobile-protocol/src/route.rs, which the native app's client follows.

import { hmac } from "@noble/hashes/hmac.js";
import { sha256 } from "@noble/hashes/sha2.js";

import { decode, encode } from "./crypto";

/** The way a call went to the desktop. */
export type Route = "local" | "relay";

/** What the desktop's `relay` op hands the phone (`Grant` in crates/mobile-protocol/src/relay.rs). */
export interface Grant {
  readonly relay_origin: string;
  readonly cid: string;
  readonly salt: string;
  /** Unix seconds. */
  readonly expires: number;
}

/** How long the page waits for the local address when the relay is there to fall back on. */
export const LOCAL_WAIT_MS = 2000;
/** How long the page stays on the relay before it tries the local address first again. */
export const LOCAL_AGAIN_MS = 60_000;
/** A grant that runs out within this many seconds is renewed after the next `sync`. */
export const RENEW_BEFORE = 7 * 86400;

const GRANT_LABEL = new TextEncoder().encode("gitoodo-mobile-v1 relay grant");

/** Whether `grant` can carry calls at `now` (unix seconds). */
export function usable(grant: Grant, now: number): boolean {
  return now < grant.expires && validOrigin(grant.relay_origin) && grant.cid !== "";
}

const validPort = (port: string): boolean => {
  if (!/^\d+$/.test(port)) return false;
  const value = Number(port);
  return value > 0 && value <= 65535;
};

/** `https://host[:port]`, or `http://` for `localhost`, `127.0.0.1` or `[::1]`. */
export function validOrigin(origin: string): boolean {
  let secure: boolean;
  let rest: string;
  if (origin.startsWith("https://")) {
    secure = true;
    rest = origin.slice("https://".length);
  } else if (origin.startsWith("http://")) {
    secure = false;
    rest = origin.slice("http://".length);
  } else {
    return false;
  }
  if (rest === "" || /[/?#@ \\]/.test(rest)) return false;
  let host: string;
  if (rest.startsWith("[")) {
    const close = rest.indexOf("]");
    if (close < 0) return false;
    host = rest.slice(1, close);
    const port = rest.slice(close + 1);
    if (port !== "" && !(port.startsWith(":") && validPort(port.slice(1)))) return false;
  } else {
    const colon = rest.indexOf(":");
    if (colon < 0) {
      host = rest;
    } else {
      if (!validPort(rest.slice(colon + 1))) return false;
      host = rest.slice(0, colon);
    }
  }
  return host !== "" && (secure || ["localhost", "127.0.0.1", "::1"].includes(host));
}

/**
 * The ways to try, in order. Without a usable relay only the local address; right after the relay
 * carried a call it goes first for {@link LOCAL_AGAIN_MS}. `sinceLocalMs` is the time since the
 * local address last failed, `null` when it has not.
 */
export function order(relayUsable: boolean, last: Route, sinceLocalMs: number | null): Route[] {
  if (!relayUsable) return ["local"];
  const failedLately = sinceLocalMs !== null && sinceLocalMs < LOCAL_AGAIN_MS;
  return last === "relay" && failedLately ? ["relay", "local"] : ["local", "relay"];
}

/** What the page does with its grant after a `sync`. */
export type GrantStep = "keep" | "fetch" | "drop";

/** Decides {@link GrantStep} from the `sync` reply's `caps` and the grant the page keeps. */
export function afterSync(grant: Grant | null, caps: unknown, now: number): GrantStep {
  const offered = Array.isArray(caps) && caps.includes("relay");
  if (!offered) return grant === null ? "keep" : "drop";
  return grant !== null && grant.expires - now > RENEW_BEFORE ? "keep" : "fetch";
}

/** Reads the `relay` op's reply, or a stored grant; `null` for anything that is no usable grant. */
export function grantOf(data: unknown, now: number): Grant | null {
  if (typeof data !== "object" || data === null) return null;
  const { relay_origin, cid, salt, expires } = data as Partial<Record<keyof Grant, unknown>>;
  if (
    typeof relay_origin !== "string" ||
    typeof cid !== "string" ||
    typeof salt !== "string" ||
    typeof expires !== "number" ||
    !Number.isSafeInteger(expires)
  ) {
    return null;
  }
  const grant = { relay_origin, cid, salt, expires };
  return usable(grant, now) ? grant : null;
}

/** The relay's address for calls with `grant`. */
export function callUrl(grant: Grant): string {
  return `${grant.relay_origin}/v1/call/${grant.cid}`;
}

/** The credential the relay checks (`Grant::bearer` in crates/mobile-protocol/src/relay.rs). */
export function bearer(key: Uint8Array, grant: Grant): string {
  const cid = decode(grant.cid);
  const salt = decode(grant.salt);
  if (cid.length !== 32 || salt.length !== 16) throw new Error("malformed grant");
  const message = new Uint8Array(GRANT_LABEL.length + cid.length + salt.length);
  message.set(GRANT_LABEL, 0);
  message.set(cid, GRANT_LABEL.length);
  message.set(salt, GRANT_LABEL.length + cid.length);
  return encode(hmac(sha256, key, message));
}
