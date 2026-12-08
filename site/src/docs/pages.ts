// Assembles the web docs (#745): every user page in every site language, the developer pages, the
// two start pages and one search index per language. Loaded by site/docs/build.ts through Vite's
// module runner, so it reads the app's help topics, texts and settings structure directly; files
// come in through `read`, so the assembly itself stays pure and testable.

import type { Lang } from "../../../src/i18n/define";
import { topicById } from "../../../src/views/help/topics";
import { SITE_LANGS } from "../logic";
import { esc } from "../render";
import {
  cleanTitle,
  parseUsage,
  renderCli,
  renderSettingsReference,
  renderTopic,
  repoLinker,
  resolver,
  writtenLinker,
} from "./content";
import { DEV_GROUPS, DOCS_COPY, fill, type DocsCopy } from "./copy";
import { renderFrame, type NavLink, type NavSection } from "./layout";
import { renderMarkdown, type Heading } from "./markdown";
import {
  DEV_HOME,
  DEV_PAGES,
  devPath,
  homePath,
  relative,
  USER_GROUPS,
  USER_PAGES,
  userPath,
  writtenFile,
  type DevPage,
  type UserPage,
} from "./registry";
import type { DocsVersion } from "./version";

export interface DocsInput {
  /** Text of a repository file (path relative to the repo root), or null if it does not exist. */
  readonly read: (path: string) => string | null;
  /** Pixel size of a capture below site/shots, or null if it does not exist. */
  readonly shot: (file: string) => { readonly width: number; readonly height: number } | null;
  readonly version: DocsVersion;
  /** The repository is public: links to GitHub (sources, "Edit on GitHub"); off by default. */
  readonly publicRepo?: boolean;
  /** site/og.png is beside the pages (site/build.ts): the social preview image; off by default. */
  readonly ogImage?: boolean;
}

/** A file of the docs below the site root (HTML pages and the JSON search indexes). */
export interface DocsFile {
  readonly path: string;
  readonly html: string;
}

/** One page as the search index holds it. */
interface SearchEntry {
  /** Address relative to the docs root. */
  readonly u: string;
  readonly t: string;
  /** Section and group, e.g. "For users · Daily use". */
  readonly s: string;
  /** Headings as [id, text]. */
  readonly h: readonly (readonly [string, string])[];
  /** Plain text of the body, shortened. */
  readonly b: string;
}

interface Built {
  readonly folder: string;
  readonly title: string;
  /** Shorter name in the navigation and the pager, if the title is long (the guides). */
  readonly navTitle?: string;
  readonly section: string;
  readonly body: string;
  readonly headings: readonly Heading[];
  readonly source: string | null;
  readonly fallback: boolean;
  /** Text written for the docs on a generated page is English (no translation yet). */
  readonly partial: boolean;
  readonly contentLang: Lang;
  readonly description: string;
}

const BODY_LIMIT = 12000;

function writtenPath(lang: Lang, name: string): string {
  return `site/docs/pages/${lang}/${name}.md`;
}

/** The text written for the docs that goes into a help topic's page, by place (see `Extra`). */
interface Supplement {
  readonly parts: ReadonlyMap<string, string>;
  /** Path of the file the parts come from. */
  readonly path: string;
  /** English text on a page in another language. */
  readonly english: boolean;
}

const MARKER = /^<!-- after: ([\w-]+) -->$/;

/**
 * Splits a supplement file into its parts: each starts with a line `<!-- after: <place> -->` and
 * holds Markdown without headings (the page's headings come from the help topic).
 */
export function parseSupplement(text: string, path: string): Map<string, string> {
  const parts = new Map<string, string>();
  let key: string | null = null;
  let lines: string[] = [];
  const flush = () => {
    const body = lines.join("\n").trim();
    if (key === null) {
      if (body !== "") throw new Error(`docs: ${path} has text before its first marker`);
    } else {
      if (parts.has(key)) throw new Error(`docs: ${path} names "${key}" twice`);
      if (body === "") throw new Error(`docs: ${path} has an empty part "${key}"`);
      parts.set(key, body);
    }
  };
  for (const line of text.split("\n")) {
    const m = MARKER.exec(line.trim());
    if (m === null) {
      lines.push(line);
      continue;
    }
    flush();
    key = m[1] ?? "";
    lines = [];
  }
  flush();
  return parts;
}

