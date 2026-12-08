// Page bodies of the web docs (#745), generated from the app's sources of truth: the help topics with
// their texts in every app language, the settings structure, the CLI's usage text and the Markdown
// documents. Pure functions; site/docs/build.ts reads the files and passes their text in.

import type { Lang } from "../../../src/i18n/define";
import { tables, type MessageKey } from "../../../src/i18n/index";
import { ARG_TEXT, COMMAND_TEXT } from "../../../src/views/dashboard/commandText";
import { COMMANDS } from "../../../src/views/dashboard/triggers";
import {
  segments,
  type HelpBlock,
  type HelpLine,
  type HelpTopic,
  type Resolve,
} from "../../../src/views/help/topics";
import {
  ENTRY_HINTS,
  ENTRY_LABELS,
  GROUP_HINTS,
  GROUP_TITLES,
  LAYOUT,
  REPO_ADVANCED,
  REPO_SECTIONS,
  REPO_SECTION_HINTS,
  REPO_SECTION_OPTIONS,
  REPO_SECTION_TITLES,
  SETTINGS_GROUPS,
} from "../../../src/views/settings/structure";
import { BLOB, esc } from "../render";
import { fill, type DocsCopy } from "./copy";
import { plain, renderMarkdown, type Heading, type Rendered } from "./markdown";
import { devPath, publishedFiles, relative, userPath } from "./registry";

/** The app's text of `key` in `lang`. */
export function resolver(lang: Lang): Resolve {
  const table = tables[lang] as unknown as Readonly<
    Record<string, Readonly<Record<string, unknown>>>
  >;
  return (key: MessageKey) => {
    const dot = key.indexOf(".");
    const value = table[key.slice(0, dot)]?.[key.slice(dot + 1)];
    if (typeof value !== "string") throw new Error(`no text ${key} in ${lang}`);
    return value;
  };
}

/** A help text with the UI labels it names set apart, as the help center shows them. */
function line(entry: HelpLine, resolve: Resolve): string {
  return segments(resolve(entry.text), entry.ui, resolve)
    .map((s) => (s.ui ? `<strong class="docs-ui">${esc(s.text)}</strong>` : esc(s.text)))
    .join("");
}

function block(block: HelpBlock, resolve: Resolve, copy: DocsCopy, headings: Heading[]): string {
  switch (block.kind) {
    case "p":
      return `<p>${line(block, resolve)}</p>`;
    case "steps":
    case "list": {
      const tag = block.kind === "steps" ? "ol" : "ul";
      return `<${tag}>${block.items.map((item) => `<li>${line(item, resolve)}</li>`).join("")}</${tag}>`;
    }
    case "section": {
      // The help section id is the anchor, so the app's deep links land on this heading.
      const text = resolve(block.heading);
      headings.push({ level: 2, text, id: block.id });
      return `<h2 id="${esc(block.id)}">${esc(text)}<a class="docs-anchor" href="#${esc(block.id)}" aria-label="${esc(text)}" data-testid="docs-anchor-${esc(block.id)}">#</a></h2>`;
    }
    case "term":
      return `<dl class="docs-terms"><dt class="docs-ui">${esc(resolve(block.label))}</dt><dd>${line(block, resolve)}</dd></dl>`;
    case "label":
      return `<dl class="docs-terms"><dt><code translate="no">${esc(block.code)}</code> <span>${esc(resolve(block.name))}</span></dt><dd>${esc(resolve(block.text))}</dd></dl>`;
    case "commands":
      return `<dl class="docs-terms docs-commands">${COMMANDS.map((command) => {
        const text = COMMAND_TEXT[command.name];
        const arg =
          command.arg === null
            ? ""
            : ` <span class="docs-arg">${esc(resolve(ARG_TEXT[command.arg]))}</span>`;
        return `<div><dt><code translate="no">/${esc(command.name)}</code>${arg}</dt>${text === undefined ? "" : `<dd>${esc(resolve(text))}</dd>`}</div>`;
      }).join("")}</dl>`;
    case "tour":
      return `<p class="docs-app"><span>${esc(copy.inApp)}:</span> <strong class="docs-ui">${esc(resolve("guide.tourStart"))}</strong></p>`;
  }
}

/** A help topic as a page body in one language: the same blocks the help center draws. */
export function renderTopic(
  topic: HelpTopic,
  lang: Lang,
  copy: DocsCopy,
  extra: Extra = () => "",
): Rendered {
  const resolve = resolver(lang);
  const headings: Heading[] = [];
  const parts: string[] = [];
  let open = "lead";
  for (const b of topic.blocks) {
    // The docs describe the orchestrator, the app's lead mode; direct mode has its own section
    // ("direct" in the introduction), so the blocks written only for direct mode stay out (#1369).
    if (b.mode === "direct") continue;
    if (b.kind === "section") {
      parts.push(extra(open));
      open = b.id;
    }
    parts.push(block(b, resolve, copy, headings));
  }
  parts.push(extra(open), extra("end"));
  const html = parts.filter((p) => p !== "").join("\n");
  return { html, title: resolve(topic.title), headings };
}

