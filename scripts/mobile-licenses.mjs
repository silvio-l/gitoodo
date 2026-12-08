#!/usr/bin/env node
// The licences of the third-party code the phone app ships (docs/mobile.md, "Licences"), written
// to src/mobile/licenses.json, which the app's settings show under "Open-source licences".
//
//   node scripts/mobile-licenses.mjs
//
// Run it after a dependency of the phone app changed (src/mobile/licenses.test.ts fails while a
// listed version is no longer in Cargo.lock or package-lock.json). It needs:
// - cargo with the crates downloaded (`cargo fetch`): the Rust crates of src-mobile on Android
//   and iOS, normal dependencies only (build and dev dependencies are not shipped), each with the
//   licence files it ships; a crate without one gets the standard text of a licence it offers
//   (scripts/licenses/, the copyright line from its authors);
// - npm and vite: the npm packages that end up in the phone page's bundle, read from the
//   sources of a build with source maps (into a temporary folder);
// - the Android SDK and a JDK 21 (JAVA_HOME, ANDROID_HOME as for `npm run mobile:android`): the
//   Maven libraries of the release build (Gradle's runtime classpath), with the licence their POM
//   names; Maven packages carry no licence text, so the Apache 2.0 text is added once for them.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";

const root = join(import.meta.dirname, "..");
const out = join(root, "src/mobile/licenses.json");
const templates = join(root, "scripts/licenses");
const LICENCE_FILE = /^(licen[cs]e|copying|notice|copyright)/i;
// A crate without licence files gets the first of these it offers.
const PREFERRED = ["MIT", "Apache-2.0", "BSD-3-Clause", "MPL-2.0"];

const texts = [];
const textIndex = new Map();
function textId(text) {
  const clean = text.replace(/\r\n/g, "\n").trim();
  let id = textIndex.get(clean);
  if (id === undefined) {
    id = texts.length;
    texts.push(clean);
    textIndex.set(clean, id);
  }
  return id;
}

function template(spdx, holders) {
  return readFileSync(join(templates, `${spdx}.txt`), "utf8").replace("{holders}", holders);
}

function licenceFiles(dir) {
  return readdirSync(dir)
    .filter((name) => LICENCE_FILE.test(name))
    .sort()
    .map((name) => join(dir, name));
}

