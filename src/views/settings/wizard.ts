// Token wizard as a pure state machine: forge and host, create token, paste and check, done.
// The token itself never enters this state; the view reads it from the password field, passes it
// to check_token/add_account once; the field is cleared once the account is stored (kept on errors).

import { fieldDescribedBy } from "../../ui/field";
import type {
  AccountConfig,
  AddedAccount,
  CmdError,
  ForgeKind,
  ScopeFeature,
  TokenCheck,
} from "../../core/types";
import { confirmCovers, type WizardMode } from "./rights";

type StepNumber = 1 | 2 | 3 | 4;
export const STEP_COUNT = 4;

/** Progress bar per step: teal = done, current = in progress, grey = open, ink "!" = failed. */
export type StepMark = "done" | "current" | "open" | "failed";

export interface WizardState {
  readonly step: StepNumber;
  readonly kind: ForgeKind;
  readonly baseUrl: string;
  readonly label: string;
  /** What the app shall do with the repos; step 2 lists the permissions for it (#567, #732). */
  readonly mode: WizardMode;
  /** The mode the user confirmed having set the permissions for; `null` until confirmed (#732). */
  readonly confirmedFor: WizardMode | null;
  /** The token field holds something besides whitespace (the token itself is never stored here). */
  readonly tokenFilled: boolean;
  /** A check or add call is running. */
  readonly busy: boolean;
  /** Error kind of the last failed call (step 3), e.g. `token_rejected`. */
  readonly error: string | null;
  /** Scope the forge named in a 403, if any. */
  readonly errorScope: string | null;
  /** Seconds the forge asked to wait before the next try (429 with Retry-After), if any. */
  readonly errorWait: number | null;
  /** Scopes the token lacks (step 4, failed). */
  readonly missingScopes: readonly string[];
  /** The stored account (step 4, success). */
  readonly added: AccountConfig | null;
}

export type WizardAction =
  | { readonly type: "kind"; readonly kind: ForgeKind }
  | { readonly type: "baseUrl"; readonly baseUrl: string }
  | { readonly type: "label"; readonly label: string }
  | { readonly type: "mode"; readonly mode: WizardMode }
  | { readonly type: "confirm"; readonly confirmed: boolean }
  | { readonly type: "next" }
  | { readonly type: "resolve" }
  | { readonly type: "resolved"; readonly baseUrl: string }
  | { readonly type: "back" }
  | { readonly type: "token"; readonly filled: boolean }
  | { readonly type: "submit" }
  | { readonly type: "checked"; readonly check: TokenCheck }
  | { readonly type: "added"; readonly added: AddedAccount }
  | { readonly type: "failed"; readonly error: CmdError }
  | { readonly type: "retry" };

const DEFAULT_BASE_URL: Readonly<Record<ForgeKind, string>> = {
  gitea: "",
  github: "https://github.com",
  gitlab: "https://gitlab.com",
};

/** Scopes the token needs per forge (what the core checks, plus write access for answering). */
export const REQUIRED_SCOPES: Readonly<Record<ForgeKind, readonly string[]>> = {
  gitea: ["read:user", "read:repository", "read:issue", "write:issue"],
  github: ["repo", "read:user"],
  gitlab: ["api"],
};

/**
 * What the wizard starts from; it only adds accounts. A stored account's token is replaced in the
 * compact dialog (`ReplaceTokenDialog`).
 */
export interface WizardStart {
  /** The preselected mode: the app's current mode, or the orchestrator for the setup assistant. */
  readonly mode?: WizardMode | undefined;
  /** Preset forge, origin and name of a new account (#764: a worker account on the user's host). */
  readonly preset?:
    { readonly kind: ForgeKind; readonly baseUrl: string; readonly label: string } | undefined;
}

export function initialWizard({ mode = "questions", preset }: WizardStart = {}): WizardState {
  return {
    step: 1,
    kind: preset?.kind ?? "gitea",
    baseUrl: preset?.baseUrl ?? DEFAULT_BASE_URL.gitea,
    label: preset?.label ?? "",
    mode,
    confirmedFor: null,
    tokenFilled: false,
    busy: false,
    error: null,
    errorScope: null,
    errorWait: null,
    missingScopes: [],
    added: null,
  };
}

/** Whether the pasted value counts as a token; whitespace-only input is empty. */
export function isTokenFilled(value: string): boolean {
  return value.trim() !== "";
}

/** Trimmed host without trailing slash; the scheme is never guessed here (the core resolves it). */
function normalizeBaseUrl(raw: string): string {
  return raw.trim().replace(/\/+$/, "");
}

