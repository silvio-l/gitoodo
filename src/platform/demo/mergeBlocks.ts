// A merge the branch protection refuses in the browser demo (#942): the merge account is missing
// from the merge allowlist of a Forgejo repo. The demo token is an ordinary member, so "Allow the
// merge account" answers as a forge without admin rights would, and the card shows the link.
// `?mergeBlocks=all` adds a refusal no rule explains and a run of server errors (#1880), with the
// forge's own messages; "Try again" marks the card as the dispatcher's entry would.

import type { MergeBlockEntry } from "../../core/api";
import type { CommandArgs } from "../platform";
import { ACCOUNTS, REPOS } from "./data";

/** A forge without admin rights refuses the change (`CmdError::TokenForbidden`). */
class NoAdmin extends Error {
  readonly kind = "token_forbidden";
  readonly missing_scope = null;
}

const repo = REPOS.find((r) => r.account === "demo-forgejo") ?? REPOS[0];

function all(): boolean {
  const search = (globalThis.location as Location | undefined)?.search ?? "";
  return new URLSearchParams(search).get("mergeBlocks") === "all";
}

function entries(): MergeBlockEntry[] {
  if (repo === undefined) return [];
  const web = `${ACCOUNTS.find((a) => a.id === repo.account)?.base_url ?? "https://forge.demo.test"}/${repo.fullName}`;
  const base = {
    account: repo.account,
    repo: repo.fullName,
    since: 0,
    fixed: false,
  };
  const block = {
    forge: "gitea" as const,
    branch: "main",
    rule: "main",
    login: "gitoodo-bot",
    checks: [],
    required_approvals: 0,
    approvals: null,
  };
  const list: MergeBlockEntry[] = [
    {
      ...base,
      pull: 42,
      issue: 41,
      block: {
        ...block,
        cause: "merge_allowlist",
        fixable: true,
        settings_url: `${web}/settings/branches/edit?rule_name=main`,
      },
    },
  ];
  if (all()) {
    list.push(
      {
        ...base,
        pull: 57,
        issue: 56,
        block: {
          ...block,
          cause: "unknown",
          fixable: false,
          settings_url: `${web}/settings/branches/edit?rule_name=main`,
          message: "User not allowed to merge PR",
          fine: ["allowlist", "checks", "approvals", "up_to_date"],
          pull_url: `${web}/pulls/57`,
        },
      },
      {
        ...base,
        pull: 63,
        issue: 60,
        block: {
          ...block,
          cause: "server",
          rule: null,
          fixable: false,
          settings_url: `${web}/settings/branches`,
          message: "squash merge of the pull request failed",
          pull_url: `${web}/pulls/63`,
        },
      },
    );
  }
  if (all()) {
    list.push({
      ...base,
      pull: 71,
      issue: 70,
      block: {
        ...block,
        cause: "promise",
        rule: null,
        login: "",
        fixable: false,
        settings_url: "",
        pull_url: `${web}/pulls/71`,
        head: "5f3c9a1",
        promises: [{ promise: "Tokens never reach the logs.", unmet: "not_run" }],
      },
    });
  }
  return list;
}

/** Pull requests "Try again" was asked for in this page. */
const retried = new Set<number>();

function current(): MergeBlockEntry[] {
  return entries().map((e) => (retried.has(e.pull) ? { ...e, retry: true } : e));
}

function asked(args: CommandArgs): MergeBlockEntry[] {
  const pull = args["pull"];
  if (typeof pull === "number") retried.add(pull);
  return current();
}

export const mergeBlockHandlers: Readonly<Record<string, (args: CommandArgs) => unknown>> = {
  merge_blocks: () => current(),
  merge_block_fix: () => {
    throw new NoAdmin("no admin rights");
  },
  merge_block_promise_rerun: (args: CommandArgs) => asked(args),
  merge_block_promise_waive: (args: CommandArgs) => asked(args),
  merge_block_retry: (args: CommandArgs) => {
    const pull = args["pull"];
    if (typeof pull === "number") retried.add(pull);
    return current();
  },
};