function supplementOf(input: DocsInput, lang: Lang, topic: string): Supplement | null {
  for (const l of lang === "en" ? (["en"] as const) : ([lang, "en"] as const)) {
    const path = writtenPath(l, `topics/${topic}`);
    const text = input.read(path);
    if (text !== null) return { parts: parseSupplement(text, path), path, english: l !== lang };
  }
  return null;
}

function required(input: DocsInput, path: string): string {
  const text = input.read(path);
  if (text === null) throw new Error(`docs: missing ${path}`);
  return text;
}

/** Plain text of rendered HTML, for search and descriptions. */
function textOf(html: string): string {
  return html
    .replace(/<a class="docs-anchor"[^>]*>#<\/a>/g, "")
    .replace(/<button[^>]*>[^<]*<\/button>/g, "")
    .replace(/<[^>]+>/g, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ")
    .trim();
}

/** Longest meta description a written page may set; search engines cut around 155–160 characters. */
export const DESCRIPTION_LIMIT = 160;

const DESCRIPTION = /^<!-- description: (.+?) -->\n+/;

/**
 * A written page's own meta description: an optional first line `<!-- description: … -->`
 * (at most DESCRIPTION_LIMIT characters), removed before the Markdown is rendered.
 */
export function splitDescription(
  markdown: string,
  path: string,
): { readonly description: string | null; readonly markdown: string } {
  const m = DESCRIPTION.exec(markdown);
  if (m === null) return { description: null, markdown };
  const text = (m[1] ?? "").trim();
  if (text.length > DESCRIPTION_LIMIT) {
    throw new Error(
      `docs: ${path} has a description of ${String(text.length)} characters (at most ${String(DESCRIPTION_LIMIT)})`,
    );
  }
  return { description: text, markdown: markdown.slice(m[0].length) };
}

function description(text: string, fallback: string): string {
  const clean = text.trim();
  if (clean === "") return fallback;
  if (clean.length <= 180) return clean;
  const cut = clean.slice(0, 180);
  return `${cut.slice(0, Math.max(cut.lastIndexOf(" "), 120))} …`;
}

function userTitle(page: UserPage, lang: Lang, copy: DocsCopy): string {
  if (page.source.kind === "topic") return resolver(lang)(topicById(page.source.topic).title);
  switch (page.source.name) {
    case "getting-started":
      return copy.pages.gettingStarted;
    case "faq":
      return copy.pages.faq;
    case "privacy":
      return copy.pages.privacy;
    default:
      return copy.guides[page.source.name];
  }
}

/** The capture of a page as a figure, light and dark, the language's own or the English one. */
function figure(
  input: DocsInput,
  page: UserPage,
  lang: Lang,
  folder: string,
  title: string,
): string {
  if (page.shot === undefined) return "";
  const pick = (theme: string) => {
    for (const file of [
      `${lang}-${theme}-${page.shot ?? ""}.png`,
      `en-${theme}-${page.shot ?? ""}.png`,
    ]) {
      const size = input.shot(file);
      if (size !== null) return { file, ...size };
    }
    return null;
  };
  const light = pick("light");
  if (light === null) return "";
  const dark = pick("dark");
  const shots = relative(folder, "shots/");
  const source =
    dark === null
      ? ""
      : `<source media="(prefers-color-scheme: dark)" srcset="${shots}${dark.file}" width="${String(dark.width)}" height="${String(dark.height)}">`;
  const alt = fill(DOCS_COPY[lang].shotAlt, { title });
  return `<figure class="docs-shot"><picture>${source}<img src="${shots}${light.file}" width="${String(light.width)}" height="${String(light.height)}" alt="${esc(alt)}" loading="lazy" decoding="async"></picture></figure>`;
}

function buildUser(input: DocsInput, page: UserPage, lang: Lang): Built {
  const copy = DOCS_COPY[lang];
  const folder = userPath(lang, page.slug);
  const title = userTitle(page, lang, copy);
  const section = `${copy.users} · ${copy.groups[page.group]}`;
  const shot = figure(input, page, lang, folder, title);
  if (page.source.kind === "topic") {
    const supplement = supplementOf(input, lang, page.source.topic);
    const used = new Set<string>();
    const extra = (key: string): string => {
      const text = supplement?.parts.get(key);
      if (supplement === null || text === undefined) return "";
      used.add(key);
      const out = renderMarkdown(text, {
        link: writtenLinker(lang, folder),
        copy: copy.copy,
        testid: `docs-extra-${key}`,
      });
      if (out.headings.length > 0 || out.title !== null) {
        throw new Error(`docs: ${supplement.path} part "${key}" has a heading`);
      }
      const attrs = supplement.english ? ' lang="en" dir="ltr"' : "";
      return `<div class="docs-extra"${attrs}>${out.html}</div>`;
    };
    const rendered = renderTopic(topicById(page.source.topic), lang, copy, extra);
    const parts = [rendered.html];
    const headings = [...rendered.headings];
    if (page.source.topic === "settings") {
      const reference = renderSettingsReference(lang, copy, extra);
      parts.push(reference.html);
      headings.push(...reference.headings);
    }
    const unused = [...(supplement?.parts.keys() ?? [])].filter((k) => !used.has(k));
    if (supplement !== null && unused.length > 0) {
      throw new Error(`docs: ${supplement.path} names unknown places: ${unused.join(", ")}`);
    }
    // "The same text is in the app" holds only while the page adds nothing of its own.
    if (supplement === null) {
      const helpPath = `${resolver(lang)("help.title")} → ${resolver(lang)("guide.title")}`;
      parts.push(
        `<p class="docs-muted docs-same">${esc(fill(copy.sameAsApp, { path: helpPath }))}</p>`,
      );
    }
    const body = shot + parts.join("\n");
    return {
      folder,
      title,
      section,
      body,
      headings,
      source: supplement === null || supplement.english ? "src/i18n/guide.ts" : supplement.path,
      fallback: false,
      partial: supplement?.english ?? false,
      contentLang: lang,
      description: description(textOf(rendered.html), copy.description),
    };
  }
  const name = writtenFile(page.source.name);
  const own = input.read(writtenPath(lang, name));
  const contentLang: Lang = own === null ? "en" : lang;
  const source = writtenPath(contentLang, name);
  const { description: ownDescription, markdown } = splitDescription(
    own ?? required(input, writtenPath("en", name)),
    source,
  );
  const rendered = renderMarkdown(markdown, {
    link: writtenLinker(lang, folder),
    copy: copy.copy,
    testid: "docs-md",
  });
  const guide = name !== page.source.name;
  return {
    folder,
    title: own === null ? title : (rendered.title ?? title),
    ...(guide ? { navTitle: title } : {}),
    section,
    body: shot + rendered.html,
    headings: rendered.headings,
    source,
    fallback: own === null,
    partial: false,
    contentLang,
    description: ownDescription ?? description(textOf(rendered.html), copy.description),
  };
}

function buildDev(input: DocsInput, page: DevPage): Built {
  const copy = DOCS_COPY.en;
  const folder = devPath(page.slug);
  const section = `${copy.devs} · ${page.group}`;
  if (page.source.kind === "cli") {
    const usage = parseUsage(required(input, "crates/cli/src/main.rs"));
    const rendered = renderCli(usage, folder, copy, input.publicRepo ?? false);
    return {
      folder,
      title: rendered.title ?? "Command line",
      section,
      body: rendered.html,
      headings: rendered.headings,
      source: "crates/cli/src/main.rs",
      fallback: false,
      partial: false,
      contentLang: "en",
      description: description(textOf(rendered.html), copy.description),
    };
  }
  const path = page.source.path;
  const rendered = renderMarkdown(required(input, path), {
    link: repoLinker(path, folder, input.publicRepo ?? false),
    copy: copy.copy,
    testid: "docs-md",
  });
  if (rendered.title === null) throw new Error(`docs: ${path} has no "# " title`);
  return {
    folder,
    title: cleanTitle(rendered.title),
    section,
    body: rendered.html,
    headings: rendered.headings,
    source: path,
    fallback: false,
    partial: false,
    contentLang: "en",
    description: description(textOf(rendered.html), copy.description),
  };
}

/** A page as a link of the navigation and the pager: under its short name, if it has one. */
function navLink(b: Built): NavLink {
  return { title: b.navTitle ?? b.title, folder: b.folder };
}

/**
 * The navigation: every user page by group, then the developer docs, either with all their pages
 * (`full`: on the developer pages and the start pages' cards) or as one link to their start page.
 */
function navFor(
  lang: Lang,
  user: readonly Built[],
  dev: readonly Built[],
  full: boolean,
): NavSection[] {
  const copy = DOCS_COPY[lang];
  return [
    {
      id: "user",
      title: copy.users,
      folder: homePath(lang),
      groups: USER_GROUPS.map((group) => ({
        title: copy.groups[group],
        links: USER_PAGES.flatMap((page, i) => {
          const built = user[i];
          return page.group === group && built !== undefined ? [navLink(built)] : [];
        }),
      })),
    },
    {
      id: "dev",
      title: full ? copy.devs : copy.devsNav,
      folder: DEV_HOME,
      groups: (full ? DEV_GROUPS : []).map((group) => ({
        title: copy.devGroups[group],
        links: DEV_PAGES.flatMap((page, i) => {
          const built = dev[i];
          return page.group === group && built !== undefined ? [navLink(built)] : [];
        }),
      })),
    },
  ];
}

/** A start page: lead and the pages of each group as linked lists. */
function homeBody(lang: Lang, folder: string, sections: readonly NavSection[]): string {
  const copy = DOCS_COPY[lang];
  const leads: Readonly<Record<string, string>> = { user: copy.usersLead, dev: copy.devsLead };
  return sections
    .map((section) => {
      const groups = section.groups
        .map(
          (group, g) =>
            `<div class="docs-card"><h3 id="${section.id}-${String(g)}">${esc(group.title)}</h3><ul>${group.links
              .map(
                (l) =>
                  `<li><a href="${relative(folder, l.folder)}" data-testid="docs-home-${l.folder
                    .replace(/[^A-Za-z0-9]+/g, "-")
                    .replace(/^-|-$/g, "")
                    .toLowerCase()}">${esc(l.title)}</a></li>`,
              )
              .join("")}</ul></div>`,
        )
        .join("");
      return `<section class="docs-home__section" aria-labelledby="${section.id}" data-testid="docs-home-${section.id}"><h2 id="${section.id}">${esc(section.title)}<a class="docs-anchor" href="#${section.id}" aria-label="${esc(section.title)}" data-testid="docs-anchor-${section.id}">#</a></h2><p class="docs-lead">${esc(leads[section.id] ?? "")}</p><div class="docs-cards">${groups}</div></section>`;
    })
    .join("\n");
}