/** Only for validation and display: parseable URL of a host that may still lack its scheme. */
function parseableUrl(raw: string): string {
  const trimmed = normalizeBaseUrl(raw);
  if (trimmed === "") return "";
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) ? trimmed : `http://${trimmed}`;
}

/** Step 1 may continue once the host is a valid http(s) URL. */
export function hostValid(raw: string): boolean {
  const url = parseableUrl(raw);
  if (url === "") return false;
  try {
    const parsed = new URL(url);
    return (parsed.protocol === "https:" || parsed.protocol === "http:") && parsed.hostname !== "";
  } catch {
    return false;
  }
}

/** Host part shown in rows: `alice · 192.168.1.20:3000`. */
export function hostLabel(baseUrl: string): string {
  try {
    return new URL(parseableUrl(baseUrl)).host;
  } catch {
    return baseUrl;
  }
}

function isGitHubCom(baseUrl: string): boolean {
  const host = hostLabel(baseUrl).toLowerCase();
  return host === "github.com" || host === "www.github.com" || host === "api.github.com";
}

/** The forge page where the user creates the token, with the scopes preselected where possible. */
export function tokenPageUrl(kind: ForgeKind, baseUrl: string): string {
  const base = normalizeBaseUrl(baseUrl);
  switch (kind) {
    case "gitea":
      return `${base}/user/settings/applications`;
    case "github": {
      const origin = isGitHubCom(base) ? "https://github.com" : base;
      return `${origin}/settings/tokens/new?scopes=${REQUIRED_SCOPES.github.join(",")}&description=Gitoodo`;
    }
    case "gitlab":
      return `${base}/-/user_settings/personal_access_tokens?name=Gitoodo&scopes=${REQUIRED_SCOPES.gitlab.join(",")}`;
  }
}

/** One row per missing scope, without blanks and duplicates, in the order the forge named them. */
export function missingScopeRows(scopes: readonly string[]): string[] {
  const rows: string[] = [];
  for (const raw of scopes) {
    const scope = raw.trim();
    if (scope !== "" && !rows.includes(scope)) rows.push(scope);
  }
  return rows;
}

export function stepMarks(state: WizardState): StepMark[] {
  const marks: StepMark[] = [];
  for (let n = 1; n <= STEP_COUNT; n++) {
    if (n < state.step) marks.push("done");
    else if (n > state.step) marks.push("open");
    else if (state.step === 3 && state.error !== null) marks.push("failed");
    else if (state.step === 4) marks.push(state.added === null ? "failed" : "done");
    else marks.push("current");
  }
  return marks;
}

/** Whether the primary action of the current step may run. */
export function canAdvance(state: WizardState): boolean {
  if (state.busy) return false;
  // A malformed address still enables Next: pressing it says what is wrong instead of a silent grey button.
  if (state.step === 1) return state.baseUrl.trim() !== "";
  if (state.step === 2) return rightsConfirmed(state);
  if (state.step === 3) return state.tokenFilled;
  return false;
}

/** The user confirmed the permissions of the chosen mode; Next on step 2 waits for it (#732). */
export function rightsConfirmed(state: WizardState): boolean {
  return confirmCovers(state.confirmedFor, state.mode);
}

/** Step-1 error kinds about the typed address itself; network and server errors are not. */
const ADDRESS_ERRORS: ReadonlySet<string> = new Set(["unsupported_url", "invalid_host"]);

/** The address field is refused: the last "Next" failed because of the address it holds. */
export function hostRefused(state: WizardState): boolean {
  return state.step === 1 && state.error !== null && ADDRESS_ERRORS.has(state.error);
}

/** Step-3 error kinds about the pasted token itself; network, server and storage errors are not. */
const TOKEN_ERRORS: ReadonlySet<string> = new Set([
  "empty_token",
  "token_rejected",
  "token_forbidden",
]);

/** The token field is refused: the last check failed because of the token it holds. */
export function tokenRefused(state: WizardState): boolean {
  return state.step === 3 && state.error !== null && TOKEN_ERRORS.has(state.error);
}

/** Id of the step-3 error message; the token field points at it while the token is refused. */
export const TOKEN_ERROR_MESSAGE_ID = "wizard-token-error-message";

/** `aria-describedby` of the token field: its hint and, while refused, the error that names why. */
export function tokenDescribedBy(state: WizardState): string | undefined {
  return fieldDescribedBy(
    "wizard-token-hint",
    tokenRefused(state) ? TOKEN_ERROR_MESSAGE_ID : undefined,
  );
}

