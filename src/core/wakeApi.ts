// Wake-on-LAN devices (src-tauri/src/wake_devices.rs, gitoodo_core::wake_devices): the saved
// list, the network scan and waking one device now.

import { invoke } from "../platform/platform";

/** `wake_devices::Device`. */
export interface WakeDevice {
  readonly name: string;
  readonly mac: string;
  readonly address?: string | null;
  readonly on_start: boolean;
}

/** `wake_devices::Config`. */
export interface WakeConfig {
  readonly devices: readonly WakeDevice[];
}

/** `wake_devices::Found`: a device the scan found. */
export interface FoundDevice {
  readonly address: string;
  readonly mac: string;
  readonly name?: string | null;
  /** What the device says it is (UPnP name or model). */
  readonly model?: string | null;
}

export function loadWakeDevices(): Promise<WakeConfig> {
  return invoke<WakeConfig>("wake_devices");
}

/** Saves the list; resolves to the list as saved, rejects with the backend's `wake_devices::SaveError`
 * (`{ kind: "mac", index }` or `{ kind: "write", message }`). */
export function saveWakeDevices(config: WakeConfig): Promise<WakeConfig> {
  return invoke<WakeConfig>("wake_devices_save", { config });
}

/** Scans this computer's networks (a few seconds). */
export function scanWakeDevices(): Promise<readonly FoundDevice[]> {
  return invoke<readonly FoundDevice[]>("wake_devices_scan");
}

/** Sends the magic packet now; resolves to the number of networks it went out on. */
export function wakeDevice(mac: string): Promise<number> {
  return invoke<number>("wake_device", { mac });
}

/** The MAC address as the core writes it (`aa:bb:cc:dd:ee:ff`), `null` when it is none. */
export function normalizeMac(text: string): string | null {
  const trimmed = text.trim();
  const parts = /[:-]/.test(trimmed)
    ? trimmed.split(/[:-]/)
    : trimmed.length === 12
      ? (trimmed.match(/../g) ?? [])
      : [];
  if (parts.length !== 6 || !parts.every((p) => /^[0-9a-fA-F]{1,2}$/.test(p))) return null;
  const bytes = parts.map((p) => parseInt(p, 16));
  if (bytes.every((b) => b === 0) || ((bytes[0] ?? 0) & 1) === 1) return null;
  return bytes.map((b) => b.toString(16).padStart(2, "0")).join(":");
}

/** Found devices that are not on the list yet. */
export function newlyFound(
  found: readonly FoundDevice[],
  devices: readonly WakeDevice[],
): readonly FoundDevice[] {
  const saved = new Set(devices.map((d) => normalizeMac(d.mac) ?? d.mac));
  return found.filter((f) => !saved.has(normalizeMac(f.mac) ?? f.mac));
}
