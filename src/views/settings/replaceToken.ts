// "Token ersetzen …" as a pure state machine. The token itself never enters this state:
// the dialog reads it from its password field, hands it to `replace_token` and clears the field
// once the token is stored or the dialog closes.

import type { CmdError, Replacement } from "../../core/types";
import { isTokenFilled } from "./wizard";

/** What the dialog shows below the field. Every phase but `saved` keeps the old token stored. */
export type ReplacePhase =
  | { readonly kind: "edit" }
  | { readonly kind: "busy" }
  /** The check or the keychain failed; `error` is the `CmdError` kind. */
  | { readonly kind: "error"; readonly error: string }
  | { readonly kind: "other_user"; readonly login: string; readonly expected: string }
  /** Without these scopes the account cannot sync: the core keeps the old token. */
  | { readonly kind: "refused"; readonly missing: readonly string[] }
  /** The token works but lacks these scopes for answering or working: "Save anyway" stores it. */
  | { readonly kind: "missing"; readonly missing: readonly string[] }
  | { readonly kind: "saved"; readonly login: string; readonly missing: readonly string[] };

export interface ReplaceState {
  /** The field holds something besides whitespace. */
  readonly filled: boolean;
  /** The field shows the token in clear text. */
  readonly revealed: boolean;
  readonly phase: ReplacePhase;
}

export type ReplaceAction =
  | { readonly type: "input"; readonly value: string }
  | { readonly type: "reveal" }
  | { readonly type: "submit" }
  | { readonly type: "result"; readonly result: Replacement }
  | { readonly type: "failed"; readonly error: CmdError };

export const INITIAL_REPLACE: ReplaceState = {
  filled: false,
  revealed: false,
  phase: { kind: "edit" },
};

/** The phase a reply of the core leads to. */
function phaseOf(result: Replacement): ReplacePhase {
  switch (result.state) {
    case "saved":
      return { kind: "saved", login: result.check.login, missing: result.check.missing_scopes };
    case "other_user":
      return { kind: "other_user", login: result.login, expected: result.expected };
    case "refused":
      return { kind: "refused", missing: result.check.missing_scopes };
    case "missing_scopes":
      return { kind: "missing", missing: result.check.missing_scopes };
  }
}

export function reduceReplace(state: ReplaceState, action: ReplaceAction): ReplaceState {
  const { phase } = state;
  switch (action.type) {
    case "input":
      if (phase.kind === "busy" || phase.kind === "saved") return state;
      // A new token makes the verdict on the last one stale.
      return { ...state, filled: isTokenFilled(action.value), phase: { kind: "edit" } };
    case "reveal":
      if (phase.kind === "saved") return state;
      return { ...state, revealed: !state.revealed };
    case "submit":
      if (!state.filled || phase.kind === "busy" || phase.kind === "saved") return state;
      return { ...state, phase: { kind: "busy" } };
    case "result": {
      if (phase.kind !== "busy") return state;
      const next = phaseOf(action.result);
      // The stored token leaves the field; it is never shown again.
      return next.kind === "saved"
        ? { filled: false, revealed: false, phase: next }
        : { ...state, phase: next };
    }
    case "failed":
      if (phase.kind !== "busy") return state;
      return { ...state, phase: { kind: "error", error: action.error.kind } };
  }
}

/** "Speichern" is possible: something pasted, nothing running, not saved yet. */
export function canSave(state: ReplaceState): boolean {
  return state.filled && (state.phase.kind === "edit" || state.phase.kind === "error");
}

/** "Trotzdem speichern" is offered: the core waits for the user's yes to a partial token. */
export function canSaveAnyway(state: ReplaceState): boolean {
  return state.filled && state.phase.kind === "missing";
}

/** Scopes to mark in the permission list: what the last pasted token lacks. */
export function markedScopes(phase: ReplacePhase): readonly string[] {
  return phase.kind === "refused" || phase.kind === "missing" || phase.kind === "saved"
    ? phase.missing
    : [];
}

/** Message id of the field's problem, for `aria-describedby` and `aria-invalid`. */
export const REPLACE_PROBLEM_ID = "replace-token-problem";

/** The field's verdict names a problem with the pasted token. */
export function tokenProblem(phase: ReplacePhase): boolean {
  return phase.kind === "error" || phase.kind === "other_user" || phase.kind === "refused";
}
