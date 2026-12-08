// Display names for repositories in lists (#1165): the short name, unless another listed
// repository has the same short name under a different owner; then the full name, so groups and
// rows of `team-a/api` and `team-b/api` stay apart. Pure, no React.

/** The part after the last slash: `owner/name` → `name`. */
export function shortRepoName(repo: string): string {
  return repo.slice(repo.lastIndexOf("/") + 1);
}

/** Names `repo` among `repos`: short where it is unique (ignoring case), full otherwise. */
export function repoNamer(repos: Iterable<string>): (repo: string) => string {
  const owners = new Map<string, Set<string>>();
  for (const repo of repos) {
    const short = shortRepoName(repo).toLowerCase();
    const set = owners.get(short) ?? new Set<string>();
    set.add(repo.toLowerCase());
    owners.set(short, set);
  }
  return (repo) => {
    const short = shortRepoName(repo);
    return (owners.get(short.toLowerCase())?.size ?? 0) > 1 ? repo : short;
  };
}
