// The platform layer (#1894): the page in a browser and the native app reach the desktop through
// the same `Platform`; the app's goes through its Tauri commands and the barcode scanner.
import { afterEach, describe, expect, it, vi } from "vitest";

import { appPlatform, refusalOf, type Bridge } from "./appPlatform";
import { MobileError, appDeviceName, closeItem, type MobileItem } from "./client";
import { encode } from "./crypto";
import { webPlatform } from "./webPlatform";

function bridge(overrides: Partial<Bridge> = {}) {
  const calls: { command: string; args: Record<string, unknown> | undefined }[] = [];
  const replies = new Map<string, unknown>();
  const failures = new Map<string, unknown>();
  const fake: Bridge = {
    invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
      calls.push({ command, args });
      // Tauri rejects with the command's error value (a `Refusal` object), not an Error.
      // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- as Tauri does
      if (failures.has(command)) return Promise.reject(failures.get(command));
      return Promise.resolve(replies.get(command) as T);
    },
    cameraPermission: () => Promise.resolve("granted"),
    requestCamera: () => Promise.resolve("granted"),
    scanQr: () => Promise.resolve("http://192.168.1.20:47823/#pair=abc"),
    cancelScan: () => Promise.resolve(),
    openSettings: () => Promise.resolve(),
    notifyPermission: () => Promise.resolve("prompt"),
    requestNotify: () => Promise.resolve("granted"),
    listen: () => Promise.resolve(() => undefined),
    feel: () => Promise.resolve(),
    version: () => Promise.resolve("0.1.0"),
    openUrl: () => Promise.resolve(),
    apple: false,
    ...overrides,
  };
  return { fake, calls, replies, failures };
}

const item = {
  account: "a",
  repo: "o/r",
  number: 7,
  kind: "issue",
} as unknown as MobileItem;

