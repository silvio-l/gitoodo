// Builds the static landing page into site/dist (GitHub Pages under the custom domain gitoodo.com).
// Run with `npm run site:build`; Node strips the types of this file, Vite's module runner loads
// the renderer and bundles the browser script. Needs no secrets and no network.

import { createHash } from "node:crypto";
import {
  appendFileSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { build, runnerImport } from "vite";

import { buildDocs } from "./docs/build.ts";
import { siteFiles } from "./docs/files.ts";
import { cnameFile } from "./src/domain.ts";
import { ROBOTS_FILE, robotsTxt, SITEMAP_FILE, sitemapEntries, sitemapXml } from "./src/sitemap.ts";

interface Size {
  width: number;
  height: number;
}

/** A WebP rendering of a capture (file below shots/, pixel width for srcset). */
interface WebpVariant {
  file: string;
  width: number;
}

interface ShotFile extends Size {
  webp?: WebpVariant[];
}

/** One rendering of the hero video (file names relative to video/). */
interface VideoVariant extends Size {
  mp4: string;
  webm: string | null;
  poster: string;
  /** WebVTT with the burned-in captions as text, if rendered. */
  vtt: string | null;
}

/**
 * The hero video: the unsuffixed English files plus one variant per site language
 * (gitoodo-flow.<lang>.*, see site/video-src/render.sh). A page picks `byLang[lang]` and falls
 * back to the unsuffixed files.
 */
interface VideoFiles extends VideoVariant {
  byLang: Record<string, VideoVariant>;
}

/** Where the contact widget posts (site/src/contact.ts). */
interface Relay {
  url: string;
  sender: string;
}

interface PagesModule {
  renderPages: (
    shotSize: (file: string) => ShotFile | null,
    media: {
      video: VideoFiles | null;
      ogImage: boolean;
      relay: Relay;
      release: unknown;
      community: unknown;
      publicRepo: boolean;
      prelaunch: boolean;
    },
  ) => { path: string; html: string }[];
  parseReleases: (json: unknown) => { version: string } | null;
  siteRelease: (
    release: { version: string } | null,
    mode: { production: boolean; prelaunch: boolean },
  ) => { version: string } | null;
  parseCommunity: (json: unknown) => readonly unknown[];
  resolveRelay: (production: boolean, env: Record<string, string | undefined>) => Relay;
  renderSpecPages: (specMd: string) => { path: string; html: string }[];
  renderNotFoundPages: (media: {
    video: null;
    ogImage: boolean;
    relay: Relay;
    community: unknown;
    prelaunch: boolean;
  }) => { path: string; html: string }[];
  themeCss: (css: string) => string;
}

/** Width and height from a PNG's IHDR chunk (bytes 16 to 23). */
function pngSize(file: string): Size {
  const head = readFileSync(file).subarray(0, 24);
  return { width: head.readUInt32BE(16), height: head.readUInt32BE(20) };
}

/** Width and height of a baseline or progressive JPEG from its first SOF marker. */
function jpegSize(file: string): Size {
  const buf = readFileSync(file);
  let i = 2;
  while (i + 9 < buf.length) {
    const marker = buf[i + 1] ?? 0;
    const length = buf.readUInt16BE(i + 2);
    if (marker >= 0xc0 && marker <= 0xcf && marker !== 0xc4 && marker !== 0xc8 && marker !== 0xcc) {
      return { width: buf.readUInt16BE(i + 7), height: buf.readUInt16BE(i + 5) };
    }
    i += 2 + length;
  }
  throw new Error(`no frame header in ${file}`);
}

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const site = join(root, "site");
const out = join(site, "dist");
// Captures of the browser demo by scripts/site-shots.mjs (site/TASTE.md).
const shots = join(site, "shots");

// `--production` posts as the live sender; every other build as the test sender of the local
// preview. `--prelaunch` (or GITOODO_SITE_PRELAUNCH=1) is the public site before the first release
// (docs/release.md, "Pre-launch site"): "coming soon" instead of downloads; it links the repository
// like the public-repo build (deep links may end on a 404 until the code is merged there).
const production = process.argv.includes("--production");
const prelaunch =
  process.argv.includes("--prelaunch") || process.env.GITOODO_SITE_PRELAUNCH === "1";
// The app's switch for its GitHub links (also the docs'); the pre-launch site links it as well.
const publicRepo = prelaunch || process.env.VITE_REPO_PUBLIC === "1";

rmSync(out, { recursive: true, force: true });
mkdirSync(join(out, "assets"), { recursive: true });
mkdirSync(join(out, "shots"), { recursive: true });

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
      entry: join(site, "src", "client.ts"),
      formats: ["iife"],
      name: "gitoodoSite",
      fileName: () => "client.js",
    },
  },
});

