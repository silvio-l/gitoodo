// Worker account (#764): the forge pages the guide links to, the steps it names per forge, and what
// a check of the worker account's token means. Pure, so it is tested without a forge.

import type { ForgeKind } from "../../core/types";
import type { WorkerCheck, WorkerHost, WorkerRepoAccess } from "../../core/workerApi";
import type { MessageKey } from "../../i18n";
import { hostLabel } from "../settings/wizard";

/** The web origin of an account's `base_url`: GitHub's API host becomes github.com. */
export function webOrigin(baseUrl: string): string {
  const base = baseUrl.trim().replace(/\/+$/, "");
  const host = hostLabel(base).toLowerCase();
  if (host === "api.github.com" || host === "www.github.com") return "https://github.com";
  return base;
}

/** Forge pages the guide opens for a worker account on this host. */
export interface ForgeLinks {
  /** Register a new account (the worker account). */
  readonly signUp: string;
  /** Create a personal access token, signed in as the worker account. */
  readonly tokens: string;
  /** Give the worker account write access to one repository (`owner/name`). */
  readonly access: (repo: string) => string;
  /** Branch protection of one repository: allow the worker account to merge. */
  readonly branches: (repo: string) => string;
}

export function forgeLinks(kind: ForgeKind, baseUrl: string): ForgeLinks {
  const origin = webOrigin(baseUrl);
  switch (kind) {
    case "gitea":
      return {
        signUp: `${origin}/user/sign_up`,
        tokens: `${origin}/user/settings/applications`,
        access: (repo) => `${origin}/${repo}/settings/collaboration`,
        branches: (repo) => `${origin}/${repo}/settings/branches`,
      };
    case "github":
      return {
        signUp: `${origin}/signup`,
        tokens: `${origin}/settings/tokens?type=beta`,
        access: (repo) => `${origin}/${repo}/settings/access`,
        branches: (repo) => `${origin}/${repo}/settings/branches`,
      };
    case "gitlab":
      return {
        signUp: `${origin}/users/sign_up`,
        tokens: `${origin}/-/user_settings/personal_access_tokens`,
        access: (repo) => `${origin}/${repo}/-/project_members`,
        branches: (repo) => `${origin}/${repo}/-/settings/repository`,
      };
  }
}

/** One step of the guide: its text and the forge page it opens, if any. */
export interface GuideStep {
  readonly id: "account" | "access" | "token" | "merge";
  readonly text: MessageKey;
  readonly link: "signUp" | "tokens" | null;
}

const ACCESS: Readonly<Record<ForgeKind, MessageKey>> = {
  gitea: "workerAccount.guideAccessGitea",
  github: "workerAccount.guideAccessGithub",
  gitlab: "workerAccount.guideAccessGitlab",
};

const MERGE: Readonly<Record<ForgeKind, MessageKey>> = {
  gitea: "workerAccount.guideMergeGitea",
  github: "workerAccount.guideMergeGithub",
  gitlab: "workerAccount.guideMergeGitlab",
};

/** The four steps of setting up a worker account on `kind`, in order. */
export function guideSteps(kind: ForgeKind): readonly GuideStep[] {
  return [
    { id: "account", text: "workerAccount.guideAccount", link: "signUp" },
    { id: "access", text: ACCESS[kind], link: null },
    { id: "token", text: "workerAccount.guideToken", link: "tokens" },
    { id: "merge", text: MERGE[kind], link: null },
  ];
}

/** The repositories the worker account cannot work on. */
export function lackingRepos(check: WorkerCheck): readonly WorkerRepoAccess[] {
  return check.repos.filter((r) => !r.visible || r.missing.length > 0);
}

/** What a check found: all good, scopes missing on the token, or repos without write access. */
export type CheckVerdict = "ok" | "scopes" | "repos";

export function verdict(check: WorkerCheck): CheckVerdict {
  if (check.missing_scopes.length > 0) return "scopes";
  return lackingRepos(check).length > 0 ? "repos" : "ok";
}

/** Accounts of the host the user may pick as worker account besides their own: not a person. */
export function separateCandidates(host: WorkerHost): WorkerHost["candidates"] {
  return host.candidates.filter((c) => !host.people.some((p) => p.id === c.id));
}
