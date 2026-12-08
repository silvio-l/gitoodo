import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative as relPath, sep } from "node:path";

import { describe, expect, it } from "vitest";

import { TOPIC_PAGES } from "../../../src/views/help/docsLink";
import { TOPICS } from "../../../src/views/help/topics";
import { SITE_LANGS } from "../logic";
import { cleanTitle, cliCommands, parseUsage, writtenLinker } from "./content";
import { checkLinks, idsOf, linksOf } from "./links";
import { renderMarkdown } from "./markdown";
import { DESCRIPTION_LIMIT, parseSupplement, renderDocs, splitDescription } from "./pages";
import {
  DEV_PAGES,
  EXCLUDED_DOCS,
  GUIDES,
  publishedFiles,
  relative,
  USER_PAGES,
  userPath,
} from "./registry";
import { docsVersion, releasedVersion } from "./version";
import { THEME_SCRIPT, THEME_SCRIPT_HASH } from "../themeHead";

const root = join(import.meta.dirname, "..", "..", "..");
const read = (path: string): string | null => {
  const file = join(root, path);
  return existsSync(file) ? readFileSync(file, "utf8") : null;
};
const shot = (file: string) =>
  existsSync(join(root, "site", "shots", file)) ? { width: 2400, height: 1520 } : null;
const dev = { label: "dev", released: false, after: "0.1.0" };
const files = renderDocs({ read, shot, version: dev });
const pages = files.filter((f) => f.path.endsWith(".html"));
const byPath = new Map(files.map((f) => [f.path, f.html]));

