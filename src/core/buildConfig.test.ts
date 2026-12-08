import { describe, expect, it } from "vitest";
import { defaultFeedbackSender } from "./buildConfig";

describe("defaultFeedbackSender", () => {
  it("sends release feedback as gitoodo and dev or test-access feedback as gitoodo-test", () => {
    expect(defaultFeedbackSender(false, false)).toBe("gitoodo");
    expect(defaultFeedbackSender(true, false)).toBe("gitoodo-test");
    expect(defaultFeedbackSender(false, true)).toBe("gitoodo-test");
    expect(defaultFeedbackSender(true, true)).toBe("gitoodo-test");
  });

  it("never picks a website sender", () => {
    for (const dev of [false, true]) {
      for (const testAccess of [false, true]) {
        expect(defaultFeedbackSender(dev, testAccess)).not.toMatch(/^gitoodo-web/);
      }
    }
  });
});
