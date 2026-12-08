// The empty state wherever running workers are listed (overview, board, #337 first run): instead
// of a bare "no worker runs", how many workers are ready on this machine. A beginner right after
// the setup sees the machine as a worker with its capacity, not an empty list.

import { useEffect, useState } from "react";
import { hostsList } from "../../core/hostsApi";
import type { DispatcherStatusReply } from "../../core/types";
import { t, tp } from "../../i18n";
import { useDispatcherStatus } from "./useDispatcherStatus";

/** Free worker slots on `host`; `null` keeps the plain sentence (no dispatcher, no name). */
export function idleWorkers(
  reply: DispatcherStatusReply | null,
  host: string | null,
): { readonly free: number; readonly host: string } | null {
  const status = reply?.state === "running" ? reply.status : null;
  if (status === null || host === null || host.trim() === "") return null;
  const max = Math.max(status.max_workers, 1);
  return { free: Math.max(max - status.workers, 0), host };
}

/** The text for an empty list of running workers. */
export function useIdleWorkersText(): string {
  const { reply } = useDispatcherStatus();
  const [host, setHost] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    hostsList().then(
      (hosts) => {
        if (live && hosts.supported) setHost(hosts.local.name);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const idle = idleWorkers(reply, host);
  return idle === null
    ? t("board.nowWorkersNone")
    : tp("board.nowWorkersIdle", idle.free, { host: idle.host });
}
