import { beforeEach, describe, expect, it } from "vitest";
import type { InquiryContext } from "../../core/replyApi";
import { setLanguage } from "../../i18n";
import {
  DEMO_INQUIRY_LINK,
  demoInquiryDrafted,
  demoInquiryRead,
} from "../../platform/demo/inquiry";
import {
  MAX_QUOTE,
  answeredText,
  inquiryOutput,
  quoted,
  replySubject,
  taskSeed,
} from "./inquiryModel";

beforeEach(() => {
  setLanguage("en");
});

const forge = (poster: boolean): InquiryContext => {
  const read = demoInquiryRead(DEMO_INQUIRY_LINK);
  const target = read.target;
  if (target === null) throw new Error("no target");
  return {
    ...read,
    target: {
      ...target,
      poster: poster ? { account: "a", label: "A", login: "me", kind: "github" } : null,
    },
  };
};

describe("inquiryOutput", () => {
  it("posts where an account reaches the link, else copies and opens it", () => {
    expect(inquiryOutput(forge(true))).toBe("post");
    expect(inquiryOutput(forge(false))).toBe("copy_open");
  });

  it("opens the mail program for an e-mail with an address", () => {
    const mail = demoInquiryRead("From: Ana Lopez <ana@example.org>\nSubject: Hotkeys\n\nHello");
    expect(mail.kind).toBe("mail");
    expect(inquiryOutput(mail)).toBe("mail");
  });

  it("copies any other text", () => {
    expect(inquiryOutput(demoInquiryRead("Can I change the hotkey?"))).toBe("copy");
  });
});

describe("answeredText", () => {
  it("answers the newest comment when it is the inquiry", () => {
    const context = forge(true);
    expect(answeredText(context, true).author).toBe("lena-k");
    expect(answeredText(context, true).text).toContain("hotkey per language");
  });

  it("answers the opening text otherwise", () => {
    const context = forge(true);
    expect(answeredText(context, false).text).toContain("keyboard layout");
  });
});

describe("taskSeed", () => {
  it("carries the source, the quote, the reporter and the machine-read origin of a link", () => {
    const seed = taskSeed(forge(true), true);
    expect(seed).toContain("From an inquiry in the thread");
    expect(seed).toContain("> Thanks, works now!");
    expect(seed).toContain("Reported externally by lena-k.");
    expect(seed).toContain(`Extern: ${DEMO_INQUIRY_LINK}`);
  });

  it("names an e-mail sender and the mailto origin, never the address in the reporter line", () => {
    const seed = taskSeed(
      demoInquiryRead("From: Ana Lopez <ana@example.org>\nSubject: Hotkeys\n\nHello there"),
      false,
    );
    expect(seed).toContain("Reported externally by Ana Lopez.");
    expect(seed).toContain("Extern: mailto:ana@example.org");
  });

  it("has no origin for plain text", () => {
    const seed = taskSeed(demoInquiryRead("A space at the start of each line"), false);
    expect(seed).not.toContain("Extern:");
    expect(seed).toContain("> A space at the start of each line");
  });

  it("follows the app language", () => {
    setLanguage("de");
    expect(taskSeed(forge(true), true)).toContain("Extern gemeldet von lena-k.");
  });
});

describe("quoted", () => {
  it("quotes every line and cuts long text", () => {
    expect(quoted("a\n\nb")).toBe("> a\n>\n> b");
    const long = quoted("x".repeat(MAX_QUOTE + 50));
    expect(long.length).toBeLessThanOrEqual(MAX_QUOTE + 2);
    expect(long.endsWith("…")).toBe(true);
  });
});

describe("replySubject", () => {
  it("prefixes Re: once", () => {
    expect(replySubject("Hotkeys")).toBe("Re: Hotkeys");
    expect(replySubject("AW: Hotkeys")).toBe("AW: Hotkeys");
    expect(replySubject("  ")).toBe("");
    expect(replySubject(null)).toBe("");
  });
});

describe("the demo", () => {
  it("drafts a reply to the newest comment that answers both points", () => {
    const context = forge(true);
    const draft = demoInquiryDrafted({
      source: context.source,
      template: "info",
      previous: null,
      instruction: null,
      subject: null,
      latest: true,
      task_opened: false,
    });
    expect(draft.text.startsWith("Hi @lena-k,")).toBe(true);
    expect(draft.text).toContain("hotkey per language");
    expect(draft.text).toContain("leading space");
    expect(draft.subject).toBeNull();
  });
});
