import { describe, expect, it } from "vitest";
import { LANGS, tables, tIn, type MessageKey } from "../../i18n";
import { ARG_TEXT, COMMAND_TEXT } from "../dashboard/commandText";
import { COMMANDS } from "../dashboard/triggers";
import { visibleTabs } from "../shell/tabs";
import { TOUR_STEPS, tourSteps } from "../tour/model";
import { HELP_LABELS } from "./model";
import {
  ATTENTION_TARGETS,
  PLACE_TOPICS,
  searchTopics,
  topicForSearch,
  sectionsOf,
  segments,
  TAB_TOPICS,
  topicById,
  topicText,
  TOPICS,
  topicsFor,
  type HelpBlock,
  type HelpLine,
} from "./topics";

const de = (key: MessageKey) => tIn("de", key);
const en = (key: MessageKey) => tIn("en", key);

/** Every line of a block that has placeholders to fill. */
function lines(block: HelpBlock): HelpLine[] {
  switch (block.kind) {
    case "p":
    case "term":
      return [block];
    case "steps":
    case "list":
      return [...block.items];
    default:
      return [];
  }
}

/** Every message key the content names: titles, texts, headings, labels. */
function keysOf(block: HelpBlock): MessageKey[] {
  switch (block.kind) {
    case "p":
      return [block.text, ...Object.values(block.ui ?? {})];
    case "steps":
    case "list":
      return block.items.flatMap((item) => [item.text, ...Object.values(item.ui ?? {})]);
    case "section":
      return [block.heading];
    case "term":
      return [block.label, block.text, ...Object.values(block.ui ?? {})];
    case "label":
      return [block.name, block.text];
    default:
      return [];
  }
}

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? "").sort();
}

describe("help coverage", () => {
  it("has a topic for every navigation tab of both modes", () => {
    for (const tab of visibleTabs(true))
      expect(topicById(TAB_TOPICS[tab]).id).toBe(TAB_TOPICS[tab]);
    expect(visibleTabs(true)).toEqual(expect.arrayContaining([...visibleTabs(false)]));
  });

  it("has a topic for the sidebar, the status overview and the settings", () => {
    for (const id of Object.values(PLACE_TOPICS)) expect(topicById(id).id).toBe(id);
  });

  it("explains every reason in 'Braucht dich' in its own section", () => {
    for (const target of Object.values(ATTENTION_TARGETS)) {
      expect(sectionsOf(topicById(target.topic))).toContain(target.section);
    }
  });

  it("has a topic for every tour step", () => {
    for (const step of TOUR_STEPS) expect(topicById(step.topic).id).toBe(step.topic);
  });

  it("covers the asked-for subjects", () => {
    const ids = TOPICS.map((topic) => topic.id);
    for (const id of ["intro", "labels", "services", "merge", "settings", "troubleshooting"]) {
      expect(ids).toContain(id);
    }
    // The orchestrator comes first; the direct mode is explained inside it.
    expect(ids[0]).toBe("intro");
    expect(sectionsOf(topicById("intro"))).toContain("direct");
  });

  it("uses unique topic ids and unique section ids per topic", () => {
    const ids = TOPICS.map((topic) => topic.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const topic of TOPICS) {
      const sections = sectionsOf(topic);
      expect(new Set(sections).size).toBe(sections.length);
    }
  });

  it("describes every chat command", () => {
    for (const command of COMMANDS) {
      expect(COMMAND_TEXT[command.name], command.name).toBeDefined();
      if (command.arg !== null) expect(ARG_TEXT[command.arg]).toBeDefined();
    }
    expect(TOPICS.some((topic) => topic.blocks.some((block) => block.kind === "commands"))).toBe(
      true,
    );
  });
});

describe("help texts", () => {
  const used = new Set<string>([
    ...TOPICS.flatMap((topic) => [topic.title, ...topic.blocks.flatMap(keysOf)]),
    // The help center's own controls and the help menu entries.
    "guide.title",
    "guide.close",
    "guide.search",
    "guide.empty",
    "guide.topics",
    "guide.allTopics",
    "guide.about",
    "guide.tourStart",
    // The link to the matching web docs page (#745).
    "guide.docsLink",
    "guide.docsLinkHint",
    ...Object.values(HELP_LABELS),
  ]);

  it("shows every guide text somewhere (no orphan texts)", () => {
    const orphans = Object.keys(tables.de.guide)
      .map((key) => `guide.${key}`)
      .filter((key) => !used.has(key));
    expect(orphans).toEqual([]);
  });

  it("names every content key that exists", () => {
    for (const key of used) expect(de(key as MessageKey)).not.toBe(key);
  });

  it("fills every placeholder with a UI label, in every language", () => {
    for (const lang of LANGS) {
      for (const topic of TOPICS) {
        for (const line of topic.blocks.flatMap(lines)) {
          const text = tIn(lang, line.text);
          expect(placeholders(text), `${lang} ${line.text}`).toEqual(
            Object.keys(line.ui ?? {}).sort(),
          );
          const filled = segments(text, line.ui, (key) => tIn(lang, key))
            .map((segment) => segment.text)
            .join("");
          expect(filled, `${lang} ${line.text}`).not.toMatch(/\{\w+\}/);
        }
      }
    }
  });

  it("marks the UI labels inside a text", () => {
    const parts = segments("Open {a} and {b}.", { a: "shell.settings", b: "shell.tabChat" }, en);
    expect(parts).toEqual([
      { text: "Open ", ui: false, at: 0 },
      { text: en("shell.settings"), ui: true, at: 5 },
      { text: " and ", ui: false, at: 8 },
      { text: en("shell.tabChat"), ui: true, at: 13 },
      { text: ".", ui: false, at: 16 },
    ]);
  });
});

