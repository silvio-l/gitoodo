import { afterEach, describe, expect, it, vi } from "vitest";

import type { Op } from "./client";
import { webSession } from "./webClient";
import { aadCall, aadReply, encode, open, seal } from "./crypto";
import {
  afterSync,
  bearer,
  callUrl,
  grantOf,
  LOCAL_AGAIN_MS,
  order,
  RENEW_BEFORE,
  usable,
  validOrigin,
  type Grant,
} from "./route";

const bytes = (from: number, length: number): Uint8Array =>
  Uint8Array.from({ length }, (_, index) => from + index);

const NOW = 1_800_000_000;
const grant: Grant = {
  relay_origin: "https://relay.example.org",
  cid: encode(bytes(32, 32)),
  salt: encode(bytes(0, 16)),
  expires: NOW + 30 * 86400,
};

describe("choosing the way", () => {
  it("tries the local address first and the relay only when there is one", () => {
    expect(order(false, "relay", 10)).toEqual(["local"]);
    expect(order(true, "local", null)).toEqual(["local", "relay"]);
    expect(order(true, "relay", 10)).toEqual(["relay", "local"]);
    // After a while on the relay the local address gets the first try again.
    expect(order(true, "relay", LOCAL_AGAIN_MS)).toEqual(["local", "relay"]);
    expect(order(true, "relay", null)).toEqual(["local", "relay"]);
  });

  it("follows the desktop's capabilities with the grant", () => {
    expect(afterSync(null, ["relay"], NOW)).toBe("fetch");
    expect(afterSync(grant, ["relay"], NOW)).toBe("keep");
    expect(afterSync({ ...grant, expires: NOW + RENEW_BEFORE }, ["relay"], NOW)).toBe("fetch");
    expect(afterSync(grant, ["repos"], NOW)).toBe("drop");
    expect(afterSync(grant, undefined, NOW)).toBe("drop");
    expect(afterSync(null, [], NOW)).toBe("keep");
  });

  it("takes only usable grants", () => {
    expect(grantOf(grant, NOW)).toEqual(grant);
    expect(grantOf({ ...grant, expires: NOW }, NOW)).toBeNull();
    expect(grantOf({ ...grant, expires: 1.5 }, 0)).toBeNull();
    expect(grantOf({ ...grant, cid: 7 }, NOW)).toBeNull();
    expect(grantOf({ ...grant, relay_origin: "http://relay.example.org" }, NOW)).toBeNull();
    expect(grantOf(null, NOW)).toBeNull();
    expect(usable({ ...grant, cid: "" }, NOW)).toBe(false);
    expect(callUrl(grant)).toBe(`https://relay.example.org/v1/call/${grant.cid}`);
  });

  it("accepts the relay origins the native app accepts", () => {
    for (const origin of [
      "https://relay.example.org",
      "https://relay.example.org:8443",
      "https://[2001:db8::1]:443",
      "http://localhost:8080",
      "http://127.0.0.1",
      "http://[::1]:9000",
    ]) {
      expect(validOrigin(origin), origin).toBe(true);
    }
    for (const origin of [
      "http://relay.example.org",
      "https://relay.example.org/",
      "https://relay.example.org:0",
      "https://relay.example.org:99999",
      "https://user@relay.example.org",
      "https://[::1",
      "https://",
      "ftp://relay.example.org",
    ]) {
      expect(validOrigin(origin), origin).toBe(false);
    }
  });

  it("derives the bearer like the desktop (crates/mobile-protocol/src/relay.rs)", () => {
    const expected = Uint8Array.from([
      0xcc, 0xed, 0x93, 0x90, 0x16, 0x86, 0xeb, 0x77, 0x21, 0x97, 0xa9, 0x97, 0x6b, 0x84, 0x9c,
      0xbd, 0xbf, 0x95, 0x6e, 0xfd, 0x96, 0x9d, 0x81, 0xe1, 0xa5, 0x41, 0x00, 0x34, 0xd2, 0x07,
      0xee, 0xa3,
    ]);
    expect(bearer(bytes(0, 32), grant)).toBe(encode(expected));
    expect(() => bearer(bytes(0, 32), { ...grant, salt: encode(bytes(0, 8)) })).toThrow();
  });
});

const KEY = bytes(100, 32);
const DEVICE = "phone-1";

/** Where the fake network sends each request, and what it answers. */
interface Net {
  local: "up" | "down";
  relay: "up" | "down" | 504;
  readonly seen: string[];
  readonly caps: string[];
}