function markdownBelow(dir: string): string[] {
  return readdirSync(join(root, dir), { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile() && e.name.endsWith(".md"))
    .map((e) => relPath(root, join(e.parentPath, e.name)).split(sep).join("/"));
}

// Which documents are public is decided outside this repository, by the export's list of public
// paths (one exact path or folder prefix ending in "/" per line, "#" starts a comment). The public
// tree holds no internal documents, so there every document counts as public. The internal
// repository (it carries scripts/ship.sh, which is never exported) reads that list from
// GITOODO_PUBLIC_PATHS; without it the checks that need the list are skipped there and still run
// on the exported tree, whose build check runs these tests.
const internalTree = existsSync(join(root, "scripts", "ship.sh"));
const publicPaths = process.env["GITOODO_PUBLIC_PATHS"];
const exportEntries: readonly string[] | null = publicPaths
  ? readFileSync(publicPaths, "utf8")
      .split("\n")
      .map((l) => l.trim())
      .filter((l) => l !== "" && !l.startsWith("#"))
  : null;
const exportUnknown = internalTree && exportEntries === null;
const exported = (path: string) =>
  exportEntries === null ||
  exportEntries.some((e) => (e.endsWith("/") ? path.startsWith(e) : path === e));

describe("docs curation", () => {
  const published = publishedFiles();
  const excluded = (path: string) =>
    Object.keys(EXCLUDED_DOCS).some((rule) =>
      rule.endsWith("/") ? path.startsWith(rule) : path === rule,
    );

  it.skipIf(exportUnknown)(
    "decides every public document below docs/: published or excluded with a reason",
    () => {
      const undecided = markdownBelow("docs").filter(
        (p) => exported(p) && !published.has(p) && !excluded(p),
      );
      expect(undecided).toEqual([]);
    },
  );

  it.skipIf(exportUnknown)(
    "excludes only public documents (internal ones never reach the public tree)",
    () => {
      expect(Object.keys(EXCLUDED_DOCS).filter((p) => !exported(p))).toEqual([]);
    },
  );

  it("never publishes an excluded or internal document", () => {
    const both = [...published.keys()].filter(excluded);
    expect(both).toEqual([]);
  });

  it("names no excluded entry that no longer exists", () => {
    const docs = markdownBelow("docs");
    const stale = Object.keys(EXCLUDED_DOCS).filter(
      (rule) => !docs.some((p) => (rule.endsWith("/") ? p.startsWith(rule) : p === rule)),
    );
    expect(stale).toEqual([]);
  });

  it("publishes every curated source file that exists", () => {
    const missing = DEV_PAGES.flatMap((p) =>
      p.source.kind === "file" && read(p.source.path) === null ? [p.source.path] : [],
    );
    expect(missing).toEqual([]);
  });

  // Every published document must be on the export's public paths, or the "Edit on GitHub" link of its
  // page would point at nothing.
  it.skipIf(exportUnknown)("publishes only documents of the public export", () => {
    const sources = DEV_PAGES.flatMap((p) => (p.source.kind === "file" ? [p.source.path] : []));
    expect(sources.filter((p) => !exported(p))).toEqual([]);
  });

  it("has a page for every help topic and an anchor for every section, in every language", () => {
    for (const topic of TOPICS) {
      for (const lang of SITE_LANGS) {
        const html = byPath.get(`${userPath(lang, TOPIC_PAGES[topic.id])}index.html`);
        expect(html, `${topic.id} in ${lang}`).toBeDefined();
        const ids = idsOf(html ?? "");
        for (const block of topic.blocks) {
          if (block.kind === "section")
            expect(ids.has(block.id), `${topic.id}#${block.id}`).toBe(true);
        }
      }
    }
  });

  it("lists every user page once and every topic once", () => {
    const slugs = USER_PAGES.map((p) => p.slug);
    expect(new Set(slugs).size).toBe(slugs.length);
    const topics = USER_PAGES.flatMap((p) => (p.source.kind === "topic" ? [p.source.topic] : []));
    expect([...topics].sort()).toEqual(TOPICS.map((t) => t.id).sort());
    expect(USER_PAGES[0]?.slug).toBe("introduction");
  });
});

describe("generated pages", () => {
  it("writes the user docs in every language and the developer docs once", () => {
    for (const lang of SITE_LANGS) {
      const home = lang === "en" ? "docs/index.html" : `docs/${lang}/index.html`;
      expect(byPath.has(home), home).toBe(true);
      expect(byPath.has(`docs/search/${lang}.json`)).toBe(true);
    }
    expect(byPath.has("docs/dev/index.html")).toBe(true);
    expect(byPath.has("docs/dev/cli/index.html")).toBe(true);
    expect(pages.length).toBe(SITE_LANGS.length * (USER_PAGES.length + 1) + DEV_PAGES.length + 1);
  });

  it.each(pages)(
    "$path: the search has a polite status region for the hit count (#1087)",
    ({ html }) => {
      expect(html).toMatch(/<p id="docs-search-status"[^>]*role="status"[^>]*aria-live="polite"/);
      expect(html).toMatch(/data-count="[^"]*\{count\}/);
    },
  );

  it.each(pages)("$path: every interactive element and landmark has a test id", ({ html }) => {
    const tags =
      /<(a|button|summary|details|input|select|textarea|header|nav|main|footer|section|aside)\b[^>]*>/g;
    const missing = [...html.matchAll(tags)]
      .map((m) => m[0])
      .filter((tag) => !tag.includes("data-testid="));
    expect(missing).toEqual([]);
  });

  it.each(pages)("$path: test ids and element ids are unique", ({ html }) => {
    const testids = [...html.matchAll(/data-testid="([^"]+)"/g)].map((m) => m[1]);
    expect(testids.filter((id, i) => testids.indexOf(id) !== i)).toEqual([]);
    const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]);
    expect(ids.filter((id, i) => ids.indexOf(id) !== i)).toEqual([]);
  });

  it.each(pages)("$path: one h1, only the theme script inline, no internal host", ({ html }) => {
    expect(html.match(/<h1\b/g)?.length).toBe(1);
    // The theme head script is the one inline script, allowed by its hash in the CSP.
    const inline = [...html.matchAll(/<script(?![^>]*\ssrc=)[^>]*>([\s\S]*?)<\/script>/g)];
    expect(inline.map((m) => m[1])).toEqual([THEME_SCRIPT]);
    expect(html).toContain(`script-src 'self' ${THEME_SCRIPT_HASH}`);
    expect(html).not.toMatch(/\son[a-z]+="/);
    expect(html).not.toMatch(
      /192\.168\.|localhost:|:3300|ghp_|github_pat_|glpat-|lindstedt\.online/,
    );
  });

  it("sets right-to-left only for Arabic", () => {
    for (const page of pages) {
      const rtl = page.html.includes('<html lang="ar" dir="rtl">');
      expect(rtl, page.path).toBe(page.path.startsWith("docs/ar/"));
    }
  });

  // Every language has its pages (#914); a missing Spanish translation is simulated.
  const untranslated = new Map(
    renderDocs({
      read: (path) => (path.startsWith("site/docs/pages/es/") ? null : read(path)),
      shot,
      version: dev,
    }).map((f) => [f.path, f.html]),
  );

  it("has every written page in every language", () => {
    for (const page of pages.filter((p) => /^docs\/[^/]+\/(faq|board)\//.test(p.path))) {
      expect(page.html, page.path).not.toContain('data-testid="docs-fallback');
    }
  });

  it("marks pages without a translation and shows the English text", () => {
    const es = untranslated.get("docs/es/faq/index.html") ?? "";
    expect(es).toContain('data-testid="docs-fallback"');
    expect(es).toContain('<div class="docs-body" lang="en" dir="ltr">');
    const de = byPath.get("docs/de/faq/index.html") ?? "";
    expect(de).not.toContain('data-testid="docs-fallback"');
    expect(untranslated.get("docs/es/board/index.html")).not.toContain(
      'data-testid="docs-fallback"',
    );
  });

  it("adds the text written for a topic page after its sections, English where untranslated", () => {
    const de = byPath.get("docs/de/board/index.html") ?? "";
    const release = de.indexOf('id="release"');
    const extra = de.indexOf(
      '<div class="docs-extra"><p>**Release-Stand'.replace("**", "<strong>"),
    );
    expect(release).toBeGreaterThan(0);
    expect(extra).toBeGreaterThan(release);
    expect(extra).toBeLessThan(de.indexOf('id="sessions"'));
    expect(de).not.toContain('data-testid="docs-fallback-partial"');
    // The forge log moved from a page of "All repos" to the status page (#933).
    expect(de).not.toContain('id="activity"');
    const status = byPath.get("docs/de/status/index.html") ?? "";
    expect(status.indexOf("Schreibzugriffs des Orchestrators")).toBeGreaterThan(
      status.indexOf('id="activity"'),
    );
    expect(status.indexOf('id="activity"')).toBeGreaterThan(0);
    const es = untranslated.get("docs/es/board/index.html") ?? "";
    expect(es).toContain('data-testid="docs-fallback-partial"');
    expect(es).toContain('<div class="docs-extra" lang="en" dir="ltr">');
    const settings = byPath.get("docs/de/settings/index.html") ?? "";
    expect(settings.indexOf("Token-Assistenten")).toBeGreaterThan(
      settings.indexOf('id="group-accounts"'),
    );
    expect(settings.indexOf("Token-Assistenten")).toBeLessThan(
      settings.indexOf('id="group-agents"'),
    );
  });

  it("parses supplements by place and rejects text outside a place", () => {
    const parts = parseSupplement(
      "<!-- after: now -->\n\nOne.\n\n<!-- after: end -->\nTwo.\n",
      "x.md",
    );
    expect([...parts]).toEqual([
      ["now", "One."],
      ["end", "Two."],
    ]);
    expect(() => parseSupplement("Loose.\n<!-- after: now -->\nOne.", "x.md")).toThrow(/before/);
    expect(() =>
      parseSupplement("<!-- after: a -->\nOne.\n<!-- after: a -->\nTwo.", "x.md"),
    ).toThrow(/twice/);
  });

  it("lists the developer docs as one localized link on user pages, in full on developer pages", () => {
    const de = byPath.get("docs/de/board/index.html") ?? "";
    const nav = de.slice(
      de.indexOf('<nav id="docs-nav"'),
      de.indexOf("</nav>", de.indexOf('<nav id="docs-nav"')),
    );
    expect(nav).toContain("Entwickler-Doku (Englisch) →");
    expect(nav).not.toContain("docs-nav-docs-dev-daemon");
    const home = byPath.get("docs/de/index.html") ?? "";
    expect(home).toContain(">Einstieg</h3>");
    expect(home).not.toContain(">Start here</h3>");
    const daemon = byPath.get("docs/dev/daemon/index.html") ?? "";
    expect(daemon).toContain('data-testid="docs-nav-docs-dev-daemon"');
  });

  it("links to GitHub only once the repository is public", () => {
    const closed = byPath.get("docs/dev/daemon/index.html") ?? "";
    expect(closed).not.toContain("github.com/silvio-l/gitoodo");
    const open = renderDocs({ read, shot, version: dev, publicRepo: true });
    const daemon = open.find((f) => f.path === "docs/dev/daemon/index.html")?.html ?? "";
    expect(daemon).toContain('href="https://github.com/silvio-l/gitoodo/edit/main/docs/daemon.md"');
    expect(daemon).toContain('data-testid="docs-github"');
  });

  it("shares the site's social preview: site name, locale and og.png only when built", () => {
    const de = byPath.get("docs/de/index.html") ?? "";
    expect(de).toContain('<meta property="og:site_name" content="Gitoodo">');
    expect(de).toContain('<meta property="og:locale" content="de_DE">');
    expect(de).toContain('<meta property="og:locale:alternate" content="ar_AR">');
    expect(de).not.toContain("og:image");
    const withImage = renderDocs({ read, shot, version: dev, ogImage: true });
    const page = withImage.find((f) => f.path === "docs/de/index.html")?.html ?? "";
    expect(page).toContain('<meta property="og:image" content="https://gitoodo.com/og.png">');
    expect(page).toContain('<meta name="twitter:card" content="summary_large_image">');
    // English-only developer pages name no other locale.
    const daemon = withImage.find((f) => f.path === "docs/dev/daemon/index.html")?.html ?? "";
    expect(daemon).toContain('<meta property="og:locale" content="en_US">');
    expect(daemon).not.toContain("og:locale:alternate");
  });

  it("keeps the developer docs in English with a note", () => {
    const html = byPath.get("docs/dev/daemon/index.html") ?? "";
    expect(html).toContain('<html lang="en" dir="ltr">');
    expect(html).toContain("The developer docs are in English only.");
  });

  it("has every guide in every language with its own description, a capture and the download link", () => {
    const descriptions = new Set<string>();
    for (const lang of SITE_LANGS) {
      const base = lang === "en" ? "docs/" : `docs/${lang}/`;
      const home = byPath.get(`${base}index.html`) ?? "";
      const landing = lang === "en" ? "" : `${lang}/`;
      for (const guide of GUIDES) {
        const path = `${base}${guide}/index.html`;
        const html = byPath.get(path) ?? "";
        expect(html, path).not.toContain('data-testid="docs-fallback');
        expect(html.match(/<h1[ >]/g)?.length, path).toBe(1);
        expect(html, path).toMatch(/<img [^>]*src="[^"]*shots\//);
        expect(html, path).toContain(
          `href="../../${lang === "en" ? "" : "../"}${landing}#download"`,
        );
        expect(home, path).toContain(`href="${guide}/"`);
        const description = /<meta name="description" content="([^"]*)">/.exec(html)?.[1] ?? "";
        expect(description.length, path).toBeGreaterThan(0);
        expect(descriptions.has(description), path).toBe(false);
        descriptions.add(description);
      }
    }
  });

  it("takes a page's own description from its first line and rejects one above the limit", () => {
    const own = splitDescription("<!-- description: Short. -->\n\n# Title\n", "x.md");
    expect(own).toEqual({ description: "Short.", markdown: "# Title\n" });
    expect(splitDescription("# Title\n", "x.md")).toEqual({
      description: null,
      markdown: "# Title\n",
    });
    const long = `<!-- description: ${"a".repeat(DESCRIPTION_LIMIT + 1)} -->\n# Title\n`;
    expect(() => splitDescription(long, "x.md")).toThrow(/x\.md/);
  });

  it("shows a quiet install link to the landing page's download section, as a notice before launch", () => {
    const en = byPath.get("docs/getting-started/index.html") ?? "";
    expect(en).toContain(
      '<a class="docs-install" href="../../#download" data-testid="docs-install">Install</a>',
    );
    const de = byPath.get("docs/de/getting-started/index.html") ?? "";
    expect(de).toContain(
      '<a class="docs-install" href="../../../de/#download" data-testid="docs-install">Installieren</a>',
    );
    const prelaunch = renderDocs({
      read,
      shot,
      version: { label: "dev", released: false, after: null },
    });
    const soon = (path: string) => prelaunch.find((f) => f.path === path)?.html ?? "";
    expect(soon("docs/getting-started/index.html")).toContain(
      'data-testid="docs-install">Get notified</a>',
    );
    expect(soon("docs/de/getting-started/index.html")).toContain(
      'data-testid="docs-install">Benachrichtigen</a>',
    );
  });

  it("links every page with previous and next in reading order", () => {
    const intro = byPath.get("docs/introduction/index.html") ?? "";
    expect(intro).toContain('href="../" rel="prev"');
    expect(intro).toContain('href="../getting-started/" rel="next"');
  });

  it("generates the settings reference from the settings structure", () => {
    const html = byPath.get("docs/settings/index.html") ?? "";
    for (const id of ["group-accounts", "group-general", "setting-mode", "setting-log"]) {
      expect(idsOf(html).has(id), id).toBe(true);
    }
  });

  it("generates the CLI page from the usage text", () => {
    const html = byPath.get("docs/dev/cli/index.html") ?? "";
    expect(html).toContain("gitoodo dispatcher");
    expect(html).toContain('id="gitoodo-mcp"');
    expect(html).toContain('href="../dispatcher/"');
  });

  it("builds a search index of user and developer pages per language", () => {
    const index = JSON.parse(byPath.get("docs/search/de.json") ?? "[]") as {
      u: string;
      t: string;
    }[];
    expect(index.some((e) => e.u === "de/board/")).toBe(true);
    expect(index.some((e) => e.u === "dev/cli/")).toBe(true);
    expect(index.length).toBe(USER_PAGES.length + DEV_PAGES.length);
  });

  it("resolves every link and anchor between the docs pages", () => {
    const all = new Map(byPath);
    // Files the landing page build provides next to the docs; the landing page has its download
    // section, the target of the header's "Install" and the guides' closing links.
    for (const lang of SITE_LANGS) {
      const base = lang === "en" ? "" : `${lang}/`;
      all.set(`${base}index.html`, '<section id="download"></section>');
      all.set(`${base}privacy/index.html`, "");
    }
    for (const file of ["favicon.svg", "assets/docs.css", "assets/docs.js"]) all.set(file, "");
    for (const f of readdirSync(join(root, "site", "shots"))) all.set(`shots/${f}`, "");
    expect(
      checkLinks(
        all,
        pages.map((p) => p.path),
      ),
    ).toEqual([]);
  });
});