function rustCrates() {
  const found = new Map();
  for (const target of ["aarch64-linux-android", "aarch64-apple-ios"]) {
    const meta = JSON.parse(
      execFileSync(
        "cargo",
        [
          "metadata",
          "--format-version",
          "1",
          "--filter-platform",
          target,
          "--manifest-path",
          join(root, "src-mobile/Cargo.toml"),
        ],
        { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
      ),
    );
    const packages = new Map(meta.packages.map((p) => [p.id, p]));
    const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
    const start = meta.packages.find((p) => p.name === "gitoodo-mobile").id;
    const seen = new Set();
    const stack = [start];
    while (stack.length > 0) {
      const id = stack.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      for (const dep of nodes.get(id).deps) {
        if (dep.dep_kinds.some((kind) => kind.kind === null)) stack.push(dep.pkg);
      }
    }
    for (const id of seen) {
      const p = packages.get(id);
      if (p.source === null) continue; // the workspace's own crates
      const key = `${p.name}@${p.version}`;
      if (found.has(key)) continue;
      const files = licenceFiles(dirname(p.manifest_path));
      let ids = files.map((file) => textId(readFileSync(file, "utf8")));
      if (ids.length === 0) {
        const offered = (p.license ?? "").split(/\s+OR\s+|\//).map((s) => s.trim());
        const spdx = PREFERRED.find((l) => offered.includes(l));
        if (spdx === undefined) {
          throw new Error(
            `${key} ships no licence file and offers no known licence (${p.license})`,
          );
        }
        const holders = (p.authors ?? []).map((a) => a.replace(/\s*<[^>]*>/, "")).join(", ");
        ids = [textId(template(spdx, holders || `the ${p.name} authors`))];
      }
      found.set(key, {
        name: p.name,
        version: p.version,
        kind: "crate",
        license: p.license ?? "",
        url: p.repository ?? `https://crates.io/crates/${p.name}`,
        texts: ids,
      });
    }
  }
  return [...found.values()];
}

function npmPackages() {
  const dir = mkdtempSync(join(tmpdir(), "gitoodo-licences-"));
  try {
    execFileSync(
      "npx",
      ["vite", "build", "--mode", "mobile-app", "--sourcemap", "--outDir", dir, "--emptyOutDir"],
      { cwd: root, stdio: "ignore" },
    );
    const names = new Set();
    const maps = readdirSync(join(dir, "assets")).filter((f) => f.endsWith(".map"));
    for (const map of maps) {
      for (const source of JSON.parse(readFileSync(join(dir, "assets", map), "utf8")).sources) {
        const match = /node_modules\/((?:@[^/]+\/)?[^/]+)\//.exec(source);
        if (match) names.add(match[1]);
      }
    }
    return [...names].sort().map((name) => {
      const folder = join(root, "node_modules", name);
      const pkg = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
      const files = licenceFiles(folder);
      if (files.length === 0) throw new Error(`npm package ${name} ships no licence file`);
      const repo = typeof pkg.repository === "string" ? pkg.repository : pkg.repository?.url;
      return {
        name,
        version: pkg.version,
        kind: "npm",
        license: pkg.license ?? "",
        url: (repo ?? `https://www.npmjs.com/package/${name}`).replace(/^git\+/, ""),
        texts: files.map((file) => textId(readFileSync(file, "utf8"))),
      };
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function mavenLibraries() {
  const android = join(root, "src-mobile/gen/android");
  const java = process.env.JAVA_HOME;
  const tree = execFileSync(
    join(android, "gradlew"),
    [
      "-q",
      ...(java ? [`-Dorg.gradle.java.home=${java}`] : []),
      ":app:dependencies",
      "--configuration",
      "universalReleaseRuntimeClasspath",
    ],
    { cwd: android, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  const coords = new Map();
  for (const line of tree.split("\n")) {
    const match = /[-\\]-- ([\w.-]+):([\w.-]+)(?::([\w.+-]+))?(?: -> ([\w.+-]+))?/.exec(line);
    if (!match) continue;
    const version = match[4] ?? match[3];
    if (version === undefined) continue;
    coords.set(`${match[1]}:${match[2]}@${version}`, {
      group: match[1],
      artifact: match[2],
      version,
    });
  }
  const cache = join(homedir(), ".gradle/caches/modules-2/files-2.1");
  const apache = textId(readFileSync(join(templates, "Apache-2.0.txt"), "utf8"));
  return [...coords.values()]
    .sort((a, b) => `${a.group}:${a.artifact}`.localeCompare(`${b.group}:${b.artifact}`))
    .map(({ group, artifact, version }) => {
      const folder = join(cache, group, artifact, version);
      const pom = existsSync(folder)
        ? readdirSync(folder)
            .map((hash) => join(folder, hash))
            .flatMap((d) => readdirSync(d).map((f) => join(d, f)))
            .find((f) => f.endsWith(".pom"))
        : undefined;
      if (pom === undefined) throw new Error(`no POM for ${group}:${artifact}:${version}`);
      const xml = readFileSync(pom, "utf8");
      const licences = [
        ...xml.matchAll(/<license>[\s\S]*?<name>([^<]+)<\/name>(?:[\s\S]*?<url>([^<]+)<\/url>)?/g),
      ];
      const license = licences.map((m) => m[1].trim()).join(" / ") || parentLicence(xml, cache);
      const apacheNamed = /apache/i.test(license);
      return {
        name: `${group}:${artifact}`,
        version,
        kind: "maven",
        license,
        url:
          licences[0]?.[2]?.trim() ??
          `https://maven.google.com/web/index.html#${group}:${artifact}`,
        texts: apacheNamed ? [apache] : [],
      };
    });
}

// A POM without a licence block takes its parent's, up the chain of parent POMs.
function parentLicence(xml, cache) {
  const parent =
    /<parent>[\s\S]*?<groupId>([^<]+)<\/groupId>[\s\S]*?<artifactId>([^<]+)<\/artifactId>[\s\S]*?<version>([^<]+)<\/version>/.exec(
      xml,
    );
  if (!parent) return "";
  const folder = join(cache, parent[1], parent[2], parent[3]);
  if (!existsSync(folder)) return "";
  for (const hash of readdirSync(folder)) {
    for (const file of readdirSync(join(folder, hash))) {
      if (!file.endsWith(".pom")) continue;
      const parentXml = readFileSync(join(folder, hash, file), "utf8");
      const names = [...parentXml.matchAll(/<license>[\s\S]*?<name>([^<]+)<\/name>/g)];
      if (names.length > 0) return names.map((m) => m[1].trim()).join(" / ");
      return parentLicence(parentXml, cache);
    }
  }
  return "";
}

const packages = [...rustCrates(), ...npmPackages(), ...mavenLibraries()];
const unnamed = packages.filter((p) => p.license === "");
if (unnamed.length > 0) {
  throw new Error(
    `no licence found for ${unnamed.map((p) => `${p.name}@${p.version}`).join(", ")}`,
  );
}
packages.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
writeFileSync(out, `${JSON.stringify({ packages, texts })}\n`);
console.log(`${packages.length} packages, ${texts.length} licence texts -> ${out}`);
