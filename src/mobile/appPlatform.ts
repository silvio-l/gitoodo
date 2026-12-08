// The native app's platform (#1894, src-mobile): the camera scans the pairing code, and the Rust
// side (crates/mobile-protocol) pairs, keeps the device key in the iOS keychain or the Android
// Keystore and seals every call. The page never sees the key; it calls five Tauri commands.

import { MobileError, type Op, type Session } from "./client";
import type { Route } from "./route";
import type { Feel, NotifyPermission, OpenTarget, Platform, ScanResult } from "./platform";

/** What the app reaches in its shell: its commands and the barcode scanner plugin. */
export interface Bridge {
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** The camera permission: `granted`, `denied`, `prompt` or `prompt-with-rationale`. */
  cameraPermission(): Promise<string>;
  requestCamera(): Promise<string>;
  /** Shows the camera behind the transparent page and resolves with the first QR code read. */
  scanQr(): Promise<string>;
  cancelScan(): Promise<void>;
  openSettings(): Promise<void>;
  /** The notification permission: `granted`, `denied` or `prompt`. */
  notifyPermission(): Promise<string>;
  requestNotify(): Promise<string>;
  /** Subscribes to an app event (Tauri's `listen`); resolves the unsubscribe. */
  listen(event: string, handler: (payload: unknown) => void): Promise<() => void>;
  feel(feel: Feel): Promise<void>;
  version(): Promise<string>;
  openUrl(url: string): Promise<void>;
  /** iOS or iPadOS (Tauri's `platform()`), where the app is suspended in the background. */
  readonly apple: boolean;
}

/** The `open-item` event's payload as `Target` in src-mobile/src/watch.rs sends it. */
function isTarget(value: unknown): value is OpenTarget {
  if (typeof value !== "object" || value === null) return false;
  const target = value as {
    readonly account?: unknown;
    readonly repo?: unknown;
    readonly number?: unknown;
  };
  return (
    typeof target.account === "string" &&
    typeof target.repo === "string" &&
    typeof target.number === "number"
  );
}

const notifyState = (state: string): NotifyPermission =>
  state === "granted" ? "granted" : state === "denied" ? "denied" : "prompt";

/** The paired desktop as the app's `paired`/`pair` commands report it (never the key). */
interface Desktop {
  readonly host: string;
}

/** A refusal of a command (`Refusal` in crates/mobile-protocol/src/phone.rs) as a `MobileError`. */
export function refusalOf(err: unknown): MobileError {
  if (err instanceof MobileError) return err;
  if (typeof err === "object" && err !== null) {
    const { category, data } = err as { category?: unknown; data?: unknown };
    if (typeof category === "string") return new MobileError(category, data);
  }
  return new MobileError("malformed");
}

async function command<T>(bridge: Bridge, name: string, args?: Record<string, unknown>) {
  try {
    return await bridge.invoke<T>(name, args);
  } catch (err) {
    throw refusalOf(err);
  }
}

function session(bridge: Bridge, desktop: Desktop): Session {
  return {
    host: desktop.host,
    call: <T>(op: Op) =>
      command<T>(bridge, "call", { op: op.op, args: "args" in op ? op.args : undefined }),
    // An app from before the command shows no hint.
    route: () =>
      command<Route>(bridge, "route").then(
        (route) => (route === "relay" ? "relay" : "local"),
        () => "local" as const,
      ),
  };
}

const granted = (state: string) => state === "granted";
const undecided = (state: string) => state === "prompt" || state === "prompt-with-rationale";

/** How often the permission is read again while the system asks. */
const PERMISSION_POLL_MS = 400;

/**
 * Asks for the camera. On iOS the scanner's request does not always answer after the system's
 * question (seen in the simulator), so the permission is also read again until it is decided.
 */
function askForCamera(bridge: Bridge): Promise<string> {
  const asking = { on: true };
  const decided = (async () => {
    while (asking.on) {
      await new Promise((done) => setTimeout(done, PERMISSION_POLL_MS));
      const state = await bridge.cameraPermission();
      if (!undecided(state)) return state;
    }
    return "prompt";
  })();
  return Promise.race([bridge.requestCamera(), decided]).finally(() => {
    asking.on = false;
  });
}

