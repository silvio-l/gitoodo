import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ShareSource } from "./share";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { reportLinkShared, shareableUrl } = await import("./share");

describe("shareableUrl", () => {
  it("keeps a plain issue URL", () => {
    expect(shareableUrl("https://github.com/o/r/issues/7")).toBe("https://github.com/o/r/issues/7");
  });

  it("drops credentials, query and fragment", () => {
    expect(shareableUrl(" https://user:tok@git.example.com/o/r/issues/7?token=x#c-3 ")).toBe(
      "https://git.example.com/o/r/issues/7",
    );
  });

  it("rejects non-web schemes and garbage", () => {
    expect(shareableUrl("javascript:alert(1)")).toBeNull();
    expect(shareableUrl("file:///etc/passwd")).toBeNull();
    expect(shareableUrl("not a url")).toBeNull();
    expect(shareableUrl("")).toBeNull();
  });
});

describe("link_shared report", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue(undefined);
  });

  it("sends exactly via, source and url (the fields LinkShared accepts)", () => {
    reportLinkShared("copy", "question", "https://github.com/o/r/issues/7");
    expect(invoke).toHaveBeenCalledWith("log_link_shared", {
      report: { via: "copy", source: "question", url: "https://github.com/o/r/issues/7" },
    });
  });

  it("reports board and release rows as their own sources (#712), as the Rust log accepts", () => {
    const rust = readFileSync(
      fileURLToPath(new URL("../../crates/core/src/logging/share.rs", import.meta.url)),
      "utf8",
    );
    const sources: readonly ShareSource[] = ["question", "board", "release"];
    for (const source of sources) {
      expect(rust).toContain(`=> "${source}"`);
      reportLinkShared("copy", source, "https://github.com/o/r/issues/7");
      expect(invoke).toHaveBeenLastCalledWith("log_link_shared", {
        report: { via: "copy", source, url: "https://github.com/o/r/issues/7" },
      });
    }
  });

  it("never throws when the command is unavailable", () => {
    invoke.mockImplementation(() => {
      throw new Error("no tauri");
    });
    expect(() => {
      reportLinkShared("share", "question", "https://x.test/1");
    }).not.toThrow();
  });
});
