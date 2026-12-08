// File browser in the browser demo (#2057): every demo repository has the same small working
// copy in memory, so the dialog can be walked through, a file edited, created and deleted. The
// changes last until the page reloads; nothing is ever written anywhere.

type Args = Readonly<Record<string, unknown>>;

const SEED: Readonly<Record<string, string | null>> = {
  "README.md":
    "# Demo\n\nA small project to try Gitoodo's file browser with.\n\n## Start\n\n```sh\nnpm install\nnpm run dev\n```\n",
  "package.json": '{\n  "name": "demo",\n  "private": true,\n  "scripts": { "dev": "vite" }\n}\n',
  "internal-notes": "# Guide\n\nHow the parts fit together.\n",
  "src/main.ts": 'import { start } from "./app";\n\nstart(document.body);\n',
  "src/app.ts":
    'export function start(root: HTMLElement): void {\n  root.textContent = "Hello";\n}\n',
  // A binary file: listed, never opened as text.
  "assets/logo.png": null,
};

/**
 * Links at the top of every demo copy, as a worktree has them for its git-ignored files: one to a
 * file in the main checkout (opens for viewing, never saved) and one whose target is gone.
 */
const LINKS: Readonly<Record<string, { readonly content: string | null }>> = {
  ".env": { content: "API_URL=http://localhost:3000\nLOG_LEVEL=debug\n" },
  ".env.local": { content: null },
};

const linkTarget = (args: Args, name: string) => `~/Projects/${str(args, "repo")}-main/${name}`;

const copies = new Map<string, Map<string, string | null>>();
let next = 1;
const revisions = new Map<string, string>();

const str = (args: Args, key: string) => {
  const value = args[key];
  return typeof value === "string" ? value : "";
};

function copyOf(args: Args): Map<string, string | null> {
  const key = `${str(args, "account")}\n${str(args, "repo")}`;
  let files = copies.get(key);
  if (files === undefined) {
    files = new Map(Object.entries(SEED));
    copies.set(key, files);
  }
  return files;
}

const clean = (path: string) => path.replace(/^\/+|\/+$/g, "");

function revisionOf(args: Args, path: string, content: string | null): string {
  const key = `${str(args, "account")}\n${str(args, "repo")}\n${path}\n${content ?? ""}`;
  let revision = revisions.get(key);
  if (revision === undefined) {
    revision = `r${String(next++)}`;
    revisions.set(key, revision);
  }
  return revision;
}

const ok = <T>(value: T) => ({ kind: "ok", value });
const failed = (reason: string) => ({ kind: "failed", reason });
const outside = (path: string) => path.split("/").some((p) => p === ".." || p === ".git");

function list(args: Args) {
  const dir = clean(str(args, "path"));
  if (outside(dir)) return failed("outside");
  const prefix = dir === "" ? "" : `${dir}/`;
  const dirs = new Set<string>();
  const files: { name: string; kind: "file"; size: number }[] = [];
  for (const [path, content] of copyOf(args)) {
    if (!path.startsWith(prefix)) continue;
    const rest = path.slice(prefix.length);
    const cut = rest.indexOf("/");
    if (cut >= 0) dirs.add(rest.slice(0, cut));
    else files.push({ name: rest, kind: "file", size: content?.length ?? 2048 });
  }
  if (dir !== "" && dirs.size === 0 && files.length === 0) return failed("missing");
  const byName = (a: string, b: string) => a.toLowerCase().localeCompare(b.toLowerCase());
  const links =
    dir === ""
      ? Object.entries(LINKS).map(([name, { content }]) => ({
          name,
          kind: "link",
          target: linkTarget(args, name),
          ...(content === null ? { to: "missing" } : { to: "file", size: content.length }),
        }))
      : [];
  return ok({
    entries: [
      ...[...dirs].sort(byName).map((name) => ({ name, kind: "dir" })),
      ...[...files, ...links].sort((a, b) => byName(a.name, b.name)),
    ],
    more: 0,
  });
}

function read(args: Args) {
  const path = clean(str(args, "path"));
  const files = copyOf(args);
  if (outside(path)) return failed("outside");
  const link = Object.hasOwn(LINKS, path) ? LINKS[path] : undefined;
  if (link !== undefined) {
    if (link.content === null) return failed("missing");
    return ok({
      content: link.content,
      revision: revisionOf(args, path, link.content),
      target: linkTarget(args, path),
    });
  }
  if (!files.has(path)) return failed("missing");
  const content = files.get(path) ?? null;
  if (content === null) return failed("binary");
  return ok({ content, revision: revisionOf(args, path, content) });
}

export const fileHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  repo_browse_root: (args) => `~/Projects/${str(args, "repo")}`,
  repo_browse_list: list,
  repo_browse_read: read,
  repo_browse_save: (args) => {
    const path = clean(str(args, "path"));
    if (Object.hasOwn(LINKS, path)) return failed("link");
    const current = read(args);
    if (current.kind !== "ok") return current;
    const opened = current as { value: { revision: string } };
    if (opened.value.revision !== str(args, "revision")) return failed("changed");
    const content = str(args, "content");
    copyOf(args).set(path, content);
    return ok(revisionOf(args, path, content));
  },
  repo_browse_create: (args) => {
    const path = clean(str(args, "path"));
    if (path === "" || outside(path)) return failed("outside");
    const files = copyOf(args);
    if (Object.hasOwn(LINKS, path)) return failed("exists");
    if ([...files.keys()].some((p) => p === path || p.startsWith(`${path}/`))) {
      return failed("exists");
    }
    files.set(path, "");
    return ok(revisionOf(args, path, ""));
  },
  repo_browse_delete: (args) => {
    const path = clean(str(args, "path"));
    const files = copyOf(args);
    if (outside(path)) return failed("outside");
    if (Object.hasOwn(LINKS, path)) return failed("link");
    if (!files.has(path)) return failed("missing");
    const content = files.get(path) ?? null;
    if (content !== null && revisionOf(args, path, content) !== str(args, "revision")) {
      return failed("changed");
    }
    files.delete(path);
    return ok(null);
  },
};