describe("link check", () => {
  const files = new Map([
    ["docs/index.html", '<a href="a/">A</a><a href="a/#two">two</a>'],
    ["docs/a/index.html", '<h2 id="two">Two</h2><img src="../../shots/x.png" alt="">'],
    ["shots/x.png", ""],
  ]);

  it("accepts existing files and anchors", () => {
    expect(checkLinks(files, ["docs/index.html", "docs/a/index.html"])).toEqual([]);
  });

  it("reports a missing page, a missing anchor and a folder without its slash", () => {
    const broken = new Map(files);
    broken.set(
      "docs/b/index.html",
      '<a href="../c/">c</a><a href="../a/#three">x</a><a href="../a">y</a><a href="#here">z</a><p id="here"></p>',
    );
    const problems = checkLinks(broken, ["docs/b/index.html"]).map((p) => p.reason);
    expect(problems).toEqual([
      "no file docs/c/index.html",
      'no id "three" in docs/a/index.html',
      "no file docs/a (add a trailing slash)",
    ]);
  });

  it("ignores external addresses and text inside code", () => {
    const html =
      '<a href="https://example.org/x">x</a><a href="mailto:a@b.c">m</a><code>&lt;a href="nowhere/"&gt;</code>';
    expect(linksOf(html)).toEqual(["https://example.org/x", "mailto:a@b.c"]);
  });

  it("reads srcset entries", () => {
    expect(linksOf('<source srcset="a.png 1x, b.png 2x">')).toEqual(["a.png", "b.png"]);
  });
});