function searchEntry(b: Built, docsFolder: string): SearchEntry {
  return {
    u: relative(docsFolder, b.folder),
    t: b.title,
    s: b.section,
    h: b.headings.map((h) => [h.id, h.text] as const),
    b: textOf(b.body).slice(0, BODY_LIMIT),
  };
}

/** Every file of the docs: pages for all languages, developer pages, search indexes. */
export function renderDocs(input: DocsInput): DocsFile[] {
  const files: DocsFile[] = [];
  const dev = DEV_PAGES.map((page) => buildDev(input, page));
  const userByLang = new Map<Lang, Built[]>();
  for (const lang of SITE_LANGS) {
    userByLang.set(
      lang,
      USER_PAGES.map((page) => buildUser(input, page, lang)),
    );
  }
  const languagesOf = (slug: string | null): Record<Lang, string> =>
    Object.fromEntries(
      SITE_LANGS.map((l) => [l, slug === null ? homePath(l) : userPath(l, slug)]),
    ) as Record<Lang, string>;

  for (const lang of SITE_LANGS) {
    const copy = DOCS_COPY[lang];
    const user = userByLang.get(lang) ?? [];
    const nav = navFor(lang, user, dev, false);
    const home = homePath(lang);
    files.push({
      path: `${home}index.html`,
      html: renderFrame({
        lang,
        contentLang: lang,
        folder: home,
        title: copy.title,
        description: copy.description,
        eyebrow: null,
        body: `<p class="docs-lead">${esc(copy.lead)}</p>\n${homeBody(lang, home, navFor(lang, user, dev, true))}`,
        headings: [],
        nav,
        previous: null,
        next: user[0] === undefined ? null : { title: user[0].title, folder: user[0].folder },
        source: null,
        languages: languagesOf(null),
        fallback: false,
        partial: false,
        publicRepo: input.publicRepo ?? false,
        ogImage: input.ogImage ?? false,
        version: input.version,
      }),
    });
    user.forEach((b, i) => {
      const before = user[i - 1];
      const prev = i === 0 ? { title: copy.title, folder: home } : before && navLink(before);
      const next = user[i + 1];
      files.push({
        path: `${b.folder}index.html`,
        html: renderFrame({
          lang,
          contentLang: b.contentLang,
          folder: b.folder,
          title: b.title,
          description: b.description,
          eyebrow: b.section,
          body: b.body,
          headings: b.headings,
          nav,
          previous: prev ?? null,
          next: next === undefined ? null : navLink(next),
          source: b.source,
          languages: languagesOf(USER_PAGES[i]?.slug ?? null),
          fallback: b.fallback,
          partial: b.partial,
          publicRepo: input.publicRepo ?? false,
          ogImage: input.ogImage ?? false,
          version: input.version,
        }),
      });
    });
    files.push({
      path: `docs/search/${lang}.json`,
      html: JSON.stringify([...user, ...dev].map((b) => searchEntry(b, "docs/"))),
    });
  }

  // The developer docs exist once, in English, with the English frame.
  const nav = navFor("en", userByLang.get("en") ?? [], dev, true);
  const devSections = nav.filter((s) => s.id === "dev");
  files.push({
    path: `${DEV_HOME}index.html`,
    html: renderFrame({
      lang: "en",
      contentLang: "en",
      folder: DEV_HOME,
      title: DOCS_COPY.en.devs,
      description: DOCS_COPY.en.devsLead,
      eyebrow: DOCS_COPY.en.title,
      body: homeBody("en", DEV_HOME, devSections).replace(/<h2 id="dev">[^]*?<\/h2>/, ""),
      headings: [],
      nav,
      previous: null,
      next: dev[0] === undefined ? null : { title: dev[0].title, folder: dev[0].folder },
      source: null,
      languages: null,
      fallback: false,
      partial: false,
      publicRepo: input.publicRepo ?? false,
      ogImage: input.ogImage ?? false,
      version: input.version,
    }),
  });
  dev.forEach((b, i) => {
    const prev = i === 0 ? { title: DOCS_COPY.en.devs, folder: DEV_HOME } : dev[i - 1];
    const next = dev[i + 1];
    files.push({
      path: `${b.folder}index.html`,
      html: renderFrame({
        lang: "en",
        contentLang: "en",
        folder: b.folder,
        title: b.title,
        description: b.description,
        eyebrow: b.section,
        body: b.body,
        headings: b.headings,
        nav,
        previous: prev === undefined ? null : { title: prev.title, folder: prev.folder },
        next: next === undefined ? null : { title: next.title, folder: next.folder },
        source: b.source,
        languages: null,
        fallback: false,
        partial: false,
        publicRepo: input.publicRepo ?? false,
        ogImage: input.ogImage ?? false,
        version: input.version,
      }),
    });
  });
  // The pre-launch site (no release yet, DocsVersion.after null): the install commands of
  // "Getting started" fetch nothing before the first release, and the page says so.
  return input.version.released || input.version.after !== null
    ? files
    : files.map(withPrelaunchInstallNote);
}

/** Docs language of a "Getting started" page by its path, or null for every other file. */
function gettingStartedLang(path: string): Lang | null {
  const m = /^docs\/(?:([A-Za-z-]+)\/)?getting-started\/index\.html$/.exec(path);
  if (m === null) return null;
  return SITE_LANGS.find((l) => l === (m[1] ?? "en")) ?? null;
}

function withPrelaunchInstallNote(file: DocsFile): DocsFile {
  const lang = gettingStartedLang(file.path);
  if (lang === null) return file;
  const heading = /<h2 id="(?:install|installieren)">[^]*?<\/h2>/.exec(file.html);
  if (heading === null) throw new Error(`docs: ${file.path} has no install heading`);
  const note = `<p class="docs-note" role="note" data-testid="docs-prelaunch-install">${esc(DOCS_COPY[lang].prelaunchInstall)}</p>`;
  const end = heading.index + heading[0].length;
  return { ...file, html: `${file.html.slice(0, end)}\n${note}${file.html.slice(end)}` };
}
