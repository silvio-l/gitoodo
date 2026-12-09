// The user's own changes that the autopilot only sees after the classifier's next poll: an
// answer, a priority, a new task, a release focus, the autopilot switch (docs/startup.md,
// "Next sync"). The core asks the classifier to poll at once after each of them; the status bar
// says when the change takes effect until that poll is through.

/** Commands whose success changes what the dispatcher places. */
export const CHANGE_COMMANDS: ReadonlySet<string> = new Set([
  "answer_question",
  "post_comment",
  "close_issue",
  "reopen_issue",
  "finish_task",
  "forward_question",
  "set_issue_status",
  "change_issue_labels",
  "set_pull_care",
  "set_issue_priority",
  "change_issues_labels",
  "set_issues_priority",
  "create_issue",
  "create_task",
  "migrate_labels",
  "resolve_need",
  "apply_finding",
  "reset_orphans",
  "prepare_repo",
  "orchestrator_chat_proposal_apply",
  "set_repo_state",
  "adopt_repo",
  "set_release_focus",
  "set_release_focus_overflow",
  "release_focus_admit",
  "release_cut",
  "release_create",
  "release_assign",
  "release_membership",
  "set_release_rules",
  "release_suggestion_approve",
]);

let last: number | null = null;
const listeners = new Set<() => void>();

/** A change went through at `at` (ms since the epoch). */
export function noteChange(at: number = Date.now()): void {
  last = at;
  for (const listener of listeners) listener();
}

/** When the user's last change went through; `null` before the first. */
export function lastChange(): number | null {
  return last;
}

export function subscribeChanges(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
