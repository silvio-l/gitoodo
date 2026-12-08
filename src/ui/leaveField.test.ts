import { describe, expect, it } from "vitest";
import { leaveTarget } from "./leaveField";

describe("leaveTarget", () => {
  it("takes the control before the field, as Shift+Tab would", () => {
    expect(leaveTarget(["other", "text", "explain"], "text")).toBe("other");
  });

  it("takes the control after the field when it is the first one", () => {
    expect(leaveTarget(["text", "send"], "text")).toBe("send");
  });

  it("keeps the focus in a field that is the only control", () => {
    expect(leaveTarget(["text"], "text")).toBeNull();
  });

  it("does nothing for a field outside the Tab order", () => {
    expect(leaveTarget(["a", "b"], "text")).toBeNull();
  });
});
