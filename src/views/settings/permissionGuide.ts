// Token permissions per forge as the forge's own token page words them, each with the reason the
// app needs it (#179). `scopes` are the names the core checks (`REQUIRED_SCOPES`, the adapters in
// crates/core/src/forge); `tests/token-permissions.test.ts` keeps both sides and docs/token-permissions.md
// in step.

import type { ForgeKind } from "../../core/types";

// Message keys stay literal (`as const`) so `t()` checks them against the catalogue; this module
// imports nothing from the i18n runtime because the drift test (tests/) runs without a DOM.
const GITHUB_CLASSIC = {
  id: "github-classic",
  hint: undefined,
  title: "settings.permGithubClassic",
  rows: [
    { scopes: ["repo"], term: "repo", reason: "settings.permReasonRepo" },
    { scopes: ["read:user"], term: "read:user", reason: "settings.permReasonUser" },
  ],
} as const;

const GITHUB_FINE = {
  id: "github-fine",
  title: "settings.permGithubFine",
  hint: "settings.permGithubFineHint",
  rows: [
    { scopes: [], term: "Metadata: Read-only", reason: "settings.permReasonMetadata" },
    { scopes: ["repo"], term: "Issues: Read and write", reason: "settings.permReasonIssues" },
  ],
} as const;

const GITLAB = {
  id: "gitlab",
  title: undefined,
  hint: undefined,
  rows: [{ scopes: ["api"], term: "api", reason: "settings.permReasonApi" }],
} as const;

const GITEA = {
  id: "gitea",
  title: undefined,
  hint: "settings.permGiteaManual",
  rows: [
    { scopes: ["read:user"], term: "user: Read", reason: "settings.permReasonGiteaUser" },
    {
      scopes: ["read:repository"],
      term: "repository: Read",
      reason: "settings.permReasonGiteaRepo",
    },
    {
      scopes: ["read:issue", "write:issue"],
      term: "issue: Read and write",
      reason: "settings.permReasonGiteaIssue",
    },
  ],
} as const;

/** The permission lists the wizard shows for `kind`; GitHub has two kinds of tokens. */
export function permissionSets(kind: ForgeKind) {
  switch (kind) {
    case "github":
      return [GITHUB_CLASSIC, GITHUB_FINE];
    case "gitlab":
      return [GITLAB];
    case "gitea":
      return [GITEA];
  }
}