describe("pre-launch docs", () => {
  it("say under the install heading that the commands work from the first release on", () => {
    const read = (path: string): string | null => {
      try {
        return readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
      } catch {
        return null;
      }
    };
    const files = renderDocs({
      read,
      shot: () => null,
      version: { label: "dev", released: false, after: null },
    });
    const pages = files.filter((f) => f.path.endsWith("getting-started/index.html"));
    expect(pages).toHaveLength(SITE_LANGS.length);
    for (const page of pages) {
      expect(page.html, page.path).toMatch(
        /<h2 id="(?:install|installieren)">[^]*?<\/h2>\n<p class="docs-note" role="note" data-testid="docs-prelaunch-install">/,
      );
    }
    const dev = renderDocs({
      read,
      shot: () => null,
      version: { label: "dev", released: false, after: "0.1.0" },
    });
    expect(dev.some((f) => f.html.includes("docs-prelaunch-install"))).toBe(false);
  });
});

describe("docs version badge", () => {
  it("names no release on the pre-launch site and refuses one there", () => {
    expect(docsVersion({ packageVersion: "0.1.0", prelaunch: true })).toEqual({
      label: "dev",
      released: false,
      after: null,
    });
    expect(() =>
      docsVersion({ packageVersion: "0.1.0", prelaunch: true, gitTag: "v0.1.0" }),
    ).toThrow(/pre-launch/);
    expect(() =>
      docsVersion({
        packageVersion: "0.1.0",
        prelaunch: true,
        releases: { release: { version: "0.1.0" } },
      }),
    ).toThrow(/pre-launch/);
  });

  it("shows dev without a tag, after the released or package version", () => {
    expect(docsVersion({ packageVersion: "0.1.0" })).toEqual({
      label: "dev",
      released: false,
      after: "0.1.0",
    });
    expect(
      docsVersion({ packageVersion: "0.1.0", releases: { release: { version: "1.2.0" } } }).after,
    ).toBe("v1.2.0");
  });

  it("takes the release tag from the release hook before the git tag", () => {
    expect(docsVersion({ envTag: "v1.3.0", gitTag: "v1.2.0", packageVersion: "1.3.0" }).label).toBe(
      "v1.3.0",
    );
    expect(docsVersion({ gitTag: "v1.2.0", packageVersion: "1.2.0" })).toEqual({
      label: "v1.2.0",
      released: true,
      after: null,
    });
  });

  it("refuses a tag that is not a release or disagrees with releases.json", () => {
    expect(() => docsVersion({ envTag: "nightly", packageVersion: "1.0.0" })).toThrow(
      /release tag/,
    );
    expect(() =>
      docsVersion({
        envTag: "v1.3.0",
        releases: { release: { version: "1.2.0" } },
        packageVersion: "1.3.0",
      }),
    ).toThrow(/releases.json/);
  });

  it("reads the release of releases.json only when one is named", () => {
    expect(releasedVersion({ release: null })).toBeNull();
    expect(releasedVersion(undefined)).toBeNull();
    expect(releasedVersion({ release: { version: "2.0.0" } })).toBe("2.0.0");
    // The release manifest of scripts/release-manifest.py, copied over unchanged.
    expect(releasedVersion({ version: "2.1.0", downloads: {} })).toBe("2.1.0");
  });

  it("shows the version on every page", () => {
    const tagged = renderDocs({
      read,
      shot,
      version: { label: "v1.2.3", released: true, after: null },
    }).filter((f) => f.path.endsWith(".html"));
    for (const page of tagged) {
      expect(page.html, page.path).toContain('<meta name="docs-version" content="v1.2.3">');
      expect(page.html, page.path).toContain('data-version="v1.2.3"');
    }
  });
});

