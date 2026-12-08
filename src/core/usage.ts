// Anonymous usage statistics (on by default, switchable off). The window only names what happened from closed sets; the
// Rust core (`crates/core/src/usage/taxonomy.rs`, the single list) refuses any other shape, holds
// or drops events by the stored choice and does all sending. Never pass free text here.

import { invoke } from "../platform/platform";
import type { Settings } from "./types";

type OnboardingStepId =
  | "language"
  | "mode"
  | "account"
  | "repos"
  | "copies"
  | "worker"
  | "work"
  | "orchestrator"
  | "workers"
  | "first"
  | "notifications"
  | "autostart"
  | "usage";

type StepMove = "view" | "next" | "skip" | "back" | "leave";
type WizardForge = "gitea" | "github" | "gitlab";
export type WizardPage = "host" | "create" | "paste" | "done" | "failed";
type SetupPartId =
  "service" | "keychain" | "skill" | "dispatcher" | "repo" | "labels" | "activate" | "clone";
type UsageView =
  "overview" | "questions" | "board" | "chat" | "detail" | "settings" | "repos" | "repo" | "status";

export type UsageEvent =
  | {
      readonly type: "onboarding_step";
      readonly step: OnboardingStepId;
      readonly move: StepMove;
      readonly replay: boolean;
    }
  | { readonly type: "onboarding_complete"; readonly replay: boolean }
  | { readonly type: "mode_chosen"; readonly mode: "orchestrator" | "direct" }
  | { readonly type: "setup_outcome"; readonly outcome: "ok" | "failed" | "skipped" }
  | {
      readonly type: "setup_part";
      readonly part: SetupPartId;
      readonly result: "done" | "skipped" | "failed" | "unsupported";
    }
  | { readonly type: "repos_enabled"; readonly count: number }
  /** `category`: the stable error kind; unknown kinds count as `other` in the core. */
  | { readonly type: "repos_load_failed"; readonly category: string }
  | { readonly type: "wizard_step"; readonly forge: WizardForge; readonly page: WizardPage }
  /** `result`: `ok`, `missing_scopes` or the error kind; unknown ones count as `other`. */
  | { readonly type: "token_check"; readonly forge: WizardForge; readonly result: string }
  | {
      readonly type: "question_answered";
      readonly source: "card" | "card_ai" | "comment" | "comment_ai";
    }
  | { readonly type: "view_opened"; readonly view: UsageView }
  /** `entry`: a Help menu id; unknown ones count as `other`. */
  | { readonly type: "help_opened"; readonly entry: string }
  | { readonly type: "help_center_opened" }
  /** `topic`: a help center topic id; unknown ones count as `other`. */
  | { readonly type: "help_topic_opened"; readonly topic: string }
  | { readonly type: "tour"; readonly action: "started" | "finished" | "skipped" }
  | { readonly type: "weekly_review"; readonly action: "shown" | "dismissed" | "switched_off" }
  | { readonly type: "forward_sent"; readonly assigned: boolean }
  /** `command`: the slash command name only; unknown ones count as `other`. */
  | { readonly type: "slash_command"; readonly command: string }
  | { readonly type: "doctor_result"; readonly state: "ok" | "attention" | "problem" }
  | { readonly type: "command_error"; readonly category: string };

/** Records one event; fire and forget, never throws, never logs. */
export function track(event: UsageEvent): void {
  invoke("track_usage", { event }).catch(() => undefined);
}

/** The stored choice; `null` = not asked yet (nothing is sent then). */
export async function usageConsent(): Promise<boolean | null> {
  return invoke<boolean | null>("usage_consent");
}

/** Stores the choice; a no stops sending at once and deletes the install id. */
export async function setUsageConsent(on: boolean): Promise<void> {
  await invoke("set_usage_consent", { on });
}

/** Tells the core which language the window shows ("system" resolved). */
export function usageLanguage(language: Exclude<Settings["language"], "system">): void {
  invoke("usage_language", { language }).catch(() => undefined);
}

/** The error kind of a failed command, or nothing for other thrown values. */
export function errorCategory(error: unknown): string | null {
  if (typeof error !== "object" || error === null) return null;
  const kind = (error as { kind?: unknown }).kind;
  return typeof kind === "string" ? kind : null;
}
