import { describe, expect, it } from "vitest";
import { sameControl, testIdSelector } from "./sameControl";

describe("testIdSelector", () => {
  it("keeps the slashes and colons of a row's ID", () => {
    expect(testIdSelector("sidebar-repo-acc-fixture/fixture/scale-004")).toBe(
      '[data-testid="sidebar-repo-acc-fixture/fixture/scale-004"]',
    );
  });

  it("escapes quotes and backslashes", () => {
    expect(testIdSelector('a"b\\c')).toBe('[data-testid="a\\"b\\\\c"]');
  });
});

describe("sameControl", () => {
  const gone = (testid?: string) =>
    ({ dataset: testid === undefined ? {} : { testid } }) as HTMLElement;

  it("finds the successor by the gone control's test ID", () => {
    const successor = {} as HTMLElement;
    const asked: string[] = [];
    const root = {
      querySelector: (selector: string) => {
        asked.push(selector);
        return successor;
      },
    } as unknown as ParentNode;
    expect(sameControl(gone("sidebar-repo-acc-a/b"), root)).toBe(successor);
    expect(asked).toEqual(['[data-testid="sidebar-repo-acc-a/b"]']);
  });

  it("has nothing for a control without a test ID", () => {
    const root = {
      querySelector: () => {
        throw new Error("not asked");
      },
    } as unknown as ParentNode;
    expect(sameControl(gone(), root)).toBeNull();
    expect(sameControl(gone(""), root)).toBeNull();
  });
});