describe("platform", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("restores and pairs the app through its commands, never with the key", async () => {
    const { fake, calls, replies } = bridge();
    const platform = appPlatform(fake);
    expect(platform.kind).toBe("app");
    replies.set("paired", null);
    expect(await platform.restore()).toBeNull();
    replies.set("paired", { host: "Mac" });
    expect((await platform.restore())?.host).toBe("Mac");
    replies.set("pair", { host: "Studio" });
    const session = await platform.pair("  http://10.0.0.2:47823/#pair=x\n", "iPhone · App");
    expect(session.host).toBe("Studio");
    expect(calls.at(-1)).toEqual({
      command: "pair",
      args: { link: "http://10.0.0.2:47823/#pair=x", name: "iPhone · App" },
    });
    await platform.forget();
    expect(calls.at(-1)?.command).toBe("forget");
  });

  it("sends every op of the page through the app's call command", async () => {
    const { fake, calls, replies } = bridge();
    replies.set("paired", { host: "Mac" });
    const session = await appPlatform(fake).restore();
    if (session === null) throw new Error("paired");
    replies.set("call", {});
    await closeItem(session, item, " done ");
    expect(calls.at(-1)).toEqual({
      command: "call",
      args: {
        op: "close",
        args: { account: "a", repo: "o/r", number: 7, kind: "issue", reason: "done" },
      },
    });
  });

  it("turns the app's refusals into the page's errors", async () => {
    const { fake, failures, replies } = bridge();
    replies.set("paired", { host: "Mac" });
    const session = await appPlatform(fake).restore();
    if (session === null) throw new Error("paired");
    const by = { by: { via: "computer" } };
    failures.set("call", { category: "already_answered", data: by });
    const refused = await session.call({ op: "sync", args: { since: null } }).catch(refusalOf);
    expect(refused).toBeInstanceOf(MobileError);
    expect(refused).toMatchObject({ category: "already_answered", data: by });
    failures.set("pair", { category: "code" });
    await expect(appPlatform(fake).pair("hello", "x")).rejects.toMatchObject({ category: "code" });
    expect(refusalOf("Command call not allowed by ACL").category).toBe("malformed");
    expect(refusalOf(new MobileError("network")).category).toBe("network");
  });

  it("asks for the camera and reports how the scan ended", async () => {
    const asked = vi.fn(() => Promise.resolve("granted"));
    let platform = appPlatform(
      bridge({ cameraPermission: () => Promise.resolve("prompt"), requestCamera: asked }).fake,
    );
    const shown = vi.fn();
    expect(await platform.scan(shown)).toEqual({
      kind: "code",
      text: "http://192.168.1.20:47823/#pair=abc",
    });
    expect(asked).toHaveBeenCalledOnce();
    // The overlay comes after the permission question, never behind it.
    expect(shown).toHaveBeenCalledOnce();
    expect(asked.mock.invocationCallOrder[0]).toBeLessThan(shown.mock.invocationCallOrder[0] ?? 0);

    platform = appPlatform(bridge({ cameraPermission: () => Promise.resolve("denied") }).fake);
    expect(await platform.scan(shown)).toEqual({ kind: "denied" });
    platform = appPlatform(
      bridge({
        cameraPermission: () => Promise.resolve("prompt-with-rationale"),
        requestCamera: () => Promise.resolve("denied"),
      }).fake,
    );
    expect(await platform.scan(shown)).toEqual({ kind: "denied" });
    expect(shown).toHaveBeenCalledOnce();

    const failing = (reason: string) =>
      appPlatform(bridge({ scanQr: () => Promise.reject(new Error(reason)) }).fake).scan(vi.fn());
    expect(await failing("cancelled")).toEqual({ kind: "cancelled" });
    expect(await failing("No camera available on this device (e.g., iOS Simulator)")).toEqual({
      kind: "unavailable",
    });
    platform = appPlatform(
      bridge({ cameraPermission: () => Promise.reject(new Error("no plugin")) }).fake,
    );
    expect(await platform.scan(vi.fn())).toEqual({ kind: "unavailable" });
  });

  it("goes on when the permission request does not answer after the system's question", async () => {
    let asks = 0;
    const platform = appPlatform(
      bridge({
        // The first read is before the question, the later ones after the person allowed.
        cameraPermission: () => Promise.resolve(asks++ === 0 ? "prompt" : "granted"),
        requestCamera: () => new Promise<string>(() => undefined),
      }).fake,
    );
    expect(await platform.scan(vi.fn())).toMatchObject({ kind: "code" });
  });

  it("keeps the page's way: the address's code and the browser's storage", async () => {
    const stored = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => stored.get(k) ?? null,
      setItem: (k: string, v: string) => stored.set(k, v),
      removeItem: (k: string) => stored.delete(k),
    });
    vi.stubGlobal("location", { hash: "" });
    const platform = webPlatform();
    expect(platform.kind).toBe("web");
    expect(await platform.restore()).toBeNull();
    stored.set("gitoodo.mobile.v1", JSON.stringify({ device: "d", key: "k", host: "Mac" }));
    expect((await platform.restore())?.host).toBe("Mac");
    // A fresh code in the address wins over the kept pairing.
    vi.stubGlobal("location", { hash: "#pair=eyJ2IjozLCJrIjoiYSIsInQiOiJiIiwieCI6MX0" });
    expect(await platform.restore()).toBeNull();
    await expect(platform.pair("#nothing", "x")).rejects.toMatchObject({ category: "code" });
    expect(await platform.scan(vi.fn())).toEqual({ kind: "unavailable" });
    await platform.forget();
    expect(stored.size).toBe(0);
  });

  it("pairs the home-screen app from a pasted link for its own desktop", async () => {
    const origin = "http://desktop.local:47823";
    vi.stubGlobal("location", { origin });
    const platform = webPlatform();
    const fragment =
      "#pair=" + encode(new TextEncoder().encode(JSON.stringify({ v: 3, k: "k", t: "t", x: 1 })));
    // An expired offer reached the regular pairing checks.
    await expect(platform.pair(origin + "/" + fragment, "iPhone")).rejects.toMatchObject({
      category: "expired",
    });
    await expect(platform.pair("http://other.local/" + fragment, "iPhone")).rejects.toMatchObject({
      category: "code",
    });
  });

  it("names the app's phone by its system", () => {
    expect(
      appDeviceName(
        "Mozilla/5.0 (iPhone; CPU iPhone OS 27_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148",
      ),
    ).toBe("iPhone · App");
    expect(
      appDeviceName(
        "Mozilla/5.0 (Linux; Android 15; sdk_gphone64_arm64; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/130.0 Mobile Safari/537.36",
      ),
    ).toBe("Android · App");
    expect(appDeviceName("")).toBe("Phone · App");
  });

  it("puts the waiting count on the app icon without asking for permission", async () => {
    const texts = {
      channel: "Count",
      channelHint: "Hint",
      title: "Questions for me",
      text: "Waiting: 3",
    };
    const requestNotify = vi.fn(() => Promise.resolve("granted"));
    const { fake, calls, failures } = bridge({ requestNotify });
    const platform = appPlatform(fake);
    platform.badge(3, texts);
    expect(calls).toEqual([{ command: "app_badge", args: { count: 3, texts } }]);
    expect(requestNotify).not.toHaveBeenCalled();
    failures.set("app_badge", { category: "unsupported" });
    platform.badge(-2, texts);
    expect(calls.at(-1)?.args).toEqual({ count: 0, texts });
    await Promise.resolve();
    // The page in a browser shows the count in the tab's title only.
    expect(() => {
      webPlatform().badge(4, texts);
    }).not.toThrow();
  });
});
