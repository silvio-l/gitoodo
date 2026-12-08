import { describe, expect, it } from "vitest";
import { repoNameParts } from "./repoNameParts";

describe("repoNameParts", () => {
  it("keeps the last segment of a long name as its tail", () => {
    expect(repoNameParts("customer-portal-backend-service-integration-tests-012")).toEqual([
      "",
      "customer-portal-backend-service-integration-tests",
      "-012",
    ]);
    expect(repoNameParts("fixture-archive/customer-portal-frontend-legacy")).toEqual([
      "fixture-archive/",
      "customer-portal-frontend",
      "-legacy",
    ]);
  });

  it("keeps the owner apart, so the same short name under two owners stays distinguishable", () => {
    const [ownerA, , tailA] = repoNameParts("fixture/customer-portal-frontend-001");
    const [ownerB, , tailB] = repoNameParts("fixture-archive/customer-portal-frontend-001");
    expect(tailA).toBe(tailB);
    expect(ownerA).toBe("fixture/");
    expect(ownerB).toBe("fixture-archive/");
    // A separator in the owner is no tail.
    expect(repoNameParts("team-a/averyveryverylongname")).toEqual([
      "team-a/",
      "averyveryverylo",
      "ngname",
    ]);
  });

  it("keeps the last characters when the last segment is long or missing", () => {
    expect(repoNameParts("averyveryverylongrepositoryname")).toEqual([
      "",
      "averyveryverylongreposito",
      "ryname",
    ]);
    // The last segment "backendservicename" is longer than a tail: the last six characters stay.
    expect(repoNameParts("team/customer-portal-backendservicename")).toEqual([
      "team/",
      "customer-portal-backendservi",
      "cename",
    ]);
  });

  it("leaves a short name whole", () => {
    expect(repoNameParts("api")).toEqual(["", "api", ""]);
    expect(repoNameParts("web-app")).toEqual(["", "web-app", ""]);
    expect(repoNameParts("team-b/api")).toEqual(["team-b/", "api", ""]);
  });

  it("joins back to the name", () => {
    for (const name of ["a/b-c", "owner/some_really_long_name.v2", "x".repeat(40), "/x"]) {
      expect(repoNameParts(name).join("")).toBe(name);
    }
  });
});
