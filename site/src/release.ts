// The installers the page offers, from site/releases.json (read at build time, site/build.ts).
// The file takes either the page's own form `{ "release": { version, page, mac, windows } }` or the
// release manifest that scripts/release-manifest.py writes next to the installers (docs/release.md,
// `downloads.mac` / `downloads.windows`), so a release can copy that file over unchanged.
// `{ "release": null }` means "no release yet": local preview builds and the deliberate pre-launch
// build (`--prelaunch`, scripts/site-prelaunch.sh) accept it; the release's public build
// (`--production`, scripts/release-site.sh) fails on it. Pure, so the check of the file is
// tested without a build.

/** One installer file of a GitHub release. */
interface Installer {
  /** https URL of the release asset (github.com/<owner>/<repo>/releases/download/…). */
  readonly url: string;
  /** Size in bytes. */
  readonly size: number;
  /** SHA-256 of the file, 64 lowercase hex digits. */
  readonly sha256: string;
  /**
   * Whether the release manifest reports the file as signed (Authenticode/MSIX on Windows,
   * notarized on macOS). Missing counts as unsigned: the page then says so instead of promising
   * a one-line install that refuses the file (scripts/install.ps1).
   */
  readonly signed: boolean;
}

export interface Release {
  /** Version without a leading "v", e.g. "0.2.0". */
  readonly version: string;
  /** The release's page on GitHub ("other systems", notes and all assets). */
  readonly page: string;
  readonly mac: Installer;
  readonly windows: Installer;
}

/** Only release assets of this repository are offered. */
const RELEASE_BASE = "https://github.com/silvio-l/gitoodo/releases/";

function record(value: unknown): Readonly<Record<string, unknown>> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Readonly<Record<string, unknown>>)
    : null;
}

function installer(value: unknown, ext: RegExp): Installer {
  const v = record(value);
  const url = v?.["url"];
  const size = v?.["size"];
  const sha256 = v?.["sha256"];
  if (typeof url !== "string" || !url.startsWith(`${RELEASE_BASE}download/`) || !ext.test(url)) {
    throw new Error(
      `releases.json: installer url must be a ${String(ext)} asset below ${RELEASE_BASE}download/`,
    );
  }
  if (typeof size !== "number" || !Number.isInteger(size) || size <= 0) {
    throw new Error("releases.json: installer size must be a positive byte count");
  }
  if (typeof sha256 !== "string" || !/^[0-9a-f]{64}$/.test(sha256)) {
    throw new Error("releases.json: installer sha256 must be 64 lowercase hex digits");
  }
  const signed = v?.["signed"];
  if (signed !== undefined && typeof signed !== "boolean") {
    throw new Error("releases.json: installer signed must be true or false");
  }
  return { url, size, sha256, signed: signed === true };
}

/** The Windows installers the page may offer: the per-user setup, an MSI or the MSIX. */
const WINDOWS_INSTALLER = /(?:-setup\.exe|\.msi|\.msix)$/i;

/**
 * Reads releases.json. `{ "release": null }` means "no release yet"; anything else must be a
 * complete release, otherwise the build fails instead of shipping a broken download button.
 */
export function parseReleases(json: unknown): Release | null {
  const root = record(json);
  if (root !== null && "downloads" in root) return fromManifest(root);
  if (root === null || !("release" in root)) {
    throw new Error('releases.json: expected { "release": … } or a release manifest');
  }
  const r = root["release"];
  if (r === null) return null;
  const v = record(r);
  return checked(v?.["version"], v?.["page"], v?.["mac"], v?.["windows"]);
}

/** The release manifest of scripts/release-manifest.py (docs/release.md, "releases.json"). */
function fromManifest(root: Readonly<Record<string, unknown>>): Release {
  const downloads = record(root["downloads"]);
  return checked(root["version"], root["releaseUrl"], downloads?.["mac"], downloads?.["windows"]);
}

function checked(version: unknown, page: unknown, mac: unknown, windows: unknown): Release {
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/.test(version)) {
    throw new Error("releases.json: version must look like 1.2.3");
  }
  if (typeof page !== "string" || !page.startsWith(RELEASE_BASE)) {
    throw new Error(`releases.json: page must be below ${RELEASE_BASE}`);
  }
  return {
    version,
    page,
    mac: installer(mac, /\.dmg$/i),
    windows: installer(windows, WINDOWS_INSTALLER),
  };
}

/**
 * The release the public build needs: the published page always offers a download, so a missing
 * release fails the build instead of shipping a page without one.
 */
export function publicRelease(release: Release | null): Release {
  if (release === null) {
    throw new Error(
      "site/releases.json names no release; the public site (--production) is only built with one. Write the release manifest there first (docs/release.md).",
    );
  }
  return release;
}

/** How site/build.ts was asked to build. */
export interface BuildMode {
  /** `--production`: the public site, posting as the live contact sender. */
  readonly production: boolean;
  /** `--prelaunch` or GITOODO_SITE_PRELAUNCH=1: the public site before the first release. */
  readonly prelaunch: boolean;
}

/**
 * The release a build renders. A production build needs a release, unless the pre-launch site is
 * asked for on purpose (docs/release.md, "Pre-launch site"); that one exists only while there is
 * no release, so it fails as soon as one exists.
 */
export function siteRelease(release: Release | null, mode: BuildMode): Release | null {
  if (mode.prelaunch) {
    if (release !== null) {
      throw new Error(
        `site/releases.json names release ${release.version}; the pre-launch site (--prelaunch) is only built without one. Build the release site instead (scripts/release-site.sh).`,
      );
    }
    return null;
  }
  return mode.production ? publicRelease(release) : release;
}

/** "14 MB" in the page language (decimal megabytes, as the systems show them). */
export function formatSize(bytes: number, lang: string): string {
  return new Intl.NumberFormat(lang, {
    style: "unit",
    unit: "megabyte",
    unitDisplay: "short",
    maximumFractionDigits: bytes < 10_000_000 ? 1 : 0,
  }).format(bytes / 1_000_000);
}
