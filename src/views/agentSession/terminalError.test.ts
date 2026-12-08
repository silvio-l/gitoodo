import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { terminalErrorText } from "./AgentSessionDialog";

describe("terminalErrorText (#1645)", () => {
  const refused = (reason: string) => ({ kind: "agent", reason });

  it("names the cause the person can act on", () => {
    expect(terminalErrorText(refused("no_local_copy"))).toBe(t("agentSession.errNoLocalCopy"));
    expect(terminalErrorText(refused("worktree_failed"))).toBe(t("agentSession.errWorktree"));
    expect(terminalErrorText(refused("no_target_branch"))).toBe(
      t("agentSession.errNoTargetBranch"),
    );
    expect(terminalErrorText(refused("no_host"))).toBe(t("ownSession.errNoHost"));
    expect(terminalErrorText(refused("agent_missing"))).toBe(t("ownSession.errNoShell"));
  });

  it("says only that it failed for anything else", () => {
    expect(terminalErrorText(refused("spawn_failed"))).toBe(t("ownSession.terminalFailed"));
    expect(terminalErrorText(new Error("boom"))).toBe(t("ownSession.terminalFailed"));
  });
});
