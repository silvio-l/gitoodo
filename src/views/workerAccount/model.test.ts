import { describe, expect, it } from "vitest";
import type { WorkerCheck, WorkerHost } from "../../core/workerApi";
import {
  forgeLinks,
  guideSteps,
  lackingRepos,
  separateCandidates,
  verdict,
  webOrigin,
} from "./model";

describe("forgeLinks", () => {
  it("opens the token pages the issue names, per forge", () => {
    expect(forgeLinks("gitea", "https://code.example/").tokens).toBe(
      "https://code.example/user/settings/applications",
    );
    expect(forgeLinks("github", "https://api.github.com").tokens).toBe(
      "https://github.com/settings/tokens?type=beta",
    );
    expect(forgeLinks("gitlab", "https://gitlab.example").tokens).toBe(
      "https://gitlab.example/-/user_settings/personal_access_tokens",
    );
  });

  it("links a missing repo to the page that grants access", () => {
    expect(forgeLinks("gitea", "https://code.example").access("o/r")).toBe(
      "https://code.example/o/r/settings/collaboration",
    );
    expect(forgeLinks("github", "https://github.com").access("o/r")).toBe(
      "https://github.com/o/r/settings/access",
    );
    expect(forgeLinks("gitlab", "https://gitlab.com").access("g/p")).toBe(
      "https://gitlab.com/g/p/-/project_members",
    );
  });

  it("keeps a GitHub Enterprise origin", () => {
    expect(webOrigin("https://ghe.example/")).toBe("https://ghe.example");
    expect(forgeLinks("github", "https://ghe.example").signUp).toBe("https://ghe.example/signup");
  });
});

describe("guideSteps", () => {
  it("names account, access, token and merge in this order, with the forge's own words", () => {
    expect(guideSteps("gitlab").map((s) => s.id)).toEqual(["account", "access", "token", "merge"]);
    expect(guideSteps("github")[1]?.text).toBe("workerAccount.guideAccessGithub");
    expect(guideSteps("gitea")[3]?.text).toBe("workerAccount.guideMergeGitea");
  });
});

const push = {
  right: "push",
  key: "rights.push",
  scopes: [],
  permissions: [],
  role: "write",
  optional: false,
} as const;

describe("verdict", () => {
  const check = (over: Partial<WorkerCheck>): WorkerCheck => ({
    login: "bot",
    missing_scopes: [],
    repos: [],
    ...over,
  });

  it("is fine with every repo writable", () => {
    expect(verdict(check({ repos: [{ repo: "o/r", visible: true, missing: [] }] }))).toBe("ok");
  });

  it("names missing scopes before repos", () => {
    expect(
      verdict(
        check({
          missing_scopes: ["write:repository"],
          repos: [{ repo: "o/r", visible: false, missing: [] }],
        }),
      ),
    ).toBe("scopes");
  });

  it("lists hidden repos and repos lacking a right", () => {
    const c = check({
      repos: [
        { repo: "o/ok", visible: true, missing: [] },
        { repo: "o/hidden", visible: false, missing: [] },
        { repo: "o/read", visible: true, missing: [push] },
      ],
    });
    expect(verdict(c)).toBe("repos");
    expect(lackingRepos(c).map((r) => r.repo)).toEqual(["o/hidden", "o/read"]);
  });
});

describe("separateCandidates", () => {
  it("offers only accounts that are not the person's own", () => {
    const me = { id: "me", label: "Me", login: "alice" };
    const bot = { id: "bot", label: "Bot", login: "alice-bot" };
    const host: WorkerHost = {
      host: "https://code.example",
      base_url: "https://code.example",
      kind: "gitea",
      people: [me],
      repos: [],
      acting: me,
      personal: true,
      candidates: [me, bot],
    };
    expect(separateCandidates(host)).toEqual([bot]);
  });
});
