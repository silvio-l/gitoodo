// The background services' real process state (#737) while the status page is open: running,
// restarting, stopped, off until the next start. Only read (#885): starting and stopping lives in
// the emergency stop and the tray, not on the status page.

import { useEffect, useRef, useState } from "react";
import { serviceProcesses, type ServiceProcess } from "../../core/api";

/** How often the open status page asks the service manager again. */
const POLL_MS = 5000;

/** One word per service state, to notice a change between two polls. */
function signature(list: readonly ServiceProcess[]): string {
  return list.map((p) => `${p.service}:${p.state}`).join(",");
}

/**
 * `null` until the first answer; empty in store builds. `onChanged`: a service started or stopped
 * (from the tray or on its own), so the parts ask again instead of showing the old state.
 * `enabled`: asks only while on (the phone's status page reads them only while a phone is paired).
 */
export function useServices(
  onChanged: () => void,
  enabled = true,
): readonly ServiceProcess[] | null {
  const changed = useRef(onChanged);
  useEffect(() => {
    changed.current = onChanged;
  }, [onChanged]);
  const seen = useRef<string | null>(null);
  const [services, setServices] = useState<readonly ServiceProcess[] | null>(null);

  useEffect(() => {
    if (!enabled) return undefined;
    let live = true;
    const load = () => {
      serviceProcesses().then(
        (list) => {
          if (!live) return;
          const now = signature(list);
          if (seen.current !== null && seen.current !== now) changed.current();
          seen.current = now;
          setServices(list);
        },
        () => {
          // The last answer stays; the parts report broken services themselves.
        },
      );
    };
    load();
    const timer = window.setInterval(load, POLL_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [enabled]);

  return services;
}