// The WebGL layers of the system graphic and the hero (#748): two ES modules that share one
// three.js chunk; client.js loads them lazily as module scripts.
await build({
  configFile: false,
  root,
  logLevel: "warn",
  publicDir: false,
  build: {
    outDir: join(out, "assets"),
    emptyOutDir: false,
    target: "es2022",
    modulePreload: false,
    chunkSizeWarningLimit: 600,
    rolldownOptions: {
      input: {
        system: join(site, "src", "system", "system.ts"),
        hero: join(site, "src", "system", "hero.ts"),
      },
      output: {
        format: "es",
        entryFileNames: "[name].js",
        chunkFileNames: "three-[hash].js",
        // The minifier drops three.js's license comment; keep the notice in the shipped file.
        postBanner: (chunk) =>
          chunk.isEntry ? "" : "/*! three.js | MIT License | https://github.com/mrdoob/three.js */",
      },
    },
  },
});

copyFileSync(join(root, "assets", "brand", "gitoodo-mark.svg"), join(out, "favicon.svg"));
// The app icon as the image of the landing pages' structured data (render.ts APP_ICON).
copyFileSync(join(root, "assets", "brand", "gitoodo-app-icon.png"), join(out, "gitoodo-icon.png"));
writeFileSync(join(out, ".nojekyll"), "");
// The custom domain (gitoodo.com): GitHub Pages drops it on a branch push without this file.
writeFileSync(join(out, "CNAME"), cnameFile());

// The one-line installers and uninstallers (#562 macOS, #564 Windows), served beside the page;
// not before the first release, when they would only fetch a missing download.
for (const script of prelaunch
  ? []
  : ["install.sh", "uninstall.sh", "install.ps1", "uninstall.ps1"]) {
  copyFileSync(join(root, "scripts", script), join(out, script));
}

// Static "orchestrated with Gitoodo" badge for READMEs (#712); no external requests.
mkdirSync(join(out, "badge"), { recursive: true });
copyFileSync(
  join(site, "badge", "orchestrated-with-gitoodo.svg"),
  join(out, "badge", "orchestrated-with-gitoodo.svg"),
);

// The app's provider marks for the support section, named by the app's way ids.
const supportLogos = { github: "github-sponsors", kofi: "kofi", paypal: "paypal" } as const;
mkdirSync(join(out, "assets", "support"), { recursive: true });
for (const [way, file] of Object.entries(supportLogos)) {
  copyFileSync(
    join(root, "src", "assets", "support", `${file}.svg`),
    join(out, "assets", "support", `${way}.svg`),
  );
}

// WebP renderings by scripts/site-shots-webp.mjs, used only while their PNG matches webp.json.
const webpManifest = existsSync(join(shots, "webp.json"))
  ? (JSON.parse(readFileSync(join(shots, "webp.json"), "utf8")) as Record<string, string>)
  : {};
const shotHash = (file: string): string =>
  createHash("sha256").update(readFileSync(file)).digest("hex").slice(0, 16);
const sizes = new Map<string, ShotFile>();
const staleWebp: string[] = [];
for (const file of readdirSync(shots).filter((f) => f.endsWith(".png"))) {
  copyFileSync(join(shots, file), join(out, "shots", file));
  const size = pngSize(join(shots, file));
  const base = file.slice(0, -4);
  const half = Math.round(size.width / 2);
  const variants = [
    { file: `${base}.${String(half)}w.webp`, width: half },
    { file: `${base}.webp`, width: size.width },
  ];
  const present = variants.every((v) => existsSync(join(shots, v.file)));
  if (present && webpManifest[file] === shotHash(join(shots, file))) {
    for (const v of variants) copyFileSync(join(shots, v.file), join(out, "shots", v.file));
    sizes.set(file, { ...size, webp: variants });
  } else {
    if (file.includes("-dark-")) staleWebp.push(file);
    sizes.set(file, size);
  }
}
if (staleWebp.length > 0) {
  console.warn(
    `site: ${String(staleWebp.length)} dark captures without a current WebP (PNG only) – run node scripts/site-shots-webp.mjs`,
  );
}

// Product video of the hero (rendered from site/video-src with HyperFrames), if present.
const videoDir = join(site, "video");
let video: VideoFiles | null = null;
if (
  existsSync(join(videoDir, "gitoodo-flow.mp4")) &&
  existsSync(join(videoDir, "gitoodo-flow.jpg"))
) {
  mkdirSync(join(out, "video"), { recursive: true });
  for (const file of readdirSync(videoDir).filter((f) => /\.(mp4|webm|jpg|vtt)$/.test(f))) {
    copyFileSync(join(videoDir, file), join(out, "video", file));
  }
  /** The files of `gitoodo-flow<suffix>.*`, or null without an mp4 and a poster. */
  const variant = (suffix: string): VideoVariant | null => {
    const name = (ext: string) => `gitoodo-flow${suffix}.${ext}`;
    const has = (ext: string) => existsSync(join(videoDir, name(ext)));
    if (!has("mp4") || !has("jpg")) return null;
    return {
      mp4: name("mp4"),
      webm: has("webm") ? name("webm") : null,
      poster: name("jpg"),
      vtt: has("vtt") ? name("vtt") : null,
      ...jpegSize(join(videoDir, name("jpg"))),
    };
  };
  const byLang: Record<string, VideoVariant> = {};
  for (const file of readdirSync(videoDir)) {
    const lang = /^gitoodo-flow\.([A-Za-z]{2,3}(?:-[A-Za-z0-9]+)*)\.mp4$/.exec(file)?.[1];
    const found = lang === undefined ? null : variant(`.${lang}`);
    if (lang !== undefined && found !== null) byLang[lang] = found;
  }
  const fallback = variant("");
  if (fallback !== null) video = { ...fallback, byLang };
}