/** The desktop behind both ways: opens the call and seals its reply. */
function desktop(body: string, net: Net): Response {
  const { c } = JSON.parse(body) as { c: string };
  const plain = open(KEY, aadCall(DEVICE), c);
  if (plain === null) return new Response(null, { status: 400 });
  const op = JSON.parse(plain) as { id: string; op: string };
  const now = Math.floor(Date.now() / 1000);
  const data =
    op.op === "relay"
      ? { ...grant, expires: now + 30 * 86400 }
      : op.op === "sync"
        ? { version: "1", caps: net.caps }
        : null;
  const reply = JSON.stringify({ re: op.id, ok: true, data });
  return new Response(JSON.stringify({ c: seal(KEY, aadReply(DEVICE), reply) }), { status: 200 });
}

function network(net: Net) {
  return (url: string, init: RequestInit = {}): Promise<Response> => {
    const method = init.method ?? "GET";
    net.seen.push(`${method} ${url.startsWith("/") ? "local" : "relay"}`);
    if (url.startsWith("/")) {
      if (net.local === "down") return Promise.reject(new TypeError("unreachable"));
      if (method === "GET") return Promise.resolve(new Response(null, { status: 405 }));
      return Promise.resolve(desktop(init.body as string, net));
    }
    const headers = new Headers(init.headers);
    expect(url).toBe(callUrl(grant));
    expect(headers.get("Authorization")).toBe(`Bearer ${bearer(KEY, grant)}`);
    if (net.relay === "down") return Promise.reject(new TypeError("unreachable"));
    if (net.relay === 504) return Promise.resolve(new Response(null, { status: 504 }));
    return Promise.resolve(desktop(init.body as string, net));
  };
}

function setup(net: Partial<Net>, withGrant: boolean) {
  const state: Net = { local: "up", relay: "up", seen: [], caps: ["relay"], ...net };
  vi.stubGlobal("fetch", vi.fn(network(state)));
  const now = Math.floor(Date.now() / 1000);
  const session = webSession({
    device: DEVICE,
    key: encode(KEY),
    host: "Desk",
    ...(withGrant ? { grant: { ...grant, expires: now + 30 * 86400 } } : {}),
  });
  return { state, session };
}

const repos: Op = { op: "repos" };

describe("the page's way to the desktop", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("calls the local address without a probe while there is no relay", async () => {
    const { state, session } = setup({}, false);
    await session.call(repos);
    expect(state.seen).toEqual(["POST local"]);
    expect(await session.route()).toBe("local");
  });

  it("probes the local address and falls back on the relay when it is out of reach", async () => {
    const { state, session } = setup({ local: "down" }, true);
    await session.call(repos);
    expect(state.seen).toEqual(["GET local", "POST relay"]);
    expect(await session.route()).toBe("relay");
    // Right after, the relay goes first.
    state.seen.length = 0;
    await session.call(repos);
    expect(state.seen).toEqual(["POST relay"]);
  });

  it("goes back to the local address once the relay fails and the desktop is near again", async () => {
    const { state, session } = setup({ local: "down" }, true);
    await session.call(repos);
    state.local = "up";
    state.relay = "down";
    await expect(session.call(repos)).rejects.toMatchObject({ category: "network" });
    state.seen.length = 0;
    await session.call(repos);
    expect(state.seen).toEqual(["GET local", "POST local"]);
    expect(await session.route()).toBe("local");
  });

  it("never sends a call a second time after the relay timed out", async () => {
    const { state, session } = setup({ local: "down", relay: 504 }, true);
    await expect(session.call(repos)).rejects.toMatchObject({ category: "network" });
    expect(state.seen).toEqual(["GET local", "POST relay"]);
  });

  it("fetches the relay way after a sync that offers it", async () => {
    const { state, session } = setup({}, false);
    await session.call({ op: "sync", args: { since: null } });
    await vi.waitFor(() => {
      expect(state.seen).toHaveLength(2);
    });
    // The grant is kept once the relay op's reply is read.
    await new Promise((done) => setTimeout(done, 0));
    state.local = "down";
    state.seen.length = 0;
    await session.call(repos);
    expect(state.seen).toEqual(["GET local", "POST relay"]);
  });

  it("forgets the relay way once the desktop stops offering it", async () => {
    const { state, session } = setup({ caps: [] }, true);
    await session.call({ op: "sync", args: { since: null } });
    await vi.waitFor(() => {
      expect(state.seen).toHaveLength(2);
    });
    state.local = "down";
    state.seen.length = 0;
    await expect(session.call(repos)).rejects.toMatchObject({ category: "network" });
    expect(state.seen).toEqual(["POST local"]);
  });
});
