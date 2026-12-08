import { describe, expect, it } from "vitest";
import { repoNamer, shortRepoName } from "./repoNames";

describe("repoNamer", () => {
  it("keeps the short name of a repository whose name is unique", () => {
    const name = repoNamer(["team-a/api", "team-a/web"]);
    expect(name("team-a/api")).toBe("api");
    expect(shortRepoName("team-a/web")).toBe("web");
  });

  it("names the owner when the same short name exists under another owner", () => {
    const repos = ["team-a/api", "team-b/API", "team-a/web"];
    const name = repoNamer(repos);
    expect(name("team-a/api")).toBe("team-a/api");
    expect(name("team-b/API")).toBe("team-b/API");
    expect(name("team-a/web")).toBe("web");
  });

  it("counts a repository listed twice once", () => {
    const name = repoNamer(["team-a/api", "team-a/api"]);
    expect(name("team-a/api")).toBe("api");
  });

  it("keeps a name without owner as it is", () => {
    expect(repoNamer(["solo"])("solo")).toBe("solo");
  });
});