describe("help per app mode (#1369)", () => {
  const ids = (orchestrator: boolean) => topicsFor(orchestrator).map((topic) => topic.id);
  /** What only the orchestrator has: the chat, the autopilot (and its switch), the workers. */
  const orchestratorWords = /chat|autopilot|worker/i;

  it("lists every topic in orchestrator mode, with all their blocks", () => {
    expect(ids(true)).toEqual(TOPICS.map((topic) => topic.id));
    for (const topic of topicsFor(true)) {
      expect(topic.blocks.every((block) => block.mode !== "direct")).toBe(true);
    }
  });

  it("leaves the orchestrator's topics out in direct mode", () => {
    expect(ids(false)).toEqual([
      "intro",
      "daily",
      "overview",
      "waiting",
      "questions",
      "board",
      "repos",
      "status",
      "settings",
      "troubleshooting",
    ]);
  });

  it("never mentions the chat, the autopilot or the workers in direct mode", () => {
    for (const [lang, resolve] of [
      ["de", de],
      ["en", en],
    ] as const) {
      // The settings' own group hints are quoted as the settings show them, in both modes.
      const guideOnly = topicsFor(false).map((topic) => ({
        ...topic,
        blocks: topic.blocks.filter(
          (block) => block.kind !== "term" || !block.text.startsWith("settingsNav."),
        ),
      }));
      for (const topic of guideOnly) {
        const text = topicText(
          topic,
          resolve,
          COMMANDS.map((command) => command.name),
        );
        expect(text, `${lang} ${topic.id}`).not.toMatch(orchestratorWords);
      }
      for (const word of ["chat", "autopilot", "worker"]) {
        expect(searchTopics(guideOnly, word, resolve), `${lang} ${word}`).toEqual([]);
      }
    }
  });

  it("describes the screen direct mode shows: the board of all repos and the questions", () => {
    const intro = topicsFor(false)[0];
    expect(intro?.id).toBe("intro");
    const text = intro === undefined ? "" : topicText(intro, de);
    expect(text).toContain(de("shell.tabDashboard"));
    expect(text).toContain(de("shell.tabQuestions"));
    expect(sectionsOf(topicById("intro"))).toContain("direct");
  });

  it("keeps every tour step's topic in its mode", () => {
    for (const orchestrator of [true, false]) {
      for (const step of tourSteps(orchestrator)) expect(ids(orchestrator)).toContain(step.topic);
    }
  });
});

describe("searchTopics", () => {
  const names = COMMANDS.map((command) => command.name);
  const ids = (query: string) => searchTopics(TOPICS, query, de, names).map((topic) => topic.id);

  it("keeps all topics in reading order for an empty query", () => {
    expect(ids("  ")).toEqual(TOPICS.map((topic) => topic.id));
  });

  it("finds by any word of a topic, ignoring case and accents", () => {
    expect(ids("checks fehlgeschlagen")).toContain("waiting");
    expect(ids("SCHLUSSELBUND")).toContain("services");
    expect(ids("needs-human")).toEqual(expect.arrayContaining(["waiting", "labels"]));
  });

  it("finds chat commands by name", () => {
    // The release help names scripts/release/ too; the command itself ranks first.
    expect(ids("/release")[0]).toBe("chat");
  });

  it("lists title matches first", () => {
    expect(ids("chat")[0]).toBe("chat");
  });

  it("needs every word to match", () => {
    expect(ids("checks zzzz")).toEqual([]);
  });

  it("includes the UI labels a text names", () => {
    expect(topicText(topicById("waiting"), de)).toContain(de("detail.send"));
  });
});

describe("topicForSearch (#1125)", () => {
  const all = TOPICS;
  it("moves the article to the first hit when the shown topic is not a hit", () => {
    const hits = all.slice(1, 3);
    expect(topicForSearch(hits, all[0]?.id ?? "intro", "x")).toBe(hits[0]?.id);
  });
  it("keeps the shown topic when it is a hit, or without query or hits", () => {
    const hits = all.slice(1, 3);
    const keep = hits[1]?.id ?? "intro";
    expect(topicForSearch(hits, keep, "x")).toBe(keep);
    expect(topicForSearch(hits, "intro", "  ")).toBe("intro");
    expect(topicForSearch([], "intro", "x")).toBe("intro");
  });
});