const og = join(site, "og.png");
const ogImage = existsSync(og);
if (ogImage) copyFileSync(og, join(out, "og.png"));

const { module } = await runnerImport<PagesModule>(join(site, "src", "pages.ts"), {
  configFile: false,
  root,
  logLevel: "warn",
});
// The stylesheet with its dark blocks rewritten for the theme switch (data-theme on <html>).
writeFileSync(
  join(out, "assets", "site.css"),
  module.themeCss(readFileSync(join(site, "src", "site.css"), "utf8")),
);
// The system graphic's styles (#748); they carry their own data-theme rules.
appendFileSync(
  join(out, "assets", "site.css"),
  readFileSync(join(site, "src", "system", "system.css")),
);
// GITOODO_SITE_RELAY_URL / GITOODO_SITE_RELAY_SENDER override the sender of either build.
const relay = module.resolveRelay(production, process.env);
// The installers the page offers (PRD #147, 3c): the page's own form or the release manifest of
// scripts/release-manifest.py. A broken file fails the build instead of shipping a dead download
// button. `{ "release": null }` (no release yet) builds as a local preview or, on purpose, as the
// pre-launch site; the release's public build (`--production`, scripts/release-site.sh) refuses
// it, so a published page offers either an installer or an honest "coming soon".
const release = module.siteRelease(
  module.parseReleases(JSON.parse(readFileSync(join(site, "releases.json"), "utf8")) as unknown),
  { production, prelaunch },
);
// The footer's community column: only real places; an entry without a URL is left out.
const community = module.parseCommunity(
  JSON.parse(readFileSync(join(site, "community.json"), "utf8")) as unknown,
);
// The question format page is generated from its single source on every build (#703).
const specMd = readFileSync(join(root, "docs", "question-format.md"), "utf8");
for (const page of [
  ...module.renderPages((file) => sizes.get(file) ?? null, {
    video,
    ogImage,
    relay,
    release,
    community,
    publicRepo,
    prelaunch,
  }),
  ...module.renderSpecPages(specMd),
  // /404.html (GitHub Pages serves it for any missing address) and the /en/ redirect.
  ...module.renderNotFoundPages({ video: null, ogImage, relay, community, prelaunch }),
]) {
  const target = join(out, page.path);
  mkdirSync(dirname(target), { recursive: true });
  writeFileSync(target, page.html);
}

// The docs below /docs/ (#745), generated from the app's help, settings, CLI and docs/*.md.
await buildDocs({ root, out, prelaunch, ogImage, shot: (file) => sizes.get(file) ?? null });

// For crawlers, from the pages just written (site/src/sitemap.ts): every indexable page with its
// language versions; redirects and the 404 page stay out.
writeFileSync(join(out, ROBOTS_FILE), robotsTxt());
// Ownership proof of gitoodo.com for the second search engine's webmaster tools (public by design).
copyFileSync(join(root, "site", "static", "BingSiteAuth.xml"), join(out, "BingSiteAuth.xml"));
const sitemap = sitemapEntries(siteFiles(out));
writeFileSync(join(out, SITEMAP_FILE), sitemapXml(sitemap));

// The hero's "what does it do?" link of the one-line install must land on the docs' install
// section, in every language.
for (const lang of ["", "de/", "zh-Hans/", "hi/", "es/", "ar/"]) {
  const html = readFileSync(join(out, lang, "index.html"), "utf8");
  const href = /<a href="([^"]+)" data-install-docs/.exec(html)?.[1];
  if (href === undefined) continue;
  const [path = "", anchor = ""] = href.split("#");
  const target = join(out, lang, path, "index.html");
  if (!existsSync(target) || !readFileSync(target, "utf8").includes(`id="${anchor}"`)) {
    throw new Error(
      `site: ${lang || "en/"}index.html links the install docs at ${href}, which is missing`,
    );
  }
}

console.log(
  `site: ${prelaunch ? "pre-launch build, " : ""}${String(sizes.size)} screenshots, contact sender ${relay.sender}, release ${release === null ? "none" : release.version}, video ${video === null ? "missing" : `found (${Object.keys(video.byLang).sort().join(", ") || "no languages"})`}, ${String(sitemap.length)} pages in the sitemap, pages written to ${out}`,
);
