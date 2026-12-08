// The app mode and, in orchestrator mode, the dispatcher status, polled for the status bar and
// the overview dashboard (#307, #736).

import { useCallback, useEffect, useState } from "react";
import { dispatcherStatus, getSettings } from "../../core/api";
import type { DispatcherStatusReply } from "../../core/types";

/** The dispatcher counts usage every few seconds; the bar does not need to be faster. */
const POLL_MS = 15_000;

/**
 * The last mode and reply any view read in this window (#1659): a page opened again shows them at
 * once instead of empty tiles, and its first poll replaces them. Memory only: the next start asks
 * anew, and the reply (machine names, limits) is never stored.
 */
let lastOrchestrator: boolean | null = null;
let lastReply: DispatcherStatusReply | null = null;

/**
 * Polls the app mode and, in orchestrator mode, the dispatcher's status. Stops only where the
 * platform has no dispatcher socket; the mode is re-read on every round, so a switch in the
 * settings shows up without a restart. `orchestrator` is `null` until the mode was read.
 * `update` takes a fresher reply at once (the answer to "Resume now"). `everyMs` polls faster
 * for a while, e.g. while a removal frees space the page shows.
 */
export function useDispatcherStatus(everyMs: number = POLL_MS): {
  orchestrator: boolean | null;
  reply: DispatcherStatusReply | null;
  update: (reply: DispatcherStatusReply) => void;
} {
  const [orchestrator, setOrchestrator] = useState<boolean | null>(lastOrchestrator);
  const [reply, setReplyState] = useState<DispatcherStatusReply | null>(() =>
    lastOrchestrator === true ? lastReply : null,
  );
  const setReply = useCallback((next: DispatcherStatusReply) => {
    lastReply = next;
    setReplyState(next);
  }, []);
  useEffect(() => {
    let live = true;
    // A function, so the checks after each await are not narrowed away.
    const alive = () => live;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const next = () => {
      if (alive()) timer = setTimeout(poll, everyMs);
    };
    const round = async (): Promise<boolean> => {
      const on = (await getSettings()).app_mode === "orchestrator";
      if (!alive()) return false;
      lastOrchestrator = on;
      setOrchestrator(on);
      if (!on) return true;
      const answer = await dispatcherStatus();
      if (!alive()) return false;
      setReply(answer);
      return answer.state !== "unsupported";
    };
    const poll = () => {
      round()
        .then((again) => {
          if (again) next();
        })
        .catch(next);
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [everyMs, setReply]);
  return { orchestrator, reply, update: setReply };
}
