import type { Session } from "./client";

/** What the camera scan in the native app ended with. */
export type ScanResult =
  | { readonly kind: "code"; readonly text: string }
  | { readonly kind: "cancelled" }
  /** The camera is not allowed; the system settings can change that. */
  | { readonly kind: "denied" }
  /** No camera (a simulator) or the scanner failed: the address can be typed instead. */
  | { readonly kind: "unavailable" };

/** The words of a notification in the phone's language (`Texts` in src-mobile/src/watch.rs). */
export interface WatchTexts {
  readonly channel: string;
  readonly channel_hint: string;
  readonly question: string;
  readonly approval: string;
}

/** The item a tapped notification opens. */
export interface OpenTarget {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
}

export type NotifyPermission = "granted" | "denied" | "prompt";

/**
 * New questions as notifications (the app only, src-mobile/src/watch.rs): the app checks the
 * desktop in the background and notifies with sound; the page turns it on and says when it is
 * in the front, where the list itself shows what is new.
 */
export interface Notifications {
  /** `true` on iOS, where the system suspends the app soon after it leaves the front. */
  readonly apple: boolean;
  permission(): Promise<NotifyPermission>;
  request(): Promise<NotifyPermission>;
  /** On with the words in the phone's language, or off with `null`. */
  switch(texts: WatchTexts | null): Promise<void>;
  visible(visible: boolean): Promise<void>;
  /** The item a tapped notification asked to open since the last call, once. */
  takeOpen(): Promise<OpenTarget | null>;
  /** Calls `open` for every notification tapped while the app runs; returns the unsubscribe. */
  onOpen(open: (target: OpenTarget) => void): Promise<() => void>;
}

/** Feedback the hand feels: `success` (paired, answer sent), `warning`, `error`, `tap`. */
export type Feel = "success" | "warning" | "error" | "tap";

export interface Platform {
  readonly kind: "web" | "app";
  /** Only in the app; `null` in a browser, which offers no notifications over plain HTTP. */
  readonly notifications: Notifications | null;
  /** The app's version (`null` in a browser, where the desktop serves the page). */
  version(): Promise<string | null>;
  /** Opens an https page outside the app (privacy policy, legal notice). */
  openLink(url: string): void;
  /** Haptic feedback where the phone has it; nothing where not. */
  feel(feel: Feel): void;
  /**
   * A new question came in while the list is in the front (#2113): one short chime and a light
   * tap, as the phone's ring mode allows (silent: no chime; Android's silent mode: no tap either).
   */
  arrived(): void;
  /** The paired desktop this phone keeps, if any. */
  restore(): Promise<Session | null>;
  /**
   * Pairs with a scanned or typed code: the page takes the address's fragment (`#pair=…`), the
   * app the whole address under the QR code. Rejects with a `MobileError`.
   */
  pair(code: string, name: string): Promise<Session>;
  /** Forgets the pairing on this phone. */
  forget(): Promise<void>;
  /**
   * Scans a QR code with the camera (the app only; the page is opened from the code). `onCamera`
   * runs once the camera is allowed and about to show, after any permission question.
   */
  scan(onCamera: () => void): Promise<ScanResult>;
  /** Ends a running scan; its `scan` resolves `cancelled`. */
  cancelScan(): Promise<void>;
  /** Opens the app's system settings, where the camera can be allowed (the app only). */
  openSettings(): Promise<void>;
  /**
   * The number of waiting items on the app icon (#2092): iOS's badge, Android's quiet counter
   * notification. Nothing in a browser, which has the count in the tab's title.
   */
  badge(count: number, texts: BadgeTexts): void;
}

/** The words of Android's counter notification, in the page's language. */
interface BadgeTexts {
  readonly channel: string;
  readonly channelHint: string;
  readonly title: string;
  readonly text: string;
}
