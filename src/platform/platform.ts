// The one door between the UI and its host (#490). Views and `core/*` reach commands and events
// only through this interface, so the same UI runs in the tray (Tauri), the window and a plain
// browser (demo data). Network access and tokens stay in the Rust core.

import { tauriPlatform } from "./tauri";

/** Arguments of a command; the keys are the argument names of the Rust command. */
export type CommandArgs = Readonly<Record<string, unknown>>;

export interface Platform {
  readonly name: "tauri" | "browser";
  /** Runs a command; rejects with the serialized `CmdError` of the core. */
  invoke<T>(command: string, args?: CommandArgs): Promise<T>;
  /**
   * Runs a command that reports progress through a channel. `channelArg` is the argument name the
   * command receives the channel under; `onMessage` gets every message the command sends.
   */
  invokeStream<T, M>(
    command: string,
    args: CommandArgs,
    channelArg: string,
    onMessage: (message: M) => void,
  ): Promise<T>;
  /** Subscribes to a backend event; resolves to the unsubscribe function. */
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void>;
}

// The desktop adapter is the default, so the app behaves as before until `installPlatform` swaps it.
let current: Platform = tauriPlatform;

/** Installs the adapter; called once at startup (`installPlatform`) and by tests. */
export function setPlatform(platform: Platform): void {
  current = platform;
}

export function invoke<T>(command: string, args?: CommandArgs): Promise<T> {
  return current.invoke<T>(command, args);
}

export function invokeStream<T, M>(
  command: string,
  args: CommandArgs,
  channelArg: string,
  onMessage: (message: M) => void,
): Promise<T> {
  return current.invokeStream<T, M>(command, args, channelArg, onMessage);
}

export function listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  return current.listen<T>(event, handler);
}