/** Every settings group with its entries, in the order of the settings window. */
export function renderSettingsReference(
  lang: Lang,
  copy: DocsCopy,
  extra: Extra = () => "",
): Rendered {
  const resolve = resolver(lang);
  const headings: Heading[] = [{ level: 2, text: copy.allSettings, id: "all-settings" }];
  const parts = [
    `<h2 id="all-settings">${esc(copy.allSettings)}<a class="docs-anchor" href="#all-settings" aria-label="${esc(copy.allSettings)}" data-testid="docs-anchor-all-settings">#</a></h2>`,
  ];
  for (const group of SETTINGS_GROUPS) {
    const title = resolve(GROUP_TITLES[group]);
    const id = `group-${group}`;
    headings.push({ level: 3, text: title, id });
    const entries = [...LAYOUT[group].common, ...LAYOUT[group].advanced].map((entry) => {
      const hint = ENTRY_HINTS[entry];
      const advanced = LAYOUT[group].advanced.includes(entry)
        ? ` <span class="docs-tag">${esc(copy.advanced)}</span>`
        : "";
      return `<div id="setting-${esc(entry)}"><dt class="docs-ui">${esc(resolve(ENTRY_LABELS[entry]))}${advanced}</dt>${hint === undefined ? "" : `<dd>${esc(resolve(hint))}</dd>`}</div>`;
    });
    parts.push(
      `<h3 id="${id}">${esc(title)}<a class="docs-anchor" href="#${id}" aria-label="${esc(title)}" data-testid="docs-anchor-${id}">#</a></h3>`,
      `<p class="docs-muted">${esc(fill(copy.settingsPath, { group: title }))} · ${esc(resolve(GROUP_HINTS[group]))}</p>`,
      `<dl class="docs-terms docs-settings">${entries.join("")}</dl>`,
    );
    const more = extra(id);
    if (more !== "") parts.push(more);
  }
  // One repository's settings (#926): their own page next to the repository.
  const repoTitle = resolve("repoSettings.title");
  headings.push({ level: 3, text: repoTitle, id: "repo-settings" });
  const sections = REPO_SECTIONS.map((section) => {
    const advanced = REPO_ADVANCED.includes(section)
      ? ` <span class="docs-tag">${esc(copy.advanced)}</span>`
      : "";
    const options = REPO_SECTION_OPTIONS[section]
      .filter((key) => key !== "settings.reposHint" && key !== "repoDetail.adopt")
      .map((key) => resolve(key));
    const list = options.length === 0 ? "" : ` ${esc(options.join(" · "))}`;
    return `<div id="repo-setting-${section}"><dt class="docs-ui">${esc(resolve(REPO_SECTION_TITLES[section]))}${advanced}</dt><dd>${esc(resolve(REPO_SECTION_HINTS[section]))}${list === "" ? "" : `<br><span class="docs-muted">${list}</span>`}</dd></div>`;
  });
  parts.push(
    `<h3 id="repo-settings">${esc(repoTitle)}<a class="docs-anchor" href="#repo-settings" aria-label="${esc(repoTitle)}" data-testid="docs-anchor-repo-settings">#</a></h3>`,
    `<p class="docs-muted">${esc(copy.repoSettingsPath)}</p>`,
    `<dl class="docs-terms docs-settings">${sections.join("")}</dl>`,
  );
  return { html: parts.join("\n"), title: null, headings };
}

