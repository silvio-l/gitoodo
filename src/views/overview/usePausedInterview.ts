// The paused idea interview of a repository (#2062), live: the new-task dialog and the repository
// view show it and update when it is saved, continued or discarded.

import { useCallback, useSyncExternalStore } from "react";
import { loadInterview, subscribeInterviews, type PausedInterview } from "./interviewPause";

export function usePausedInterview(account: string, repo: string): PausedInterview | null {
  const read = useCallback(() => loadInterview(account, repo), [account, repo]);
  return useSyncExternalStore(subscribeInterviews, read, read);
}
