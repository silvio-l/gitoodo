// Encodes the landing page's dark captures (site/shots/*-dark-*.png, the set the site shows) as WebP
// next to the PNG: <name>.webp at full size and <name>.<half>w.webp at half the width, for the
// pictures' srcset. site/shots/webp.json records the hash of every source PNG; site/build.ts uses a
// WebP only while its PNG still matches, so a capture re-shot without this step falls back to the
// PNG instead of showing an old picture.
//
// Usage: node scripts/site-shots-webp.mjs   (after node scripts/site-shots.mjs)
// Needs: cwebp (libwebp) on the PATH. Not part of the repo's dependencies on purpose.

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const shots = join(dirname(fileURLToPath(import.meta.url)), "..", "site", "shots");
const MANIFEST = join(shots, "webp.json");
// Quality for UI captures: text edges stay clean at 82 (checked against the PNG side by side).
const QUALITY = "82";

/** Same hash as site/build.ts (`shotHash`). */
const hash = (file) => createHash("sha256").update(readFileSync(file)).digest("hex").slice(0, 16);

const pngs = readdirSync(shots)
  .filter((f) => f.endsWith(".png") && f.includes("-dark-"))
  .sort();
let old = {};
try {
  old = JSON.parse(readFileSync(MANIFEST, "utf8"));
} catch {
  // first run
}
const manifest = {};
let encoded = 0;
for (const png of pngs) {
  const src = join(shots, png);
  const base = png.slice(0, -4);
  const sum = hash(src);
  manifest[png] = sum;
  if (old[png] === sum) continue;
  const width = readFileSync(src).readUInt32BE(16);
  const half = Math.round(width / 2);
  for (const f of readdirSync(shots).filter(
    (f) => f.startsWith(`${base}.`) && f.endsWith(".webp"),
  )) {
    rmSync(join(shots, f));
  }
  const args = ["-quiet", "-q", QUALITY, "-m", "6", "-metadata", "none"];
  execFileSync("cwebp", [...args, src, "-o", join(shots, `${base}.webp`)]);
  execFileSync("cwebp", [
    ...args,
    "-resize",
    String(half),
    "0",
    src,
    "-o",
    join(shots, `${base}.${String(half)}w.webp`),
  ]);
  encoded += 1;
}
// WebP files whose PNG is gone (or no longer a dark capture) go too.
for (const f of readdirSync(shots).filter((f) => f.endsWith(".webp"))) {
  if (!(`${f.split(".")[0]}.png` in manifest)) rmSync(join(shots, f));
}
writeFileSync(MANIFEST, `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`site-shots-webp: ${String(encoded)} of ${String(pngs.length)} captures encoded`);
