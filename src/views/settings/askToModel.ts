// Who the agents' questions go to (#1511): what the app accepts as that person's login. The core
// checks the same (`set_ask_to`); this only spares a round trip.

/** Words a worker writes when it does not know the login (crates/core/src/addressee.rs). */
const PLACEHOLDERS = new Set([
  "human",
  "user",
  "you",
  "me",
  "x",
  "owner",
  "maintainer",
  "someone",
  "nobody",
  "todo",
  "-to-",
]);

/** A login as typed: without blanks and a leading `@`. */
export function cleanLogin(login: string): string {
  return login.trim().replace(/^@+/, "").trim();
}

/** Why `login` (cleaned) cannot be the person asked, or `null` when it can. */
export function askToProblem(login: string): "blank" | "spaces" | "placeholder" | "system" | null {
  if (login === "") return "blank";
  if (/[\s\p{Cc}]/u.test(login) || login.length > 100) return "spaces";
  const lower = login.toLowerCase();
  if (PLACEHOLDERS.has(lower)) return "placeholder";
  if (
    ["ghost", "forgejo-actions", "gitea-actions"].includes(lower) ||
    lower.endsWith("[bot]") ||
    /^(project|group)_\d+_bot(_|$)/.test(lower)
  ) {
    return "system";
  }
  return null;
}
