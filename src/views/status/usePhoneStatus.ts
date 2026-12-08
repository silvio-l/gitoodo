// Sends the status page in short to the app while a phone is paired (#2115), so the phone's
// `status` shows what the window's status page shows; see `phoneStatus.ts`. Nothing is read or
// sent while no phone is paired.

import { useEffect, useRef, useState } from "react";
import { serviceHistory } from "../../core/api";
import { onMobileStatusWanted, setMobileStatus } from "../../core/mobileApi";
import type { DispatcherStatus } from "../../core/types";
import { useSync } from "../../state/sync";
import { dayTotals, hasRecords } from "./history";
import type { Health } from "./model";
import { phoneStatus, phoneStatusKey, type PhoneStatusInput } from "./phoneStatus";
import { useServices } from "./useServices";

/** The services' records of the last day are read again this often. */
const HISTORY_MS = 60_000;
/** An unchanged page is sent again this often, so the phone's "as of" time stays current. */
const RESEND_MS = 60_000;
/** A phone's pull to refresh reads the status again at most this often. */
const WANTED_MS = 10_000;

export function usePhoneStatus(
  status: {
    readonly health: Health;
    readonly loaded: boolean;
    readonly readAt: number | null;
    readonly dispatcher: DispatcherStatus | null;
    readonly refresh: () => void;
  },
  orchestrator: boolean | null,
  paired: boolean,
): void {
  const { accounts } = useSync();
  const { health, loaded, readAt, dispatcher, refresh } = status;
  const services = useServices(refresh, paired);
  const [day, setDay] = useState<PhoneStatusInput["day"]>(null);

  useEffect(() => {
    if (!paired) return undefined;
    let live = true;
    const load = () => {
      serviceHistory().then(
        (history) => {
          if (live) setDay(hasRecords(history) ? dayTotals(history) : null);
        },
        () => {
          // The figures of the day stay as they were.
        },
      );
    };
    load();
    const timer = window.setInterval(load, HISTORY_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [paired]);

  // A phone that opens or refreshes its status page asks for a fresh read.
  const lastWanted = useRef(0);
  const refreshRef = useRef(refresh);
  useEffect(() => {
    refreshRef.current = refresh;
  }, [refresh]);
  useEffect(() => {
    if (!paired) return undefined;
    let stop: (() => void) | null = null;
    let gone = false;
    onMobileStatusWanted(() => {
      const now = Date.now();
      if (now - lastWanted.current < WANTED_MS) return;
      lastWanted.current = now;
      refreshRef.current();
    }).then(
      (unlisten) => {
        if (gone) unlisten();
        else stop = unlisten;
      },
      () => {
        // Without the event the page follows the window's own reads.
      },
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, [paired]);

  const sent = useRef<{ key: string; at: number } | null>(null);
  useEffect(() => {
    if (!paired || !loaded) return;
    const page = phoneStatus({ health, services, orchestrator, dispatcher, day, readAt, accounts });
    const key = phoneStatusKey(page);
    const now = Date.now();
    const last = sent.current;
    if (last !== null && last.key === key && now - last.at < RESEND_MS) return;
    sent.current = { key, at: now };
    // A failed call is logged by the invoke layer; the phone keeps the last page meanwhile.
    setMobileStatus(page).catch(() => {
      sent.current = null;
    });
  }, [paired, loaded, health, services, orchestrator, dispatcher, day, readAt, accounts]);
}