describe("content helpers", () => {
  it("reads the usage text gitoodo --help prints", () => {
    const usage = parseUsage(read("crates/cli/src/main.rs") ?? "");
    expect(usage.startsWith("usage:")).toBe(true);
    expect(cliCommands(usage).some((c) => c.synopsis.startsWith("gitoodo dispatcher"))).toBe(true);
    expect(() => parseUsage("fn main() {}")).toThrow(/USAGE/);
  });

  it("rewrites the link schemes of written pages", () => {
    const link = writtenLinker("de", "docs/de/faq/");
    expect(link("doc:board#now")).toBe("../board/#now");
    expect(link("dev:cli")).toBe("../../dev/cli/");
    expect(link("site:de/privacy/")).toBe("../../../de/privacy/");
    expect(link("https://example.org")).toBe("https://example.org");
  });

  it("computes folder-relative links", () => {
    expect(relative("docs/de/board/", "docs/dev/cli/")).toBe("../../dev/cli/");
    expect(relative("docs/", "docs/")).toBe("./");
    expect(relative("docs/dev/cli/", "")).toBe("../../../");
  });

  it("drops issue references from document titles", () => {
    expect(cleanTitle("Dispatcher (#12)")).toBe("Dispatcher");
    expect(cleanTitle("Status model")).toBe("Status model");
  });

  it("renders code blocks with a copy button and headings with anchors", () => {
    const out = renderMarkdown("# T\n\n## A b\n\n```sh\necho <x>\n```\n", {
      link: (h) => h,
      copy: "Copy",
      testid: "t",
    });
    expect(out.title).toBe("T");
    expect(out.headings).toEqual([{ level: 2, text: "A b", id: "a-b" }]);
    expect(out.html).toContain("echo &lt;x&gt;");
    expect(out.html).toContain("data-copy");
  });

  it("keeps an explicit anchor on a translated heading (#914)", () => {
    const out = renderMarkdown("# T\n\n## 安装 {#install}\n", {
      link: (h) => h,
      copy: "Copy",
      testid: "t",
    });
    expect(out.headings).toEqual([{ level: 2, text: "安装", id: "install" }]);
    expect(out.html).not.toContain("{#install}");
  });
});

describe("docs header preferences", () => {
  const page = (path: string): string => pages.find((p) => p.path === path)?.html ?? "";

  it("offers the landing page's language and theme switch", () => {
    const de = page("docs/de/board/index.html");
    expect(de).toContain('<details class="langs" name="header-popover" data-langs');
    expect(de).toContain('data-testid="docs-theme"');
    expect(de).toContain('href="../../board/" hreflang="en" lang="en" data-lang="en"');
    expect(de).toMatch(/hreflang="de"[^>]*aria-current="page"/);
  });

  it("sends English-only pages to each language's docs home", () => {
    const dev = pages.find(
      (p) => p.path.startsWith("docs/dev/") && p.path !== "docs/dev/index.html",
    );
    expect(dev).toBeDefined();
    expect(dev?.html).toMatch(/href="(\.\.\/)+de\/" hreflang="de" lang="de" data-lang="de"/);
  });
});