export function appPlatform(bridge: Bridge): Platform {
  return {
    kind: "app",
    notifications: {
      apple: bridge.apple,
      async permission() {
        try {
          return notifyState(await bridge.notifyPermission());
        } catch {
          return "denied";
        }
      },
      async request() {
        try {
          return notifyState(await bridge.requestNotify());
        } catch {
          return "denied";
        }
      },
      async switch(texts) {
        await command(bridge, "watch_switch", { texts });
      },
      async visible(visible) {
        await command(bridge, "watch_visible", { visible });
      },
      takeOpen: () => command<OpenTarget | null>(bridge, "take_open"),
      onOpen: (open) =>
        bridge.listen("open-item", (payload) => {
          if (isTarget(payload)) open(payload);
        }),
    },
    version: () => bridge.version().catch(() => null),
    openLink(url) {
      bridge.openUrl(url).catch(() => undefined);
    },
    feel(feel) {
      // Feedback never stands in the way: a phone without haptics just stays still.
      bridge.feel(feel).catch(() => undefined);
    },
    arrived() {
      // Played natively (src-mobile/src/notify.rs, `arrived`), which knows the ring mode.
      bridge.invoke("arrived").catch(() => undefined);
    },
    async restore() {
      const desktop = await command<Desktop | null>(bridge, "paired");
      return desktop === null ? null : session(bridge, desktop);
    },
    async pair(code, name) {
      return session(bridge, await command<Desktop>(bridge, "pair", { link: code.trim(), name }));
    },
    async forget() {
      await command(bridge, "forget");
    },
    async scan(onCamera): Promise<ScanResult> {
      try {
        let state = await bridge.cameraPermission();
        if (undecided(state)) state = await askForCamera(bridge);
        if (!granted(state)) return { kind: "denied" };
      } catch {
        return { kind: "unavailable" };
      }
      onCamera();
      try {
        return { kind: "code", text: await bridge.scanQr() };
      } catch (err) {
        const reason = String(err);
        if (reason.includes("cancelled")) return { kind: "cancelled" };
        if (reason.includes("denied")) return { kind: "denied" };
        return { kind: "unavailable" };
      }
    },
    cancelScan: () => bridge.cancelScan(),
    openSettings: () => bridge.openSettings(),
    badge(count, texts) {
      // The badge uses permission already granted through the notifications controls.
      void bridge
        .invoke("app_badge", { count: Math.max(0, Math.round(count)), texts })
        .catch(() => undefined);
    },
  };
}

/** The bridge of the running app, loaded only there so the page in a browser stays small. */
export async function tauriBridge(): Promise<Bridge> {
  const [{ invoke }, scanner, notification, haptics, { listen }, { getVersion }] =
    await Promise.all([
      import("@tauri-apps/api/core"),
      import("@tauri-apps/plugin-barcode-scanner"),
      import("@tauri-apps/plugin-notification"),
      import("@tauri-apps/plugin-haptics"),
      import("@tauri-apps/api/event"),
      import("@tauri-apps/api/app"),
    ]);
  return {
    apple: /iPhone|iPad|iPod|Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 0,
    async notifyPermission() {
      return (await notification.isPermissionGranted()) ? "granted" : "prompt";
    },
    requestNotify: () => notification.requestPermission(),
    version: getVersion,
    async openUrl(url) {
      await invoke("plugin:opener|open_url", { url });
    },
    async listen(event, handler) {
      return listen<unknown>(event, (e) => {
        handler(e.payload);
      });
    },
    async feel(feel) {
      if (feel === "tap") await haptics.selectionFeedback();
      else await haptics.notificationFeedback(feel);
    },
    invoke: (name, args) => invoke(name, args),
    cameraPermission: () => scanner.checkPermissions(),
    requestCamera: () => scanner.requestPermissions(),
    async scanQr() {
      const scanned = await scanner.scan({ windowed: true, formats: [scanner.Format.QRCode] });
      return scanned.content;
    },
    cancelScan: () => scanner.cancel(),
    openSettings: () => scanner.openAppSettings(),
  };
}
