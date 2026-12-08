// Phone access (#1687): the settings pair, list and unpair phones. The server, the keys and the
// encryption stay in Rust (crates/core/src/mobile, src-tauri/src/mobile.rs); this only calls it.

import { invoke, listen } from "../platform/platform";

/** `DeviceView` in src-tauri/src/mobile.rs; the push token and grant stay in Rust (#1897). */
export interface PairedDevice {
  readonly id: string;
  readonly name: string;
  /** Unix seconds. */
  readonly paired_at: number;
  /** Unix seconds; 0 = never. */
  readonly last_seen: number;
  /** Push service the phone's app registered with; `null` = no push (the web page). */
  readonly push: "apns" | "fcm" | null;
  readonly push_enabled: boolean;
  /** The push carries the question, sealed for the phone; off = content-free. */
  readonly push_preview: boolean;
}

/** `PairingView` in src-tauri/src/mobile.rs. */
interface PairingView {
  readonly url: string;
  /** SVG of the QR code. */
  readonly qr: string;
  /** Unix seconds. */
  readonly expires_at: number;
}

/** `RemoteView` in src-tauri/src/mobile.rs: access on the go through the relay (#2127). */
export interface RemoteView {
  /** The switch; on unless switched off. It acts only while a phone is paired. */
  readonly enabled: boolean;
  /** The relay the settings name; `null` = `default_relay`. */
  readonly relay: string | null;
  readonly default_relay: string;
  /** `LinkState` in crates/core/src/mobile/link.rs. */
  readonly state: "off" | "connecting" | "connected" | "offline";
}

/** `MobileStatus` in src-tauri/src/mobile.rs. */
export interface MobileStatus {
  readonly running: boolean;
  readonly port: number | null;
  readonly urls: readonly string[];
  readonly devices: readonly PairedDevice[];
  readonly pairing: PairingView | null;
  /** The push relay the settings name; `null` = `default_relay`. */
  readonly push_relay: string | null;
  readonly default_relay: string;
  readonly remote: RemoteView;
}

export function getMobileStatus(): Promise<MobileStatus> {
  return invoke<MobileStatus>("get_mobile_status");
}

export function startMobilePairing(): Promise<MobileStatus> {
  return invoke<MobileStatus>("start_mobile_pairing");
}

export function cancelMobilePairing(): Promise<MobileStatus> {
  return invoke<MobileStatus>("cancel_mobile_pairing");
}

export function removeMobileDevice(id: string): Promise<MobileStatus> {
  return invoke<MobileStatus>("remove_mobile_device", { id });
}

export function setMobilePush(
  id: string,
  enabled: boolean,
  preview: boolean,
): Promise<MobileStatus> {
  return invoke<MobileStatus>("set_mobile_push", { id, enabled, preview });
}

/** `null` or empty = the GbR's relay. */
export function setMobilePushRelay(address: string | null): Promise<MobileStatus> {
  return invoke<MobileStatus>("set_mobile_push_relay", { address });
}

/** Access on the go on or off, and its relay; `null` or empty = the Gitoodo relay (#2127). */
export function setMobileRemote(enabled: boolean, relay: string | null): Promise<MobileStatus> {
  return invoke<MobileStatus>("set_mobile_remote", { enabled, relay });
}

/** A phone paired, a pairing ended or the access started or stopped. */
export function onMobileChanged(handler: () => void): Promise<() => void> {
  return listen<null>("mobile-changed", () => {
    handler();
  });
}

/**
 * The status page in short for the paired phones (#2115), `DesktopStatus` in
 * crates/core/src/mobile/status.rs; the app keeps the last one and answers the phone's `status`.
 */
export function setMobileStatus(status: unknown): Promise<void> {
  return invoke<undefined>("set_mobile_status", { status }).then(() => undefined);
}

/** A phone opened or refreshed its status page: read the status again. */
export function onMobileStatusWanted(handler: () => void): Promise<() => void> {
  return listen<null>("mobile-status-wanted", () => {
    handler();
  });
}
