// The docs version badge (#745): the release tag the site was built from, or "dev" for every other
// build. The release hook (scripts/release-site.sh, docs/release.md) passes the tag in
// GITOODO_DOCS_VERSION; a build on a tagged commit finds it itself. site/releases.json, once it
// names a release, must agree with the tag, so the badge and the download section never disagree.

export interface DocsVersion {
  /** What the badge shows: "v1.2.3" or "dev". */
  readonly label: string;
  readonly released: boolean;
  /**
   * For a dev build: the release it follows ("v1.2.3"), else the package version; null on the
   * pre-launch site, before any release.
   */
  readonly after: string | null;
}

export interface VersionInput {
  /** GITOODO_DOCS_VERSION from the release hook, if set. */
  readonly envTag?: string | undefined;
  /** Tag that points at HEAD (`git describe --tags --exact-match`), if any. */
  readonly gitTag?: string | null | undefined;
  /** Parsed site/releases.json, if the file exists. */
  readonly releases?: unknown;
  /** `version` of package.json. */
  readonly packageVersion: string;
  /** The pre-launch site (site/build.ts `--prelaunch`): nothing is released yet. */
  readonly prelaunch?: boolean;
}

const TAG = /^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

/**
 * The release version site/releases.json names (`{ "release": { "version": "1.2.3" } }`, or the
 * release manifest's top-level `version` next to its `downloads`), or null.
 */
export function releasedVersion(releases: unknown): string | null {
  if (typeof releases !== "object" || releases === null) return null;
  if ("downloads" in releases) {
    const version = (releases as { version?: unknown }).version;
    return typeof version === "string" && version !== "" ? version : null;
  }
  const release = (releases as { release?: unknown }).release;
  if (typeof release !== "object" || release === null) return null;
  const version = (release as { version?: unknown }).version;
  return typeof version === "string" && version !== "" ? version : null;
}

export function docsVersion(input: VersionInput): DocsVersion {
  const fromEnv = input.envTag?.trim() ?? "";
  const tag = fromEnv !== "" ? fromEnv : (input.gitTag?.trim() ?? "");
  const released = releasedVersion(input.releases);
  if (input.prelaunch === true) {
    if (tag !== "" || released !== null) {
      throw new Error(
        `the pre-launch site is built before the first release, but ${tag !== "" ? `tag ${tag}` : `site/releases.json (${released ?? ""})`} names one`,
      );
    }
    // Nothing to follow: the badge says "dev" and its tooltip that no version is out yet.
    return { label: "dev", released: false, after: null };
  }
  if (tag !== "") {
    if (!TAG.test(tag)) {
      throw new Error(`docs version "${tag}" is not a release tag like v1.2.3`);
    }
    if (released !== null && `v${released}` !== tag) {
      throw new Error(
        `site/releases.json names ${released}, but the docs are built for ${tag}; update releases.json first`,
      );
    }
    return { label: tag, released: true, after: null };
  }
  return {
    label: "dev",
    released: false,
    after: released !== null ? `v${released}` : input.packageVersion,
  };
}
