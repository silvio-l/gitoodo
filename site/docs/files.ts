// Every file of a built site as the link check needs it: HTML pages with their text, other files
// with an empty string (only their existence counts).

import { readdirSync, readFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

/** The files below `out`; `text(path)` decides which ones are read (default: HTML pages). */
export function siteFiles(
  out: string,
  text: (path: string) => boolean = (path) => path.endsWith(".html"),
): Map<string, string> {
  const files = new Map<string, string>();
  for (const entry of readdirSync(out, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const full = join(entry.parentPath, entry.name);
    const path = relative(out, full).split(sep).join("/");
    files.set(path, text(path) ? readFileSync(full, "utf8") : "");
  }
  return files;
}
