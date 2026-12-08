// The footer's community column, from site/community.json (read at build time, site/build.ts).
// Only real places: an entry whose url is null or "" is not rendered, so adding Discord or X later
// is a one-line change in the JSON. Pure, so the check of the file is tested without a build.

/** Known platforms, in the order the footer lists them. */
const PLATFORMS = [
  "github",
  "issues",
  "discussions",
  "discord",
  "matrix",
  "mastodon",
  "bluesky",
  "x",
  "linkedin",
  "youtube",
] as const;

export type Platform = (typeof PLATFORMS)[number];

export interface CommunityLink {
  readonly platform: Platform;
  readonly url: string;
}

/** The repository's own places must stay on github.com. */
const GITHUB_ONLY: ReadonlySet<Platform> = new Set(["github", "issues", "discussions"]);

function isPlatform(key: string): key is Platform {
  return (PLATFORMS as readonly string[]).includes(key);
}

/**
 * Reads community.json: `{ "<platform>": "https://…" | null }`. Unknown keys, non-https URLs or
 * credentials in a URL fail the build instead of shipping a broken or foreign link.
 */
export function parseCommunity(json: unknown): readonly CommunityLink[] {
  if (typeof json !== "object" || json === null || Array.isArray(json)) {
    throw new Error("community.json: expected an object of platform → url");
  }
  const found = new Map<Platform, string>();
  for (const [key, value] of Object.entries(json)) {
    if (!isPlatform(key)) {
      throw new Error(`community.json: unknown platform "${key}" (known: ${PLATFORMS.join(", ")})`);
    }
    if (value === null || value === "") continue;
    if (typeof value !== "string") throw new Error(`community.json: ${key} must be a URL or null`);
    let url: URL;
    try {
      url = new URL(value);
    } catch {
      throw new Error(`community.json: ${key} is not a URL`);
    }
    if (url.protocol !== "https:" || url.username !== "" || url.password !== "") {
      throw new Error(`community.json: ${key} must be a plain https URL`);
    }
    if (GITHUB_ONLY.has(key) && url.hostname !== "github.com") {
      throw new Error(`community.json: ${key} must point to github.com`);
    }
    found.set(key, value);
  }
  return PLATFORMS.flatMap((platform) => {
    const url = found.get(platform);
    return url === undefined ? [] : [{ platform, url }];
  });
}
