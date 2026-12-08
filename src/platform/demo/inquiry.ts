// A reply to any inquiry in the demo (#2368): the pasted text is told apart the way the core does
// it in short (an e-mail header, the link of an issue or pull request, any text), a github.com
// link "reads" a sample thread (a long closed issue with a new comment that asks two things), the
// draft shows the live research steps and answers with a canned text, and a post only lands in
// the demo's memory. Nothing leaves the browser. Paste `DEMO_INQUIRY_LINK` (or any github.com
// issue link) to see the whole flow.

import type { InquiryContext, InquiryRequest, ReplyDraft, ReplyTarget } from "../../core/replyApi";

/** The demo GitHub account stands in for one on github.com; other hosts have no account. */
const POSTER = {
  account: "demo-github",
  label: "GitHub (demo)",
  login: "alex-dev",
  kind: "github",
} as const;

/** The sample inquiry of the browser demo: a new comment under a closed issue. */
export const DEMO_INQUIRY_LINK = "https://github.com/demo-org/voice-notes/issues/161";

const ITEM = /https?:\/\/[^\s/]+\/[^\s]+?\/(?:-\/)?(issues|pulls?|merge_requests)\/(\d+)/i;
const HEADER = /^\s*(from|von|de|absender|remitente|sender)\s*:\s*(.*)$/i;
const SUBJECT = /^\s*(subject|betreff|asunto)\s*:\s*(.*)$/i;
const OTHER = /^\s*(to|an|para|cc|date|datum|fecha|sent|gesendet)\s*:/i;
const ADDRESS = /[\w.+-]+@[\w-]+(?:\.[\w-]+)+/;

/** The sample thread a github.com link reads: the closed report, the answer, the new question. */
function sampleThread(url: string, number: number): InquiryContext {
  const parsed = new URL(url);
  const path = parsed.pathname.replace(/\/(-\/)?(issues|pulls?|merge_requests)\/\d+$/, "").slice(1);
  const target: ReplyTarget = {
    origin: {
      url,
      web: parsed.origin,
      path,
      number,
      gitlab: false,
      reporter: "lena-k",
      found: "extern_line",
      pull: /\/pulls?\//.test(url),
    },
    same_issue: false,
    poster: parsed.host === "github.com" ? POSTER : null,
  };
  return {
    kind: "forge",
    target,
    source: {
      reporter: "lena-k",
      text: "The hotkey stops working after switching the keyboard layout.",
      comments: [
        { author: "alex-dev", body: "Fixed in 2.3, thanks for the report!" },
        {
          author: "lena-k",
          body:
            "Thanks, works now! Two more things: can I set a different hotkey per language? " +
            "And since 2.4 every dictation starts with a space at the beginning of the line.",
        },
      ],
      from: target.poster === null ? "pasted" : "origin",
    },
    subject: null,
    latest: true,
    read_error: null,
    same_repo: false,
  };
}