export function reduceWizard(state: WizardState, action: WizardAction): WizardState {
  switch (action.type) {
    // A new forge or address makes the last step-1 error stale; "Next" judges the address again.
    case "kind":
      if (state.step !== 1) return state;
      return {
        ...state,
        kind: action.kind,
        baseUrl: DEFAULT_BASE_URL[action.kind],
        confirmedFor: null,
        error: null,
        errorScope: null,
        errorWait: null,
      };
    case "baseUrl":
      if (state.step !== 1) return state;
      return { ...state, baseUrl: action.baseUrl, error: null, errorScope: null, errorWait: null };
    case "label":
      return { ...state, label: action.label };
    case "mode":
      // A mode that needs more than the confirmed one asks for the confirmation again.
      if (state.step !== 2) return state;
      return {
        ...state,
        mode: action.mode,
        confirmedFor: confirmCovers(state.confirmedFor, action.mode) ? state.confirmedFor : null,
      };
    case "confirm":
      if (state.step !== 2) return state;
      return { ...state, confirmedFor: action.confirmed ? state.mode : null };
    case "next":
      // Step 1 leaves through `resolve`/`resolved`: the core settles the scheme first.
      if (!canAdvance(state) || state.step !== 2) return state;
      return { ...state, step: 3, tokenFilled: false };
    case "resolve":
      if (state.step !== 1 || !canAdvance(state)) return state;
      // Refused here, without a request: the core would reject it the same way.
      if (!hostValid(state.baseUrl))
        return { ...state, error: "invalid_host", errorScope: null, errorWait: null };
      return { ...state, busy: true, error: null, errorScope: null, errorWait: null };
    case "resolved":
      if (state.step !== 1 || !state.busy) return state;
      return { ...state, step: 2, busy: false, baseUrl: normalizeBaseUrl(action.baseUrl) };
    case "back":
      if (state.busy || state.step === 1) return state;
      if (state.step === 4 && state.added !== null) return state;
      return {
        ...state,
        step: (state.step - 1) as StepNumber,
        tokenFilled: false,
        error: null,
        errorScope: null,
        errorWait: null,
        missingScopes: [],
      };
    case "token":
      if (state.step !== 3 || state.busy) return state;
      // A new token makes the last check's error stale; "Check" judges it again.
      return {
        ...state,
        tokenFilled: action.filled,
        error: null,
        errorScope: null,
        errorWait: null,
      };
    case "submit":
      if (!canAdvance(state) || state.step !== 3) return state;
      return { ...state, busy: true, error: null, errorScope: null, errorWait: null };
    case "checked": {
      if (state.step !== 3) return state;
      const missing = blockingScopes(action.check, state.mode);
      if (missing.length === 0) return state; // stays busy: the view adds the account next
      return { ...state, step: 4, busy: false, missingScopes: missing };
    }
    case "added":
      if (state.step !== 3) return state;
      return { ...state, step: 4, busy: false, missingScopes: [], added: action.added.account };
    case "failed":
      if (state.step === 1 && state.busy) {
        return {
          ...state,
          busy: false,
          error: action.error.kind,
          errorScope: null,
          errorWait: null,
        };
      }
      if (state.step !== 3) return state;
      if (action.error.kind === "token_forbidden" && action.error.missing_scope !== undefined) {
        return { ...state, step: 4, busy: false, missingScopes: [action.error.missing_scope] };
      }
      return {
        ...state,
        busy: false,
        error: action.error.kind,
        errorScope: action.error.missing_scope ?? null,
        errorWait: action.error.retry_after_secs ?? null,
      };
    case "retry":
      if (state.step !== 4 || state.added !== null) return state;
      return {
        ...state,
        step: 2,
        tokenFilled: false,
        // The token lacked rights: the new one is confirmed again.
        confirmedFor: null,
        missingScopes: [],
        error: null,
        errorScope: null,
        errorWait: null,
      };
  }
}

/**
 * What a token must give for `mode` (#978): reading and answering always, writing for working
 * directly and the orchestrator. Creating and deleting repositories is optional; a token without
 * it is stored, and the account names the gap with "Replace token …".
 */
const NEEDED_FEATURES: Readonly<Record<WizardMode, readonly ScopeFeature[]>> = {
  questions: ["sync", "answer"],
  direct: ["sync", "answer", "work"],
  orchestrator: ["sync", "answer", "work"],
};

/** The missing scopes of a check that keep the token from `mode`, in the order the core named them. */
export function blockingScopes(check: TokenCheck, mode: WizardMode): string[] {
  const needed = NEEDED_FEATURES[mode];
  return missingScopeRows(
    check.missing.filter((m) => needed.includes(m.feature)).map((m) => m.scope),
  );
}

/** Whether a check result allows saving right away (nothing `mode` needs is missing). */
export function checkPassed(check: TokenCheck, mode: WizardMode): boolean {
  return blockingScopes(check, mode).length === 0;
}
