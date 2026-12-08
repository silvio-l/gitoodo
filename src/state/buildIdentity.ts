import { useEffect, useState } from "react";
import { getBuildIdentity } from "../core/api";
import type { BuildIdentity } from "../core/types";

// The build never changes while the app runs: one request, shared by settings and status bar.
let pending: Promise<BuildIdentity> | null = null;

/** `null` while loading; `"failed"` when the command is unavailable. */
export function useBuildIdentity(): BuildIdentity | "failed" | null {
  const [info, setInfo] = useState<BuildIdentity | "failed" | null>(null);
  useEffect(() => {
    let active = true;
    pending ??= getBuildIdentity();
    pending.then(
      (value) => {
        if (active) setInfo(value);
      },
      () => {
        pending = null;
        if (active) setInfo("failed");
      },
    );
    return () => {
      active = false;
    };
  }, []);
  return info;
}