/** What `inquiry_read` finds in the pasted text. */
export function demoInquiryRead(input: string): InquiryContext {
  const lines = input.replace(/\r\n/g, "\n").split("\n");
  const head = lines.slice(0, 15);
  const from = head.map((l) => HEADER.exec(l)?.[2]).find((v) => v !== undefined);
  const address = from === undefined ? undefined : ADDRESS.exec(from)?.[0];
  if (address !== undefined) {
    const name =
      from
        ?.replace(/<[^>]*>|\S+@\S+/g, "")
        .replace(/["()]/g, "")
        .trim() ?? "";
    const subject = head.map((l) => SUBJECT.exec(l)?.[2]?.trim()).find((v) => v !== undefined);
    const text = lines
      .filter((l) => !HEADER.test(l) && !SUBJECT.test(l) && !OTHER.test(l))
      .join("\n")
      .replace(new RegExp(ADDRESS.source, "g"), "[removed]")
      .trim();
    return {
      kind: "mail",
      target: {
        origin: {
          url: `mailto:${address}`,
          web: "",
          path: "",
          number: 0,
          gitlab: false,
          reporter: name === "" ? address : name,
          found: "email",
          email: address,
        },
        same_issue: false,
        poster: null,
      },
      source: { reporter: name === "" ? null : name, text, comments: [], from: "mail" },
      subject: subject ?? null,
      latest: false,
      read_error: null,
      same_repo: false,
    };
  }
  const item = ITEM.exec(input);
  if (item !== null) return sampleThread(item[0], Number(item[2]));
  return {
    kind: "text",
    target: null,
    source: { reporter: null, text: input.trim(), comments: [], from: "text" },
    subject: null,
    latest: false,
    read_error: null,
    same_repo: false,
  };
}

/** The demo has no AI: a canned reply that answers both points of the sample thread. */
export function demoInquiryDrafted(request: InquiryRequest): ReplyDraft {
  const source = request.source;
  const mail = source.from === "mail";
  const last = request.latest ? source.comments[source.comments.length - 1] : undefined;
  const name = last?.author ?? source.reporter;
  const hello =
    name === null || name === ""
      ? "Hi,"
      : mail || source.from === "text"
        ? `Hi ${name},`
        : `Hi @${name},`;
  const short = request.instruction?.toLowerCase().includes("short") === true;
  const task = request.task_opened
    ? " We have taken the leading space on our list and will look at it."
    : " The leading space comes from a change in 2.4; a fix is planned for 2.5.";
  const text = short
    ? `${hello}\n\none hotkey per language is not possible yet.${task}`
    : `${hello}\n\ngood to hear the hotkey works again! A separate hotkey per language is not ` +
      `possible yet; it is an open request and not planned for a release so far.${task}\n\n` +
      "Until then, a dictation that starts mid-line is not affected.";
  return {
    text: text + "\n\nBest regards,\nThe project team",
    subject: mail ? `Re: ${request.subject?.trim() ?? "your question"}` : null,
  };
}

/** German for the sentences of the sample thread and the canned replies. */
const GERMAN: readonly (readonly [string, string])[] = [
  ["Best regards,\nThe project team", "Viele Grüße\nDas Projektteam"],
  [
    "The hotkey stops working after switching the keyboard layout.",
    "Die Tastenkombination funktioniert nach dem Wechsel des Tastaturlayouts nicht mehr.",
  ],
  [
    "Thanks, works now! Two more things: can I set a different hotkey per language? And since " +
      "2.4 every dictation starts with a space at the beginning of the line.",
    "Danke, jetzt klappt es! Noch zwei Dinge: Kann ich pro Sprache eine andere " +
      "Tastenkombination festlegen? Und seit 2.4 beginnt jedes Diktat mit einem Leerzeichen am " +
      "Zeilenanfang.",
  ],
  [
    "good to hear the hotkey works again!",
    "schön zu hören, dass die Tastenkombination wieder funktioniert!",
  ],
  [
    "A separate hotkey per language is not possible yet; it is an open request and not planned " +
      "for a release so far.",
    "Eine eigene Tastenkombination pro Sprache ist noch nicht möglich; das ist ein offener " +
      "Wunsch und bisher für kein Release geplant.",
  ],
  [
    "one hotkey per language is not possible yet.",
    "eine Tastenkombination pro Sprache ist noch nicht möglich.",
  ],
  [
    "The leading space comes from a change in 2.4; a fix is planned for 2.5.",
    "Das Leerzeichen am Zeilenanfang kommt von einer Änderung in 2.4; eine Korrektur ist für " +
      "2.5 geplant.",
  ],
  [
    "We have taken the leading space on our list and will look at it.",
    "Wir haben das Leerzeichen am Zeilenanfang auf unsere Liste gesetzt und schauen es uns an.",
  ],
  [
    "Until then, a dictation that starts mid-line is not affected.",
    "Bis dahin ist ein Diktat, das mitten in der Zeile beginnt, nicht betroffen.",
  ],
  // The reports of the demo's externally reported issues (demo/data.ts), shown above the reply.
  [
    "Since the last update, clicking **Export** does nothing on Windows 11. No file, no error.",
    "Seit dem letzten Update passiert unter Windows 11 nichts, wenn man auf **Export** klickt. " +
      "Keine Datei, kein Fehler.",
  ],
  [
    "It worked in the version before. Restarting the app does not help.",
    "In der Version davor ging es. Die App neu zu starten hilft nicht.",
  ],
  [
    "Reported by lena-k: in dark mode the sidebar text is grey on grey and barely readable.",
    "Gemeldet von lena-k: Im dunklen Modus ist der Text der Seitenleiste grau auf grau und kaum " +
      "lesbar.",
  ],
  ["## What happened", "## Was passiert ist"],
  ["## Source", "## Quelle"],
  [
    "Importing a CSV file with about 20,000 rows stops at roughly half without a message.",
    "Der Import einer CSV-Datei mit etwa 20.000 Zeilen bricht ungefähr bei der Hälfte ohne " +
      "Meldung ab.",
  ],
  // The canned reply to an issue's reporter (demo/reply.ts), translated in the same dialog way.
  [
    "thanks a lot for the clear report, that helps!",
    "vielen Dank für die klare Meldung, das hilft uns!",
  ],
  ["thanks!", "danke!"],
  [
    "We have it on our list and will look at it soon.",
    "Wir haben es auf unserer Liste und schauen es uns bald an.",
  ],
  [
    "We could reproduce it and it is planned.",
    "Wir konnten es nachstellen, und es ist eingeplant.",
  ],
  ["We are working on a fix right now.", "Wir arbeiten gerade an einer Korrektur."],
  ["A fix is ready and being reviewed.", "Eine Korrektur ist fertig und wird geprüft."],
  [
    "The fix is merged and comes with the next release.",
    "Die Korrektur ist übernommen und kommt mit dem nächsten Release.",
  ],
  ["This is fixed.", "Das ist behoben."],
  [
    "We decided not to change this, sorry.",
    "Wir haben entschieden, das nicht zu ändern, tut uns leid.",
  ],
  ["It is planned for version", "Es ist eingeplant für Version"],
  [", due ", ", fällig am "],
  [
    "Could you tell us which version you use and whether an error appears in the log?",
    "Kannst du uns sagen, welche Version du nutzt und ob im Log ein Fehler erscheint?",
  ],
  ["Let us know if it still happens.", "Sag uns Bescheid, falls es noch passiert."],
  ["We will write again once there is news.", "Wir melden uns wieder, sobald es Neuigkeiten gibt."],
  [
    "We will post here again once there is news.",
    "Wir schreiben hier wieder, sobald es Neuigkeiten gibt.",
  ],
];

/**
 * The demo has no AI: the sample thread and the canned reply come back in German sentence by
 * sentence; any other text, or another target, comes back marked as the demo's stand-in.
 */
export function demoInquiryTranslated(
  text: string,
  target: string,
): { readonly text: string; readonly cached: boolean } {
  if (target === "de") {
    let out = text.replace(/^Hi\b/, "Hallo");
    for (const [en, de] of GERMAN) out = out.split(en).join(de);
    if (out !== text) return { text: out, cached: false };
  }
  return { text: `[${target}] ${text}`, cached: false };
}

/** The posted reply's address: the item with a comment anchor. */
export function demoInquiryPosted(originUrl: string): { readonly url: string } {
  return { url: `${originUrl}#issuecomment-2` };
}
