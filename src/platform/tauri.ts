// Tauri adapter: the only place that imports `@tauri-apps/*` (enforced by ESLint).

import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { CommandArgs, Platform } from "./platform";

/** True inside the Tauri webview, where the core injects its IPC bridge. */
export function insideTauri(): boolean {
  return "__TAURI_INTERNALS__" in globalThis;
}

export const tauriPlatform: Platform = {
  name: "tauri",
  invoke<T>(command: string, args?: CommandArgs): Promise<T> {
    return args === undefined ? invoke<T>(command) : invoke<T>(command, args);
  },
  invokeStream<T, M>(
    command: string,
    args: CommandArgs,
    channelArg: string,
    onMessage: (message: M) => void,
  ): Promise<T> {
    const channel = new Channel<M>();
    channel.onmessage = onMessage;
    return invoke<T>(command, { ...args, [channelArg]: channel });
  },
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
    return listen<T>(event, (e) => {
      handler(e.payload);
    });
  },
};
