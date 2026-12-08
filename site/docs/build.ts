// Builds the web docs (#745) into site/dist/docs: called by site/build.ts after the landing page,
// so the docs share its build, captures and favicon. Reads the sources (help topics through the
// module runner, Markdown documents, the CLI usage), the version (release tag or "dev") and checks
// every link of the docs before it returns; a broken link or anchor fails `npm run site:build`.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

import { build, runnerImport } from "vite";

import { siteFiles } from "./files.ts";

interface DocsVersion {
  label: string;
  released: boolean;
  after: string | null;
}

interface DocsModule {
  renderDocs: (input: {
    read: (path: string) => string | null;
    shot: (file: string) => { width: number; height: number } | null;
    version: DocsVersion;
    publicRepo: boolean;
    ogImage: boolean;
  }) => { path: string; html: string }[];
  docsVersion: (input: {
    envTag?: string | undefined;
    gitTag?: string | null | undefined;
    releases?: unknown;
    packageVersion: string;
    prelaunch?: boolean;
  }) => DocsVersion;
  checkLinks: (
    files: ReadonlyMap<string, string>,
    pages: Iterable<string>,
  ) => { page: string; href: string; reason: string }[];
  formatProblems: (problems: readonly { page: string; href: string; reason: string }[]) => string;
  themeCss: (css: string) => string;
}

/** The tag at HEAD, if the checkout is a tagged release commit. */
function tagAtHead(root: string): string | null {
  try {
    return execFileSync("git", ["describe", "--tags", "--exact-match", "--match", "v*"], {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return null;
  }
}

/** Loads the docs modules (the generator, the version and the link check) through Vite. */
export async function loadDocs(root: string): Promise<DocsModule> {
  const { module } = await runnerImport<DocsModule>(join(root, "site", "src", "docs", "entry.ts"), {
    configFile: false,
    root,
    logLevel: "warn",
  });
  return module;
}

/** Problems of the docs pages' links, checked against every file of `out`. */
export function docsLinkProblems(docs: DocsModule, out: string): string | null {
  const files = siteFiles(out);
  const pages = [...files.keys()].filter((p) => p.startsWith("docs/") && p.endsWith(".html"));
  const problems = docs.checkLinks(files, pages);
  if (problems.length === 0) return null;
  return `${String(problems.length)} broken links in the docs:\n${docs.formatProblems(problems)}`;
}

export async function buildDocs(options: {
  root: string;
  out: string;
  /** The pre-launch site (site/build.ts `--prelaunch`): the badge names no release; repo links on. */
  prelaunch?: boolean;
  /** site/og.png is beside the pages: the docs share it as their social preview. */
  ogImage?: boolean;
  shot: (file: string) => { width: number; height: number } | null;
}): Promise<void> {
  const { root, out } = options;
  const docs = await loadDocs(root);

  await build({
    configFile: false,
    root,
    logLevel: "warn",
    publicDir: false,
    build: {
      outDir: join(out, "assets"),
      emptyOutDir: false,
      target: "es2022",
      lib: {
        entry: join(root, "site", "src", "docs", "client.ts"),
        formats: ["iife"],
        name: "gitoodoDocs",
        fileName: () => "docs.js",
      },
    },
  });
  // Dark rules also follow an explicit theme choice (data-theme), as on the landing page.
  writeFileSync(
    join(out, "assets", "docs.css"),
    docs.themeCss(readFileSync(join(root, "site", "src", "docs", "docs.css"), "utf8")),
  );

  const releasesFile = join(root, "site", "releases.json");
  const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as { version: string };
  const version = docs.docsVersion({
    envTag: process.env.GITOODO_DOCS_VERSION,
    gitTag: tagAtHead(root),
    releases: existsSync(releasesFile)
      ? (JSON.parse(readFileSync(releasesFile, "utf8")) as unknown)
      : undefined,
    packageVersion: pkg.version,
    prelaunch: options.prelaunch ?? false,
  });

  const read = (path: string): string | null => {
    const file = join(root, path);
    return existsSync(file) ? readFileSync(file, "utf8") : null;
  };
  // The app's switch for its GitHub links; the pre-launch site links the repository as well.
  const publicRepo = options.prelaunch === true || process.env.VITE_REPO_PUBLIC === "1";
  const files = docs.renderDocs({
    read,
    shot: options.shot,
    version,
    publicRepo,
    ogImage: options.ogImage ?? false,
  });
  for (const file of files) {
    const target = join(out, file.path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, file.html);
  }

  const problems = docsLinkProblems(docs, out);
  if (problems !== null) throw new Error(problems);
  console.log(
    `docs: ${String(files.filter((f) => f.path.endsWith(".html")).length)} pages, version ${version.label}, links checked`,
  );
}
