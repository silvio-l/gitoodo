// Doctor (#369): can the background services (classifier, dispatcher) read an account's token
// without a keychain prompt? Turns the backend's per-account state into what the setup assistant
// and the orchestrator view show. Pure, so the mapping is tested without the UI.

import type { AccountTokenAccess, ServiceTokenAccess } from "../../core/api";
import type { MessageKey } from "../../i18n";

type AccessTone = "ok" | "attention" | "muted";

/** The one fix a row offers: grant access once, or check again after an unclear result. */
type AccessAction = "grant" | "recheck";

export interface AccessView {
  readonly tone: AccessTone;
  readonly label: MessageKey;
  readonly action: AccessAction | null;
}

export interface AccessRow extends AccessView {
  readonly account: string;
  /** The account's label, else its id. */
  readonly name: string;
}

/**
 * What one state shows; `null` for `unsupported` (store build), where no service exists. A missing
 * token has no fix here: the account step renews it.
 */
export function tokenAccessView(access: ServiceTokenAccess): AccessView | null {
  switch (access) {
    case "readable":
      return { tone: "ok", label: "setup.tokenReadable", action: null };
    case "needsPrompt":
      return { tone: "attention", label: "setup.tokenNeedsPrompt", action: "grant" };
    case "missing":
      return { tone: "attention", label: "setup.tokenMissing", action: null };
    case "failed":
      return { tone: "muted", label: "setup.tokenFailed", action: "recheck" };
    case "unsupported":
      return null;
  }
}

/** Rows in the order of the backend, named by the account label; unsupported ones left out. */
export function tokenAccessRows(
  entries: readonly AccountTokenAccess[],
  accounts: readonly { readonly id: string; readonly label: string }[],
): AccessRow[] {
  return entries.flatMap((entry) => {
    const view = tokenAccessView(entry.access);
    if (view === null) return [];
    const label = accounts.find((a) => a.id === entry.account)?.label.trim() ?? "";
    return [{ ...view, account: entry.account, name: label === "" ? entry.account : label }];
  });
}

/** Every service can read every token silently (and there is at least one row). */
export function allReadable(rows: readonly AccessRow[]): boolean {
  return rows.length > 0 && rows.every((row) => row.tone === "ok");
}

/** The message after a grant; `null` when the services can read the token now. */
export function grantOutcome(after: ServiceTokenAccess): MessageKey | null {
  if (after === "readable") return null;
  return after === "needsPrompt" ? "setup.tokenDeclined" : "setup.tokenGrantFailed";
}
