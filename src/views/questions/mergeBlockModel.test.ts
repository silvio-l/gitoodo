import { describe, expect, it } from "vitest";
import type { MergeBlockCause, MergeBlockEntry } from "../../core/api";
import { t } from "../../i18n";
import {
  blockKey,
  canAllow,
  canRetry,
  causeLine,
  fineLines,
  fixFailure,
  guidanceLines,
  guideLabel,
  guideUrl,
  hintLine,
  inSettings,
  linksSetting,
  messageLine,
  opensPull,
  promiseActions,
  opensSetup,
  promiseLines,
  pullUrl,
  retryTexts,
  shownBlocks,
  triedLine,
} from "./mergeBlockModel";

function entry(
  cause: MergeBlockCause,
  more: Partial<MergeBlockEntry["block"]> = {},
): MergeBlockEntry {
  return {
    account: "acc",
    repo: "acme/app",
    pull: 6,
    issue: 5,
    since: 0,
    fixed: false,
    block: {
      cause,
      forge: "gitea",
      branch: "dev",
      rule: "dev",
      login: "gitoodo-bot",
      checks: ["ci / test"],
      required_approvals: 2,
      approvals: 1,
      fixable: cause === "merge_allowlist",
      settings_url: "https://forge.example/acme/app/settings/branches/edit?rule_name=dev",
      ...more,
    },
  };
}

