// Removing repos in the browser demo ("Aus Gitoodo entfernen …"): the removal switches them off in
// the demo settings and can be undone; nothing is ever deleted anywhere. The GitHub demo token
// lacks `delete_repo`, so the dialog's missing-right state can be seen; the Forgejo token lacks
// `write:organization`, which repos of organisations need there (#978); GitLab allows it.

import type { RepoRef, Settings } from "../../core/types";
import { ACCOUNTS, REPOS } from "./data";

type Args = Readonly<Record<string, unknown>>;

interface Target {
  readonly account: string;
  readonly repo: string;
}

const targets = (args: Args): readonly Target[] =>
  (args["targets"] as readonly Target[] | undefined) ?? [];
const kindOf = (account: string) => ACCOUNTS.find((a) => a.id === account)?.kind ?? null;
const index = (t: Target) =>
  REPOS.findIndex((r) => r.account === t.account && r.fullName === t.repo);

const undos = new Map<string, readonly RepoRef[]>();
let next = 1;

export function repoRemoveHandlers(
  read: () => Settings,
  write: (settings: Settings) => void,
): Readonly<Record<string, (args: Args) => unknown>> {
  return {
    repo_remove_preview: (args) =>
      targets(args).map((t) => {
        const i = index(t);
        return {
          ...t,
          rule: i % 3 === 0 ? "active" : null,
          running: i % 3 === 0 ? 1 : 0,
          worktrees: i % 3 === 0 ? 2 : 0,
          copy: i % 3 === 0 ? { path: `~/gitoodo/repos/${t.repo}`, own: false } : null,
          worker_account: false,
        };
      }),
    remove_repos: (args) => {
      const settings = read();
      const added = targets(args)
        .map((t) => ({ account_id: t.account, full_name: t.repo }))
        .filter(
          (r) =>
            !settings.disabled_repos.some(
              (d) => d.account_id === r.account_id && d.full_name === r.full_name,
            ),
        );
      write({ ...settings, disabled_repos: [...settings.disabled_repos, ...added] });
      const id = `demo-remove-${String(next++)}`;
      undos.set(id, added);
      return {
        removed: targets(args).map((t) => ({
          ...t,
          leases: { by: "released", count: index(t) % 3 === 0 ? 1 : 0 },
          worktrees:
            args["cleanWorktrees"] === true
              ? {
                  removed: index(t) % 3 === 0 ? 1 : 0,
                  kept_unsaved: index(t) % 3 === 0 ? 1 : 0,
                  kept_busy: 0,
                  errors: [],
                }
              : null,
        })),
        undo: added.length > 0 ? id : null,
        local:
          args["cleanWorktrees"] === true && targets(args).some((t) => index(t) % 3 === 0)
            ? id
            : null,
      };
    },
    // The demo never touches a disk: it only reports the folder as trashed.
    remove_local_files: (args) => {
      const keep = (args["keep"] as readonly Target[] | undefined) ?? [];
      return REPOS.filter((_, i) => i % 3 === 0)
        .map((r) => ({ account: r.account, repo: r.fullName }))
        .filter((t) => !keep.some((k) => k.account === t.account && k.repo === t.repo))
        .slice(0, 1)
        .map((t) => ({ ...t, files: { by: "trashed", path: `~/gitoodo/repos/${t.repo}` } }));
    },
    undo_repo_removal: (args) => {
      const id = typeof args["id"] === "string" ? args["id"] : "";
      const added = undos.get(id);
      if (added === undefined) return false;
      undos.delete(id);
      const settings = read();
      write({
        ...settings,
        disabled_repos: settings.disabled_repos.filter(
          (d) => !added.some((a) => a.account_id === d.account_id && a.full_name === d.full_name),
        ),
      });
      return true;
    },
    check_repo_delete: (args) =>
      targets(args).map((t) => {
        const forge = kindOf(t.account);
        const account = ACCOUNTS.find((a) => a.id === t.account);
        const login = account?.login ?? "alex";
        const inOrg = t.repo.split("/")[0]?.toLowerCase() !== login.toLowerCase();
        const giteaScope = inOrg ? "write:organization" : "write:repository";
        return {
          ...t,
          forge,
          check: {
            full_name: t.repo,
            login,
            missing:
              forge === "github"
                ? [{ kind: "scope", scope: "delete_repo" }]
                : forge === "gitea" && inOrg
                  ? [{ kind: "scope", scope: "write:organization" }]
                  : [],
            scope_unknown: false,
            scope: forge === "github" ? "delete_repo" : forge === "gitlab" ? "api" : giteaScope,
            restore:
              forge === "github"
                ? "github_ninety_days"
                : forge === "gitlab"
                  ? "gitlab_delayed"
                  : "never",
            not_found: false,
          },
          error: null,
          worker_account: false,
        };
      }),
    // The demo never deletes: every repo stays on its (made-up) forge.
    delete_repos_on_forge: (args) =>
      targets(args).map((t) => ({
        ...t,
        outcome: { result: "deleted", pending: kindOf(t.account) === "gitlab" },
      })),
  };
}
