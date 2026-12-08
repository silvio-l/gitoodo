import { readFileSync } from "node:fs";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { LANGS } from "../../i18n/define";
import { setLanguage, tables } from "../../i18n";
import { demoInquiryDrafted, demoInquiryTranslated } from "../../platform/demo/inquiry";
import { demoReplyDraft } from "../../platform/demo/reply";
import {
  baseLang,
  guessLanguage,
  inquiryLanguage,
  languageHint,
  needsTranslation,
  translationState,
  type Translated,
} from "./replyLanguage";
import { ReplyEditor, ReplyQuote, type ReplyDraftState } from "./ReplyEditor";
import { ReplyTranslated } from "./ReplyTranslated";
import type { ReplyTranslation } from "./useReplyTranslation";

beforeEach(() => {
  setLanguage("de");
});

describe("guessLanguage", () => {
  it("tells the languages inquiries come in apart by their short words", () => {
    expect(
      guessLanguage(
        "Thanks, works now! Two more things: can I set a different hotkey per language? " +
          "And since 2.4 every dictation starts with a space at the beginning of the line.",
      ),
    ).toBe("en");
    expect(
      guessLanguage("Hallo, die Tastenkombination geht nicht mehr, seit ich das Layout wechsle."),
    ).toBe("de");
    expect(
      guessLanguage("Hola, ¿puedo cambiar la tecla para cada idioma? Gracias por la app."),
    ).toBe("es");
    expect(guessLanguage("Bonjour, est-ce que je peux changer le raccourci pour la langue ?")).toBe(
      "fr",
    );
  });

  it("reads other scripts by their letters", () => {
    expect(guessLanguage("مرحبا، هل يمكنني تغيير مفتاح الاختصار لكل لغة؟")).toBe("ar");
    expect(guessLanguage("你好，我可以为每种语言设置不同的快捷键吗？")).toBe("zh");
    expect(guessLanguage("नमस्ते, क्या मैं हर भाषा के लिए अलग हॉटकी रख सकता हूँ?")).toBe("hi");
    expect(guessLanguage("こんにちは、言語ごとにショートカットを変えられますか？")).toBe("ja");
  });

  it("guesses nothing from too little or from code and links alone", () => {
    expect(guessLanguage("")).toBeNull();
    expect(guessLanguage("OK")).toBeNull();
    expect(guessLanguage("https://example.org/issues/12 `npm run build` @lena-k")).toBeNull();
    expect(guessLanguage("```\nconst the = and;\n```")).toBeNull();
  });
});

// A contact form's mail: German labels and footer around a short Russian message.
const FORM = [
  "Neue Nachricht über das Kontaktformular",
  "",
  "Name      Pavel",
  "E-Mail    pavel@example.org",
  "Sprache   Russisch (ru)",
  "Betreff   Frage",
  "Nachricht",
  "",
  "Можно ли перевести запись в текст?",
  "",
  "--",
  "Diese E-Mail wurde über das Kontaktformular gesendet. Bitte antworte direkt an den Absender.",
].join("\n");

describe("the language of an inquiry inside a form", () => {
  it("is the message's script, not the language of the form's labels", () => {
    expect(guessLanguage(FORM.replace("Sprache   Russisch (ru)\n", ""))).toBe("ru");
    expect(guessLanguage("Привет, это тест\nDanke und viele Grüße, das ist die Signatur")).toBe(
      "ru",
    );
  });

  it("is not a name in another script beside a label", () => {
    expect(guessLanguage("Name: Иван Петров\nHallo, die Tastenkombination geht nicht mehr.")).toBe(
      "de",
    );
  });

  it("is the language the form names for the sender first", () => {
    expect(languageHint(FORM)).toBe("ru");
    expect(languageHint("**Language:** Brazilian Portuguese (pt-BR)")).toBe("pt");
    expect(languageHint("Idioma: es")).toBe("es");
    expect(languageHint("Sprache\tFranzösisch (fr)")).toBe("fr");
    // A sentence about a language names none.
    expect(languageHint("Language support for Spanish (es) would be nice")).toBeNull();
    expect(languageHint("Hallo, welche Sprache (de) nutzt ihr?")).toBeNull();
    expect(inquiryLanguage(FORM)).toBe("ru");
    expect(
      inquiryLanguage("Sprache: Spanisch (es)\nHallo, das ist die Nachricht und nicht mehr."),
    ).toBe("es");
    expect(inquiryLanguage("Hallo, die Tastenkombination geht nicht mehr, seit ich wechsle.")).toBe(
      "de",
    );
  });

  it("asks for a translation into German, which the form's labels used to prevent", () => {
    expect(needsTranslation(inquiryLanguage(FORM), "de")).toBe(true);
    expect(needsTranslation(inquiryLanguage(FORM), "ru" as never)).toBe(false);
  });
});