describe("merge blocks (#942)", () => {
  it("reads a block as the core sends it, without its empty fields", () => {
    // The core leaves out an empty `checks`, `rule` and approval counts (skip_serializing_if).
    const wire = JSON.parse(
      JSON.stringify({
        ...entry("merge_allowlist"),
        block: {
          cause: "merge_allowlist",
          forge: "gitea",
          branch: "dev",
          login: "gitoodo-bot",
          fixable: true,
          settings_url: "https://forge.example/acme/app/settings/branches",
        },
      }),
    ) as MergeBlockEntry;
    for (const line of [causeLine(wire), hintLine(wire)]) {
      expect(line.vars["checks"]).toBe("");
      expect(line.vars["rule"]).toBe("dev");
      expect(line.vars["required"]).toBe("0");
    }
  });

  it("shows only causes in the settings", () => {
    const all = (
      [
        "merge_allowlist",
        "check_missing",
        "check_not_run",
        "check_failing",
        "approvals",
        "outdated",
        "unknown",
        "unreadable",
        "server",
      ] as const
    ).map((c) => entry(c));
    expect(shownBlocks(all).map((e) => e.block.cause)).toEqual([
      "merge_allowlist",
      "check_missing",
      "check_not_run",
      "approvals",
      "unknown",
      "unreadable",
      "server",
    ]);
    // Only a setting that refuses every merge stops the attempts ("quiet" line).
    expect(all.filter(inSettings).map((e) => e.block.cause)).toEqual([
      "merge_allowlist",
      "check_missing",
      "approvals",
    ]);
  });

  it("names the cause with its entry", () => {
    const allow = causeLine(entry("merge_allowlist"));
    expect(t(allow.key, allow.vars)).toContain("gitoodo-bot");
    const checks = causeLine(entry("check_missing"));
    expect(t(checks.key, checks.vars)).toContain("ci / test");
    const approvals = causeLine(entry("approvals"));
    expect(approvals.vars).toMatchObject({ required: "2", approvals: "1" });
    expect(causeLine(entry("unreadable")).key).toBe("mergeBlocks.causeUnreadable");
    expect(causeLine(entry("unreadable", { forge: "gitlab" })).key).toBe(
      "mergeBlocks.causeNotChecked",
    );
    expect(hintLine(entry("merge_allowlist", { rule: null })).vars["rule"]).toBe("dev");
  });

  it("offers the one action only where it works", () => {
    expect(canAllow(entry("merge_allowlist"))).toBe(true);
    expect(canAllow(entry("merge_allowlist", { fixable: false }))).toBe(false);
    expect(canAllow({ ...entry("merge_allowlist"), fixed: true })).toBe(false);
    expect(canAllow(entry("approvals"))).toBe(false);
  });

  it("tells missing admin rights from other failures", () => {
    expect(fixFailure({ kind: "token_forbidden", message: "" })).toBe("mergeBlocks.noAdmin");
    expect(fixFailure({ kind: "forge_failure", message: "" })).toBe("mergeBlocks.failed");
    expect(fixFailure(new Error("x"))).toBe("mergeBlocks.failed");
  });

  it("links the guide and keys each card", () => {
    expect(guideUrl("https://gitoodo.com/docs/")).toBe(
      "https://gitoodo.com/docs/dev/branch-rules/",
    );
    expect(guideUrl("https://h.example/docs")).toBe("https://h.example/docs/dev/branch-rules/");
    expect(blockKey(entry("approvals"))).toBe("acc|acme/app|6");
  });

  // #1880: the whispaste card said only "check the rule". Now it says what was found fine, quotes
  // the forge and gives a step a person can do.
  it("makes an unexplained refusal actionable", () => {
    const unknown = entry("unknown", {
      fine: ["allowlist", "checks", "approvals", "up_to_date"],
      message: "Please try again later",
      pull_url: "https://forge.example/acme/app/pulls/6",
    });
    const fine = fineLines(unknown).map((l) => t(l.key, l.vars));
    expect(fine).toEqual([
      t("mergeBlocks.fineAllowlist", { login: "gitoodo-bot" }),
      t("mergeBlocks.fineChecks"),
      t("mergeBlocks.fineApprovals"),
      t("mergeBlocks.fineUpToDate", { branch: "dev" }),
    ]);
    expect(fine[0]).toContain("gitoodo-bot");
    const message = messageLine(unknown);
    expect(message && t(message.key, message.vars)).toContain("Please try again later");
    expect(hintLine(unknown).key).toBe("mergeBlocks.hintUnknown");
    expect(t(hintLine(unknown).key)).not.toContain(t("mergeBlocks.hintRule", { branch: "dev" }));
    expect(canRetry(unknown)).toBe(true);
    expect(pullUrl(unknown)).toBe("https://forge.example/acme/app/pulls/6");
    // An unknown item from a newer core is left out; an entry from before has no list or link.
    const newer = entry("unknown", { fine: ["checks", "later" as "checks"] });
    expect(fineLines(newer)).toHaveLength(1);
    expect(fineLines(entry("unknown"))).toEqual([]);
    expect(pullUrl(entry("unknown"))).toBeNull();
    expect(messageLine(entry("unknown"))?.key).toBe("mergeBlocks.forgeSaysNothing");
  });

  it("explains a run of server errors with the forge's message", () => {
    const server = entry("server", {
      message: "squash merge failed",
      pull_url: "https://forge.example/acme/app/pulls/6",
    });
    expect(causeLine(server).key).toBe("mergeBlocks.causeServer");
    expect(hintLine(server).key).toBe("mergeBlocks.hintServer");
    const message = messageLine(server);
    expect(message && t(message.key, message.vars)).toContain("squash merge failed");
    expect(canRetry(server)).toBe(true);
    expect(linksSetting(server)).toBe(false);
    expect(fineLines(server)).toEqual([]);
    // Settings causes keep their texts and links.
    expect(messageLine(entry("approvals"))).toBeNull();
    expect(canRetry(entry("merge_allowlist"))).toBe(false);
    expect(linksSetting(entry("unreadable"))).toBe(true);
    expect(hintLine(entry("unreadable")).key).toBe("mergeBlocks.hintRule");
  });

  // A required check that ran on `dev` and other PRs but skipped one head was shown as "never
  // reports" with the advice to remove it. Now that card names what Gitoodo tried and offers to
  // start the check again; it never advises removing the check or links the setting.
  it("treats a check that did not run for the head as no setting", () => {
    const notRun = entry("check_not_run", {
      checks: ["gate/nas"],
      reruns: 2,
      pull_url: "https://forge.example/acme/app/pulls/6",
    });
    expect(inSettings(notRun)).toBe(false);
    expect(linksSetting(notRun)).toBe(false);
    expect(opensSetup(notRun)).toBe(false);
    expect(canRetry(notRun)).toBe(true);
    expect(retryTexts(notRun)).toEqual({
      label: "mergeBlocks.rerun",
      requested: "mergeBlocks.rerunRequested",
    });
    expect(retryTexts(entry("server")).label).toBe("mergeBlocks.retry");
    expect(guidanceLines(notRun)).toEqual([]);
    const cause = causeLine(notRun);
    expect(cause.key).toBe("mergeBlocks.causeCheckNotRun");
    expect(t(cause.key, cause.vars)).toContain("gate/nas");
    const tried = triedLine(notRun);
    expect(tried && t(tried.key, tried.vars)).toContain("2");
    expect(triedLine(entry("check_not_run", { rerun_failed: true }))?.key).toBe(
      "mergeBlocks.notRunFailed",
    );
    expect(triedLine(entry("check_not_run"))).toBeNull();
    expect(triedLine(entry("check_missing"))).toBeNull();
    expect(hintLine(notRun).key).toBe("mergeBlocks.hintCheckNotRun");
  });

  it("names a branch older than the workflow as the cause", () => {
    const behind = entry("check_not_run", { checks: ["gate"], behind: true });
    const cause = causeLine(behind);
    expect(cause.key).toBe("mergeBlocks.causeCheckBehind");
    expect(t(cause.key, cause.vars)).toContain("gate");
    expect(hintLine(behind).key).toBe("mergeBlocks.hintCheckBehind");
  });

  it("explains a check that reports nowhere and leads to the setup check", () => {
    const looked = entry("check_missing", { looked_elsewhere: true });
    expect(causeLine(looked).key).toBe("mergeBlocks.causeCheckMissing");
    // Without a look elsewhere it does not claim "nowhere".
    expect(causeLine(entry("check_missing")).key).toBe("mergeBlocks.causeCheckMissingUnseen");
    expect(guidanceLines(looked).map((l) => l.key)).toEqual([
      "mergeBlocks.missingWhat",
      "mergeBlocks.missingChoices",
      "mergeBlocks.missingChoiceReport",
      "mergeBlocks.missingChoiceDrop",
    ]);
    expect(t("mergeBlocks.missingChoiceDrop", { checks: "lint", branch: "dev" })).toContain("lint");
    expect(opensSetup(looked)).toBe(true);
    expect(linksSetting(looked)).toBe(true);
    expect(guidanceLines(entry("approvals"))).toEqual([]);
  });
});

