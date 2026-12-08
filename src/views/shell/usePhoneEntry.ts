// The phone entries' state (#1836): the settings page's status, read once and again on every
// `mobile-changed` (a phone paired or unpaired, a pairing opened or ended).

import { useEffect, useState } from "react";

import { getMobileStatus, onMobileChanged, type MobileStatus } from "../../core/mobileApi";
import { phoneEntry, type PhoneEntry } from "./phoneEntry";

export function usePhoneEntry(): PhoneEntry {
  const [status, setStatus] = useState<MobileStatus | "failed" | null>(null);
  useEffect(() => {
    let gone = false;
    let stop: (() => void) | null = null;
    const reload = () => {
      getMobileStatus().then(
        (next) => {
          if (!gone) setStatus(next);
        },
        () => {
          if (!gone) setStatus("failed");
        },
      );
    };
    reload();
    onMobileChanged(reload).then(
      (unlisten) => {
        if (gone) unlisten();
        else stop = unlisten;
      },
      () => {
        // Without the event the entry keeps what it read at the start.
      },
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, []);
  return phoneEntry(status);
}
