import { projectUrl, websiteUrl } from "../../core/buildConfig";

/**
 * The privacy policy (`docs/privacy.md`) where a reader can open it: the website renders it as a
 * developer page (`privacy-policy` in `site/src/docs/registry.ts`); without a website the file in
 * the project. The public repository does not carry `docs/` (#152), so the file link alone would
 * not resolve.
 */
export function defaultPrivacyUrl(website: string, project: string): string {
  if (website !== "") return `${website.replace(/\/+$/, "")}/docs/dev/privacy-policy/`;
  return project === "" ? "" : `${project.replace(/\/+$/, "")}/blob/main/docs/privacy.md`;
}

/** Privacy policy (feedback dialog, About page); distributors may point it at their own page. */
export const privacyUrl = String(
  import.meta.env["VITE_PRIVACY_URL"] ?? defaultPrivacyUrl(websiteUrl, projectUrl),
);

/** The MIT licence text of the project (About page); empty without a project page. */
export function licenseUrl(project: string): string {
  return project === "" ? "" : `${project.replace(/\/+$/, "")}/blob/main/LICENSE`;
}

let checkRequested = false;
let onRequest: (() => void) | null = null;

/**
 * "Nach Updates suchen" in the help menu (#202): an open About page checks at once, otherwise the
 * page starts the check when it opens.
 */
export function requestUpdateCheck(): void {
  if (onRequest) onRequest();
  else checkRequested = true;
}

/** The open About page takes requests; returns the cleanup. A pending request runs at once. */
export function listenUpdateCheck(run: () => void): () => void {
  onRequest = run;
  if (checkRequested) {
    checkRequested = false;
    run();
  }
  return () => {
    if (onRequest === run) onRequest = null;
  };
}

/** The update entry exists only once the build is known to be a direct (non-store) build. */
export function updateCheckVisible(build: { readonly store: boolean } | null): boolean {
  return build !== null && !build.store;
}

/** Message key for an outcome that is not a download offer. */
export function updateMessageKey(
  kind: "upToDate" | "offline" | "failed",
): "settings.updateUpToDate" | "settings.updateOffline" | "settings.updateFailed" {
  if (kind === "upToDate") return "settings.updateUpToDate";
  return kind === "offline" ? "settings.updateOffline" : "settings.updateFailed";
}

/**
 * Label of the "rate in the store" button (#712), or `null` when there is none: only a store
 * build with a build-time store ID reports a store (fail closed while unknown or failed).
 */
export function storeReviewLabel(
  status: { readonly review_store?: "apple" | "microsoft" | null } | null,
): "settings.rateAppStore" | "settings.rateMicrosoftStore" | null {
  switch (status?.review_store) {
    case "apple":
      return "settings.rateAppStore";
    case "microsoft":
      return "settings.rateMicrosoftStore";
    default:
      return null;
  }
}
