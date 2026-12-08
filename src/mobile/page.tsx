// What the phone's read-only pages share (#2115, #2060): the status, the releases, the overview
// and the repositories read one op whenever its version from `sync` changes or the person pulls
// to refresh, and show the list's skeleton until the first reply. The last reply of each op
// stays for the pairing (#2193): a page opened again while the computer cannot be reached shows
// the failure above what it showed last, not on its own.

import { useCallback, useEffect, useState } from "react";
import { MobileError, type Op, type Session } from "./client";
import { failureText } from "./model";
import type { Platform } from "./platform";
import { usePullToRefresh } from "./pull";
import { m } from "./texts";

interface Kept {
  readonly value: unknown;
  readonly at: Date;
}

/** Each pairing's last replies by op; a new pairing starts empty. */
const kept = new WeakMap<Session, Map<string, Kept>>();

/** The last reply to `key` (an op as JSON) in this pairing, if there was one. */
export function keptReply(session: Session, key: string): Kept | null {
  return kept.get(session)?.get(key) ?? null;
}

export function keepReply(session: Session, key: string, value: unknown, at: Date): void {
  let replies = kept.get(session);
  if (replies === undefined) {
    replies = new Map();
    kept.set(session, replies);
  }
  replies.set(key, { value, at });
}

/** Grey rows in the shape of the page, as the question list shows them while it loads. */
export function Skeleton({
  testid,
  rows = 4,
}: {
  readonly testid: string;
  readonly rows?: number;
}) {
  return (
    <div className="m-skeleton" role="status" aria-label={m("loading")} data-testid={testid}>
      {Array.from({ length: rows }, (_, row) => (
        <div key={row} className="m-skeleton-row" aria-hidden="true">
          <span />
          <span />
        </div>
      ))}
    </div>
  );
}

export interface PageRead<T> {
  /** The last reply; `null` before the first one. */
  readonly reply: T | null;
  readonly error: MobileError | null;
  /** A refresh the person asked for runs. */
  readonly loading: boolean;
  /** When the reply arrived, for running times. */
  readonly at: Date;
  readonly refresh: () => void;
  /** The pull's distance for the hint above the title. */
  readonly pull: number;
}

/** Reads `op` once per `revision` and on refresh; a reply to an older read is dropped. */
export function usePageRead<T>(
  session: Session,
  op: Op,
  revision: string,
  platform: Pick<Platform, "feel">,
): PageRead<T> {
  // The op is rebuilt with every render; only what it asks for counts.
  const key = JSON.stringify(op);
  const [reply, setReply] = useState<T | null>(
    () => (keptReply(session, key)?.value as T | undefined) ?? null,
  );
  const [error, setError] = useState<MobileError | null>(null);
  const [loading, setLoading] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [at, setAt] = useState(() => keptReply(session, key)?.at ?? new Date());
  useEffect(() => {
    let current = true;
    session.call<T>(JSON.parse(key) as Op).then(
      (value) => {
        if (!current) return;
        const now = new Date();
        keepReply(session, key, value, now);
        setReply(value);
        setError(null);
        setLoading(false);
        setAt(now);
      },
      (err: unknown) => {
        if (!current) return;
        setError(err instanceof MobileError ? err : new MobileError("malformed"));
        setLoading(false);
      },
    );
    return () => {
      current = false;
    };
  }, [session, key, revision, attempt]);
  const refresh = useCallback(() => {
    setLoading(true);
    setAttempt((n) => n + 1);
  }, []);
  const pull = usePullToRefresh(refresh, platform);
  return { reply, error, loading, at, refresh, pull };
}

/** The failure of a page's read, in the list's words. */
export function PageFailure({ error }: { readonly error: MobileError | null }) {
  if (error === null) return null;
  return (
    <div role="alert" className="m-failure">
      <p>{m(failureText(error) ?? "failed", { reason: error.category })}</p>
    </div>
  );
}
