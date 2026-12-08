// The disk warning in the status bar (#970): shown only while a low disk needs the person (not
// while the automatic clean-up copes, `diskNeedsYou`), a click opens
// Settings › Storage, where the build output goes with one button. The first time a warning
// comes (and when it gets worse) a system notification says the same; its click opens Storage.

import { useEffect, useRef } from "react";
import { notifyAttention } from "../../core/api";
import type { DiskLevel, DispatcherStatusReply, HygieneStatus } from "../../core/types";
import { useRouter } from "../../state/router";
import { diskAlert, diskBody, diskNeedsYou, diskNotice, diskTitle } from "./disk";

/** `reply`: the shell's dispatcher status, polled once for the header and this entry. */
export function DiskStatus({
  reply,
  hygiene,
}: {
  readonly reply: DispatcherStatusReply | null;
  readonly hygiene: HygieneStatus | null;
}) {
  const { openStorage } = useRouter();
  const alert = diskAlert(reply?.status, hygiene);
  const announced = useRef<DiskLevel>("ok");
  useEffect(() => {
    // Only a reply from a running dispatcher says anything about the disk.
    if (reply?.state !== "running") return;
    const current = diskAlert(reply.status, hygiene);
    const next = diskNotice(current, announced.current);
    announced.current = next.announced;
    if (next.notify && current !== null) {
      notifyAttention(diskTitle(current), diskBody(current), { kind: "storage" }).catch(() => {
        // Without notifications the status bar still shows it.
      });
    }
  }, [reply, hygiene]);
  // While the automatic clean-up copes there is nothing to do: no chip (Storage says it calmly).
  if (!diskNeedsYou(alert)) return null;
  const title = diskTitle(alert);
  return (
    <button
      type="button"
      className="shell__disk"
      data-level={alert.level}
      title={diskBody(alert)}
      aria-label={`${title}. ${diskBody(alert)}`}
      onClick={() => {
        openStorage();
      }}
      data-testid="shell-disk"
    >
      <span className="shell__disk-dot" aria-hidden="true" />
      <span className="shell__disk-text">{title}</span>
    </button>
  );
}