/** The usage text `gitoodo --help` prints: the `USAGE` constant of crates/cli/src/main.rs. */
export function parseUsage(mainRs: string): string {
  if (!/Command::Help\s*=>\s*\{\s*out\(USAGE\);/.test(mainRs)) {
    throw new Error("crates/cli/src/main.rs: `gitoodo --help` no longer prints USAGE");
  }
  const m = /const USAGE: &str = "((?:[^"\\]|\\.)*)";/.exec(mainRs);
  if (m === null) throw new Error("crates/cli/src/main.rs: no USAGE constant");
  return (m[1] ?? "").replace(/\\(["\\n])/g, (_, c: string) => (c === "n" ? "\n" : c));
}

export interface CliCommand {
  readonly synopsis: string;
  readonly text: string;
}

/** The commands of the usage text: a synopsis line and its indented description. */
export function cliCommands(usage: string): CliCommand[] {
  const out: { synopsis: string; text: string[] }[] = [];
  for (const raw of usage.split("\n")) {
    if (/^ {2}gitoodo\b/.test(raw)) out.push({ synopsis: raw.trim(), text: [] });
    else if (/^ {4,}\S/.test(raw)) out.at(-1)?.text.push(raw.trim());
  }
  return out.map((c) => ({ synopsis: c.synopsis, text: c.text.join(" ") }));
}

/** Name of a command for its heading: `gitoodo` and its leading words without options. */
function commandName(synopsis: string): string {
  const words: string[] = [];
  for (const word of synopsis.split(/\s+/)) {
    if (words.length > 1 && (/^[[<|-]/.test(word) || word.includes("|"))) break;
    if (words.length === 1 && /^[[<|]/.test(word)) break;
    words.push(word);
    if (word.startsWith("-")) break;
  }
  return words.join(" ");
}

/**
 * Text written for the docs that goes after one place of a generated page: "lead" (before the
 * first section), a section id, "end" or a settings group ("group-<id>"); empty if none.
 */
export type Extra = (key: string) => string;

/**
 * Link rewriting of a developer page: repository paths to their pages, the rest to GitHub once the
 * repository is public (before that the label stays plain text, a link would end on a 404);
 * `dev:<slug>` and `site:<path>` as on the pages written for the docs.
 */
export function repoLinker(
  source: string,
  folder: string,
  publicRepo: boolean,
): (href: string) => string | null {
  const published = publishedFiles();
  return (href) => {
    const own = /^(dev|site):([^#]*)(#.*)?$/.exec(href);
    if (own !== null) {
      const [, kind, target = "", anchor = ""] = own;
      return relative(folder, kind === "dev" ? devPath(target) : target) + anchor;
    }
    if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("#")) return href;
    const hash = href.includes("#") ? href.slice(href.indexOf("#")) : "";
    const path = hash === "" ? href : href.slice(0, href.indexOf("#"));
    const base = source.split("/").slice(0, -1);
    const parts = path.startsWith("/") ? [] : [...base];
    for (const part of path.split("/")) {
      if (part === "" || part === ".") continue;
      if (part === "..") parts.pop();
      else parts.push(part);
    }
    const target = parts.join("/");
    const page = published.get(target);
    if (page !== undefined) return relative(folder, devPath(page.slug)) + hash;
    return publicRepo ? `${BLOB}${target}${hash}` : null;
  };
}

/**
 * Link rewriting of a page written for the docs: `doc:<slug>` is a user page in the same language,
 * `dev:<slug>` a developer page, `site:<path>` a path below the site root.
 */
export function writtenLinker(lang: Lang, folder: string): (href: string) => string {
  return (href) => {
    const m = /^(doc|dev|site):([^#]*)(#.*)?$/.exec(href);
    if (m === null) return href;
    const [, kind, path = "", hash = ""] = m;
    const target = kind === "doc" ? userPath(lang, path) : kind === "dev" ? devPath(path) : path;
    return relative(folder, target) + hash;
  };
}

/** The CLI reference: synopsis, then one section per command. */
export function renderCli(
  usage: string,
  folder: string,
  copy: DocsCopy,
  publicRepo: boolean,
): Rendered {
  const link = repoLinker("README.md", folder, publicRepo);
  const headings: Heading[] = [];
  const parts: string[] = [];
  const intro = renderMarkdown(
    [
      "Every subcommand of the `gitoodo` command line, generated from the text `gitoodo --help` prints (the `USAGE` constant in [crates/cli/src/main.rs](crates/cli/src/main.rs)). The app installs the command with its background services; the [daemon reference](docs/daemon.md) covers configuration and tokens.",
      "",
      "## Synopsis",
      "",
      "```text",
      usage,
      "```",
    ].join("\n"),
    { link, copy: copy.copy, testid: "docs-cli" },
  );
  parts.push(intro.html);
  headings.push(...intro.headings);
  const seen = new Set(headings.map((h) => h.id));
  cliCommands(usage).forEach((command, i) => {
    const name = commandName(command.synopsis);
    let id = plain(name)
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "");
    while (seen.has(id)) id = `${id}-${String(i)}`;
    seen.add(id);
    headings.push({ level: 2, text: name, id });
    // Descriptions name documents by their published address (or, in older text, by repository
    // path); both become relative links to their pages here.
    const text = command.text
      .replace(/https:\/\/gitoodo\.com\/docs\/dev\/([\w-]+)\//g, "[$&](dev:$1)")
      .replace(/(?<![\w/`])(docs\/[\w/-]+\.md)/g, "[$1]($1)");
    const body = renderMarkdown(text === "" ? "" : text, {
      link,
      copy: copy.copy,
      testid: `docs-cli-${String(i + 1)}`,
    });
    parts.push(
      `<h2 id="${id}"><code translate="no">${esc(name)}</code><a class="docs-anchor" href="#${id}" aria-label="${esc(name)}" data-testid="docs-anchor-${id}">#</a></h2>`,
      `<div class="docs-code"><pre dir="ltr" translate="no" tabindex="0"><code>${esc(command.synopsis)}</code></pre><button type="button" class="docs-code__copy" data-copy hidden data-testid="docs-cli-synopsis-copy-${String(i + 1)}">${esc(copy.copy)}</button></div>`,
      body.html,
    );
  });
  return { html: parts.join("\n"), title: "Command line reference", headings };
}

/** Title of a repository document without its issue or spec reference: "Dispatcher (#12)". */
export function cleanTitle(title: string): string {
  return title.replace(/\s*\((?:#\d+|spec\b)[^)]*\)\s*$/, "").trim();
}
