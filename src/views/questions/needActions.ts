// Running one way out on "Asked of me" (#919): the core changes the issue's labels with the
// account's token (`resolve_need`), and the workspace takes the issue out of every list and count
// at once, until the read model shows the change. No network from here: the core does it.

import { useCallback, useState } from "react";
import { sessionErrorReason, stallSessionStart, type OwnSession } from "../../core/agentSession";
import { resolveNeed, type NeedAction } from "../../core/api";
import { t, tp } from "../../i18n";
import { useWorkspace } from "../sidebar/workspace";
import type { NeedRef } from "../sidebar/repoActivity";
import { needKey, type Text } from "./needsModel";

/** A text of the model in the current language. */
export const say = (text: Text): string =>
  "plural" in text ? tp(text.plural, text.count, text.values) : t(text.key, text.values);

export interface NeedRun {
  /** The key of the issue whose way out runs, or `null`. */
  readonly busy: string | null;
  /** Issue keys whose last way out failed. */
  readonly failed: ReadonlySet<string>;
  /** What the live region says: the last issue done. */
  readonly announcement: string;
  readonly run: (ref: NeedRef, action: NeedAction) => void;
  /** The same way out for several issues, one after the other; `busy` is `"all"` meanwhile. */
  readonly runAll: (refs: readonly NeedRef[], action: NeedAction) => void;
}

export function useNeedRun(): NeedRun {
  const { markResolved } = useWorkspace();
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState<ReadonlySet<string>>(() => new Set());
  const [announcement, setAnnouncement] = useState("");
  const run = useCallback(
    (ref: NeedRef, action: NeedAction) => {
      const key = needKey(ref);
      setBusy(key);
      setFailed((prev) => new Set([...prev].filter((k) => k !== key)));
      resolveNeed(ref.account, ref.repo, ref.number, action).then(
        () => {
          // Also when nothing was left to change: someone moved the issue on meanwhile.
          setBusy(null);
          markResolved(key);
          setAnnouncement(t("needs.resolved", { repo: ref.repo, number: ref.number }));
        },
        () => {
          setBusy(null);
          setFailed((prev) => new Set([...prev, key]));
        },
      );
    },
    [markResolved],
  );
  const runAll = useCallback(
    (refs: readonly NeedRef[], action: NeedAction) => {
      setBusy("all");
      void (async () => {
        let done = 0;
        for (const ref of refs) {
          const key = needKey(ref);
          try {
            await resolveNeed(ref.account, ref.repo, ref.number, action);
            markResolved(key);
            done += 1;
            setFailed((prev) => new Set([...prev].filter((k) => k !== key)));
          } catch {
            setFailed((prev) => new Set([...prev, key]));
          }
        }
        setBusy(null);
        setAnnouncement(tp("needs.resolvedAll", done));
      })();
    },
    [markResolved],
  );
  return { busy, failed, announcement, run, runAll };
}

export interface SolveStart {
  /** The key of the issue whose session is starting, or `null`. */
  readonly solving: string | null;
  /** The issue whose start failed, with why in the current language. */
  readonly error: { readonly key: string; readonly text: string } | null;
  /** Starts "Solve with an agent" on the issue; `started` gets the session once it runs. */
  readonly start: (ref: NeedRef, started: (session: OwnSession) => void) => void;
}

/** "Solve with an agent" from a "Solve" panel: one session at a time, with its failure said. */
export function useSolveStart(): SolveStart {
  const [solving, setSolving] = useState<string | null>(null);
  const [error, setError] = useState<{ key: string; text: string } | null>(null);
  const start = useCallback((ref: NeedRef, started: (session: OwnSession) => void) => {
    const key = needKey(ref);
    setSolving(key);
    setError(null);
    stallSessionStart(ref.account, ref.repo, ref.number).then(
      (session) => {
        setSolving(null);
        started(session);
      },
      (err: unknown) => {
        setSolving(null);
        const reason = sessionErrorReason(err);
        setError({
          key,
          text: t(reason === "agent_missing" ? "needs.solveNoAgent" : "needs.solveFailed"),
        });
      },
    );
  }, []);
  return { solving, error, start };
}