describe("merge held for promises (#2349)", () => {
  const held = entry("promise", {
    checks: ["Tokens stay out of logs"],
    settings_url: "",
    pull_url: "https://forge.example/acme/app/pulls/6",
    promises: [
      { promise: "Tokens stay out of logs", unmet: "failed" },
      { promise: "All texts in six languages", unmet: "not_run" },
    ],
  });

  it("offers the two one-click actions only with a known head commit (#3003)", () => {
    expect(promiseActions(held)).toBe(false);
    expect(promiseActions({ ...held, block: { ...held.block, head: "5f3c9a1" } })).toBe(true);
    expect(promiseActions(entry("unknown", { head: "5f3c9a1" }))).toBe(false);
    for (const key of ["mergeBlocks.promiseRerun", "mergeBlocks.promiseWaive"] as const) {
      expect(t(key)).not.toBe(key);
    }
  });

  it("names each promise with why it holds the merge", () => {
    expect(causeLine(held).key).toBe("mergeBlocks.causePromise");
    expect(hintLine(held).key).toBe("mergeBlocks.hintPromise");
    expect(promiseLines(held).map((l) => t(l.key, l.vars))).toEqual([
      t("mergeBlocks.promiseFailed", { promise: "Tokens stay out of logs" }),
      t("mergeBlocks.promiseNotRun", { promise: "All texts in six languages" }),
    ]);
    expect(promiseLines(entry("check_failing"))).toEqual([]);
  });

  it("opens the pull request and the promises guide, no forge setting", () => {
    expect(linksSetting(held)).toBe(false);
    expect(canAllow(held)).toBe(false);
    expect(opensPull(held)).toBe(true);
    expect(guideUrl("https://gitoodo.com/docs/", held)).toBe(
      "https://gitoodo.com/docs/dev/promises/",
    );
    expect(guideLabel(held)).toBe("mergeBlocks.guidePromises");
    expect(guideLabel(entry("approvals"))).toBe("mergeBlocks.guide");
  });
});
