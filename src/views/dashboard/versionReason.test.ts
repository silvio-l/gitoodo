import { afterEach, describe, expect, it } from "vitest";

import { setLanguage } from "../../i18n";
import { failureDetail, issueList, suggestionView, versionReason } from "./versionReason";

/** Drops the bidi isolates `t` and the issue list put around inserted values. */
const plain = (text: string) => text.replace(/[\u2066-\u2069]/gu, "");

describe("the reason of a version suggestion (#1142, rule 7)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("names the part and the issues that raise it", () => {
    setLanguage("en");
    expect(
      plain(
        versionReason({
          kind: "raised",
          part: "minor",
          applied: "minor",
          issues: [12, 15],
          below_one: false,
        }),
      ),
    ).toBe("Minor goes up because of #12, #15.");
    setLanguage("de");
    expect(
      plain(
        versionReason({
          kind: "raised",
          part: "patch",
          applied: "patch",
          issues: [],
          below_one: false,
        }),
      ),
    ).toBe("Patch steigt; kein Issue verlangt mehr.");
  });

  it("says why a breaking change raised less than major", () => {
    setLanguage("en");
    expect(
      plain(
        versionReason({
          kind: "raised",
          part: "major",
          applied: "minor",
          issues: [3],
          below_one: true,
        }),
      ),
    ).toBe("Minor goes up because of #3. Before 1.0 a breaking change raises only Minor.");
    expect(
      plain(
        versionReason({
          kind: "raised",
          part: "major",
          applied: "minor",
          issues: [3],
          below_one: false,
        }),
      ),
    ).toBe("Minor goes up because of #3. The pattern has no field for Major.");
  });

  it("cuts a long issue list", () => {
    expect(issueList([1, 2, 3, 4, 5, 6, 7])).toBe("\u2066#1, #2, #3, #4, #5, …\u2069");
    expect(plain(issueList([1, 2, 3, 4, 5, 6, 7]))).toBe("#1, #2, #3, #4, #5, …");
    expect(plain(issueList([9]))).toBe("#9");
  });

  it("writes the other schemes' reasons", () => {
    setLanguage("en");
    expect(versionReason({ kind: "first" })).toBe("First release of this repository.");
    expect(versionReason({ kind: "counted" })).toBe("Next build number.");
    expect(versionReason({ kind: "calendar", same_period: true })).toBe(
      "Next version in this period.",
    );
    expect(versionReason({ kind: "script" })).toBe("Printed by the repository's version script.");
  });

  it("never ends silently: a failed suggestion says why and what to do", () => {
    setLanguage("en");
    expect(
      suggestionView({
        outcome: "failed",
        failure: { kind: "script_not_run", message: "no local checkout" },
      }),
    ).toEqual({
      state: "failed",
      text: "No version suggestion: The version script cannot run here; a local copy of the repository is missing. Enter the version yourself.",
      detail: "no local checkout",
      script: false,
    });
    expect(suggestionView(null)).toEqual({
      state: "failed",
      text: "No version suggestion: The forge could not be reached. Enter the version yourself.",
      detail: "",
      script: false,
    });
    // An unknown kind from a newer core still explains itself.
    const other = { kind: "other", message: "new" } as unknown as {
      kind: "conflict";
      message: string;
    };
    expect(suggestionView({ outcome: "failed", failure: other }).state).toBe("failed");
  });

  it("shows a failed script's message, stdout and stderr, never a version", () => {
    setLanguage("en");
    const view = suggestionView({
      outcome: "failed",
      failure: {
        kind: "script",
        message: "the script exited with status 2",
        stdout: "v1.2\nv1.3\n",
        stderr: "warning: dirty tree\n",
      },
    });
    expect(view).toEqual({
      state: "failed",
      text: "No version suggestion: The version script failed. Enter the version yourself.",
      detail:
        "the script exited with status 2\n\nstdout:\nv1.2\nv1.3\n\nstderr:\nwarning: dirty tree",
      script: true,
    });
    expect("version" in view).toBe(false);
    expect(
      failureDetail({
        kind: "config",
        problems: [{ message: "unknown part" }, { message: "empty pattern" }],
      }),
    ).toBe("unknown part\nempty pattern");
    expect(failureDetail({ kind: "script", message: "timed out", stdout: " ", stderr: "" })).toBe(
      "timed out",
    );
  });

  it("hands the version and its reason to the dialog", () => {
    setLanguage("en");
    expect(
      suggestionView({
        outcome: "suggested",
        suggestion: { version: "v1.5.0", summary: "", basis: { kind: "first" } },
      }),
    ).toEqual({
      state: "suggested",
      version: "v1.5.0",
      reason: "First release of this repository.",
      log: "",
    });
    expect(
      suggestionView({
        outcome: "suggested",
        suggestion: {
          version: "v1.5.0",
          summary: "",
          basis: { kind: "script" },
          last: { version: "v1.4.2", origin: "tag" },
          script_log: "read 3 tags\n",
        },
      }),
    ).toEqual({
      state: "suggested",
      version: "v1.5.0",
      reason: "Printed by the repository's version script. Based on v1.4.2.",
      log: "read 3 tags",
    });
  });
});