describe("needsTranslation", () => {
  it("offers a translation only for a known language other than the app's", () => {
    expect(needsTranslation("en", "de")).toBe(true);
    expect(needsTranslation("de", "de")).toBe(false);
    expect(needsTranslation(null, "de")).toBe(false);
    expect(needsTranslation("zh", "zh-Hans")).toBe(false);
    expect(needsTranslation("en", "zh-Hans")).toBe(true);
    expect(baseLang("zh-Hans")).toBe("zh");
  });
});

describe("translationState", () => {
  const done: Translated = { source: "Hello there", target: "de", text: "Hallo zusammen" };

  it("is current for the same text and language, also with other outer spaces", () => {
    expect(translationState("Hello there\n", "de", done, false, false)).toBe("fresh");
  });

  it("is stale once the text or the app language changed, instead of translating again", () => {
    expect(translationState("Hello there!", "de", done, false, false)).toBe("stale");
    expect(translationState("Hello there", "es", done, false, false)).toBe("stale");
  });

  it("says when none is made yet, one is being made or it failed", () => {
    expect(translationState("Hello", "de", null, false, false)).toBe("none");
    expect(translationState("Hello", "de", done, true, false)).toBe("busy");
    expect(translationState("Hello", "de", null, false, true)).toBe("failed");
  });
});

const translation = (state: ReplyTranslation["state"], text: string | null) =>
  ({ needed: true, state, text, refresh: () => undefined }) satisfies ReplyTranslation;

describe("the translation panel", () => {
  it("is labelled as a translation, read-only, in the app language", () => {
    const out = renderToStaticMarkup(
      createElement(ReplyTranslated, {
        title: "Anfrage – Übersetzung (Deutsch)",
        lang: "de",
        translation: translation("fresh", "Danke, jetzt klappt es!"),
        testId: "t",
      }),
    );
    expect(out).toContain("Anfrage – Übersetzung (Deutsch)");
    expect(out).toContain('lang="de"');
    expect(out).toContain("Danke, jetzt klappt es!");
    expect(out).not.toContain("<textarea");
    expect(out).not.toContain("contenteditable");
  });

  it("shows a stale translation with 'veraltet – aktualisieren'", () => {
    const out = renderToStaticMarkup(
      createElement(ReplyTranslated, {
        title: "Übersetzung (Deutsch)",
        titleShown: false,
        lang: "de",
        translation: translation("stale", "Alter Text"),
        hint: "Nur zum Verstehen.",
        testId: "t",
      }),
    );
    expect(out).toContain('aria-label="Übersetzung (Deutsch)"');
    expect(out).toContain("Alter Text");
    expect(out).toMatch(/data-testid="t-stale"[^>]*>veraltet</);
    expect(out).toMatch(/data-testid="t-refresh"[^>]*>aktualisieren</);
  });

  it("says when it is being made or failed", () => {
    const busy = renderToStaticMarkup(
      createElement(ReplyTranslated, {
        title: "x",
        lang: "de",
        translation: translation("busy", null),
        testId: "t",
      }),
    );
    expect(busy).toContain('aria-busy="true"');
    expect(busy).toContain("Übersetzt …");
    const failed = renderToStaticMarkup(
      createElement(ReplyTranslated, {
        title: "x",
        lang: "de",
        translation: translation("failed", null),
        testId: "t",
      }),
    );
    expect(failed).toContain("Erneut versuchen");
  });
});

/** The editor's state as the hook hands it, with the AI ready and nothing running. */
function editorState(draft: string, ai: ReplyDraftState["ai"]["state"] = "ready"): ReplyDraftState {
  return {
    ai: { state: ai, consentBusy: false, consentFailed: false, accept: () => undefined },
    draft,
    setDraft: () => undefined,
    instruction: "",
    setInstruction: () => undefined,
    drafting: false,
    error: null,
    written: 0,
    steps: { done: [], current: null },
    since: 0,
    start: () => undefined,
    reset: () => undefined,
  };
}

const editor = (
  draft: string,
  replyLang: string | null,
  testId: string,
  ai: ReplyDraftState["ai"]["state"] = "ready",
) =>
  renderToStaticMarkup(
    createElement(ReplyEditor, {
      state: editorState(draft, ai),
      consentText: "Einmal zustimmen?",
      locked: false,
      busy: false,
      done: false,
      replyLang,
      onDraft: () => undefined,
      testId,
    }),
  );

