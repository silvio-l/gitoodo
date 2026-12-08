// Adopting several repos of an account at once in the setup assistant (#590). Pure selection
// logic; nothing here writes to a forge.

/** Owner part of `owner/repo`. */
export function ownerOf(fullName: string): string {
  const slash = fullName.indexOf("/");
  return slash < 0 ? fullName : fullName.slice(0, slash);
}

/** Owners in first-seen order. */
export function owners(repos: readonly string[]): string[] {
  return [...new Set(repos.map(ownerOf))];
}

/** Repos whose name contains `query`, ignoring case and surrounding blanks. */
export function filterRepos(repos: readonly string[], query: string): string[] {
  const q = query.trim().toLowerCase();
  return q === "" ? [...repos] : repos.filter((r) => r.toLowerCase().includes(q));
}

/** Whether every repo of `owner` among `repos` is selected. */
export function ownerSelected(
  selected: ReadonlySet<string>,
  repos: readonly string[],
  owner: string,
): boolean {
  const own = repos.filter((r) => ownerOf(r) === owner);
  return own.length > 0 && own.every((r) => selected.has(r));
}

/** Selects all repos of `owner` among `repos`, or deselects them when all already are. */
export function toggleOwner(
  selected: ReadonlySet<string>,
  repos: readonly string[],
  owner: string,
): Set<string> {
  const next = new Set(selected);
  const all = ownerSelected(selected, repos, owner);
  for (const r of repos) {
    if (ownerOf(r) !== owner) continue;
    if (all) next.delete(r);
    else next.add(r);
  }
  return next;
}

export function toggleRepo(selected: ReadonlySet<string>, repo: string): Set<string> {
  const next = new Set(selected);
  if (next.has(repo)) next.delete(repo);
  else next.add(repo);
  return next;
}

/** Progress of one repo while the batch runs. */
export type BulkState = "waiting" | "working" | "done" | "failed";