const ENGLISH =
  "Hi @lena-k,\n\nthanks a lot for the clear report, that helps! We are working on a fix right now.";

describe("the shared reply editor", () => {
  it("shows the reply twice: the original to send and its translation below, each named", () => {
    const out = editor(ENGLISH, "en", "reply");
    expect(out).toContain("Antwort – Original (Englisch)");
    expect(out).toContain("Antwort – Übersetzung (Deutsch)");
    expect(out).toContain("Nur zum Verstehen. Kopiert und gesendet wird das Original.");
    const original = out.indexOf('data-testid="reply-draft"');
    const translated = out.indexOf('data-testid="reply-draft-translation"');
    expect(original).toBeGreaterThan(0);
    expect(translated).toBeGreaterThan(original);
    // The original is the one text field; it carries its own language.
    expect(out.match(/<textarea/g)).toHaveLength(1);
    expect(out).toMatch(/<textarea[^>]*lang="en"/);
  });

  it("shows no translation for a reply in the app language", () => {
    const out = editor(
      "Hallo @lena-k,\n\ndanke für die Meldung, das hilft uns sehr!",
      "en",
      "reply",
    );
    expect(out).toContain(">Antwort</label>");
    expect(out).not.toContain("reply-draft-translation");
  });

  it("takes the reporter's language while the draft is too short to tell", () => {
    expect(editor("Hi,", "ru", "inquiry")).toContain("Antwort – Original (Russisch)");
    expect(editor("", "ru", "inquiry")).not.toContain("inquiry-draft-translation");
  });

  it("translates only with the AI ready, and offers the revision only then", () => {
    const missing = editor(ENGLISH, "en", "reply", "missing");
    expect(missing).not.toContain("reply-draft-translation");
    expect(missing).not.toContain("reply-refine");
    expect(missing).toContain('data-testid="reply-ai-note"');
    const consent = editor(ENGLISH, "en", "reply", "consent");
    expect(consent).toContain("Einmal zustimmen?");
    expect(editor(ENGLISH, "en", "reply")).toContain('data-testid="reply-refine"');
  });

  it("gives both dialogs the same ids under their own prefix", () => {
    const reply = editor(ENGLISH, "en", "reply").replace(/data-testid="reply-/g, "X");
    const inquiry = editor(ENGLISH, "en", "inquiry").replace(/data-testid="inquiry-/g, "X");
    const ids = (html: string) => html.replace(/(id|for)="[^"]*"/g, "");
    expect(ids(reply)).toBe(ids(inquiry));
  });
});

describe("both reply dialogs with a translation", () => {
  const inquiry = readFileSync(new URL("./InquiryDialog.tsx", import.meta.url), "utf8");
  const reply = readFileSync(new URL("./ReplyDialog.tsx", import.meta.url), "utf8");

  it("write the reply in the shared editor, not on their own", () => {
    for (const dialog of [inquiry, reply]) {
      expect(dialog).toContain("<ReplyEditor");
      expect(dialog).toContain("useReplyDraft()");
      expect(dialog).not.toContain("<textarea\n            id={`${ids}-draft`}");
      expect(dialog).not.toContain('"reply-progress"');
    }
  });

  it("copy, mail and post the original, never the translation", () => {
    expect(inquiry).toContain("copyText(draft)");
    expect(inquiry).toContain("mailtoLink(address, subject, draft)");
    expect(inquiry).toContain("inquiryPost(origin.url, draft)");
    expect(reply).toContain("copyText(draft)");
    expect(reply).toContain("mailtoLink(address, subject, draft)");
    expect(reply).toContain("body: draft,");
    for (const dialog of [inquiry, reply]) {
      expect(dialog).not.toMatch(/copyText\([^)]*Tr\b/);
      expect(dialog).not.toMatch(/(copyText|inquiryPost|mailtoLink)\([^)]*\.text\b/);
      expect(dialog).not.toMatch(/body: [^,]*(translation|Tr)\b/);
    }
  });

  it("show the inquiry's translation only where its language differs from the app's", () => {
    expect(inquiry).toContain("requestTr.needed &&");
  });

  it("read the reporter's language and fall back to it for the reply", () => {
    expect(inquiry).toContain("const requestLang = inquiryLanguage(requestText)");
    expect(inquiry).toContain("language: requestLang,");
    expect(inquiry).toContain("replyLang={requestLang}");
    expect(reply).toContain("const reporterLang = inquiryLanguage(report)");
    expect(reply).toContain("replyLang={reporterLang}");
  });

  it("quote what the reply answers in the same shared way", () => {
    for (const dialog of [inquiry, reply]) {
      expect(dialog).toContain("<ReplyQuote");
      expect(dialog).not.toContain("<blockquote");
    }
  });
});

describe("the reporter's report in the issue reply (#1853, #2368)", () => {
  const reply = readFileSync(new URL("./ReplyDialog.tsx", import.meta.url), "utf8");

  it("is the text the AI reads, from the context the core read, with no fetch of its own", () => {
    expect(reply).toContain('const report = source?.text.trim() ?? ""');
    expect(reply).not.toMatch(/\bfetch\(|platform\/platform|\binvoke\(/);
  });

  it("shows the report above the facts and its translation only in another language", () => {
    const quote = reply.indexOf('testId="reply-report"');
    const translation = reply.indexOf('testId="reply-report-translation"');
    const facts = reply.indexOf('className="reply-dialog__facts"');
    expect(quote).toBeGreaterThan(0);
    expect(translation).toBeGreaterThan(quote);
    expect(facts).toBeGreaterThan(translation);
    expect(reply).toContain('report !== "" && reportTr.needed &&');
    expect(reply).toMatch(/useReplyTranslation\(report, reporterLang, app/);
  });

  it("quotes the report read-only, in its own language, with who wrote it", () => {
    const out = renderToStaticMarkup(
      createElement(ReplyQuote, {
        by: "Meldung von @lena-k",
        text: "Тёмная тема плохо читается в боковой панели.",
        lang: "ru",
        testId: "reply-report",
      }),
    );
    expect(out).toContain('data-testid="reply-report"');
    expect(out).toContain("Meldung von @lena-k");
    expect(out).toContain('lang="ru"');
    expect(out).toContain("Тёмная тема");
    expect(out).not.toContain("<textarea");
    expect(out).not.toContain("contenteditable");
  });
});

describe("the reply's texts in one namespace", () => {
  const SHARED = [
    "draftOriginal",
    "draftTranslation",
    "translationHint",
    "translating",
    "translationStale",
    "translationRefresh",
    "translationFailed",
    "translationRetry",
    "reportFrom",
    "reportAnon",
    "reportTranslation",
  ] as const;

  it("lives under reply.* in all six languages, no longer under inquiry.*", () => {
    for (const lang of LANGS) {
      const reply = tables[lang].reply as Readonly<Record<string, unknown>>;
      const inquiry = tables[lang].inquiry as Readonly<Record<string, unknown>>;
      for (const key of SHARED) {
        expect(typeof reply[key], `${lang} reply.${key}`).toBe("string");
        expect(inquiry[key], `${lang} inquiry.${key}`).toBeUndefined();
      }
      expect(inquiry["replyOriginal"]).toBeUndefined();
      expect(inquiry["replyTranslation"]).toBeUndefined();
      expect(String(reply["reportTranslation"])).toContain("{source}");
      expect(String(reply["reportTranslation"])).toContain("{language}");
      expect(String(reply["reportFrom"])).toContain("{author}");
    }
  });
});

describe("the demo's translation", () => {
  it("gives the canned reply back in German and marks anything else", () => {
    const draft = demoInquiryDrafted({
      source: { reporter: "lena-k", text: "x", comments: [], from: "text" },
      template: null,
      previous: null,
      instruction: null,
      subject: null,
      latest: false,
      task_opened: false,
    }).text;
    const german = demoInquiryTranslated(draft, "de").text;
    expect(german.startsWith("Hallo lena-k,")).toBe(true);
    expect(german).toContain("Tastenkombination");
    expect(guessLanguage(german)).toBe("de");
    expect(demoInquiryTranslated("Hola", "es").text).toBe("[es] Hola");
  });

  it("gives the demo issue's report back in German", () => {
    const german = demoInquiryTranslated(
      "Reported by lena-k: in dark mode the sidebar text is grey on grey and barely readable.",
      "de",
    ).text;
    expect(german).toContain("grau auf grau");
    expect(guessLanguage(german)).toBe("de");
  });

  it("also gives the canned reply to an issue's reporter back in German", () => {
    const draft = demoReplyDraft({
      source: { reporter: "lena-k", text: "x", comments: [], from: "origin" },
      facts: { stage: "in_progress", release: null, name_due: false },
      template: "need_info",
      previous: null,
      instruction: null,
    });
    const german = demoInquiryTranslated(draft, "de").text;
    expect(german).toContain("Wir arbeiten gerade an einer Korrektur.");
    expect(german).toContain("Kannst du uns sagen");
    expect(guessLanguage(german)).toBe("de");
  });
});
