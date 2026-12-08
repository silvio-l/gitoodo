# Files of a repository

"Files" in the "More" menu of a repository page's toolbar opens its working copy: the folder the dispatcher uses
for this repository (its own path, the copy found in the projects folders, else its clone; see
`docs/orchestrator/` and `crates/core/src/repo_clone.rs`). A repository without a working copy on
this computer says so and lists nothing.

## Browsing

- One folder at a time: folders first, then files and links, each by name, with the size of each
  file. The trail above the list leads back to any folder above, "One level up" to the one above.
- Git's own folder (`.git`) is never listed or opened.
- A folder lists at most 2,000 entries; the rest is counted ("120 more entries are not shown").

## Links

Worktrees often hold git-ignored files such as `.env` as links to the main checkout. A link (file
or folder) shows the link icon and opens like what it leads to; its tooltip, and what a screen
reader hears, say where it really leads ("Link → /absolute/target"), so it stays visible where the
file lives. A folder link opens as a folder, with "Link → …" under the trail; a file opened through
a link shows "Link → …" under its name.

- Everything reached through a link is **view only**: the editor is read-only, "Save", "Delete" and
  "New file" are not offered, and the core refuses any save, creation or deletion whose path leads
  through a link (`files.reasonLink`). This also holds for a link whose target lies outside the
  working copy: it may be read for viewing, never written through.
- A link whose target is gone, or links that lead in a circle, stay closed and show "Target
  missing" with the path they point to.
- A link into the working copy's own `.git` stays closed like `.git` itself.
- Size limit and binary check are the same as for any file.

## Text files

- A text file opens in a plain editor beside the list (monospace, no wrapping). Files over 1 MB and
  files that are no UTF-8 text (with a NUL byte, for example images) are listed but not opened.
- "Save" (or ⌘S / Ctrl+S in the editor) writes the whole file at once (written beside it, then
  moved into place, keeping its permissions). It only goes through while the file is as it was
  opened: a file an agent or another editor changed meanwhile is refused with "The file was changed
  outside this window", and "Reload from disk" shows the new state.
- "Discard changes" returns to what is on disk; opening another file, another folder, reloading or
  closing with unsaved changes asks "Save and continue", "Discard and continue" or "Back to the
  file".
- "New file" creates an empty file in the shown folder (never replacing one) and opens it.
- "Delete" removes the open file after a confirmation, again only while it is as it was opened.
  Folders are not deleted here.

Nothing is committed, staged or pushed: changes stay in the working copy like the edits of any
editor. Every path is checked in the core (`crates/core/src/repo_browse.rs`): `..`, absolute paths and
`.git` are refused, and links are followed for viewing only (see "Links"), so every change stays in
the working copy itself. No file content goes into logs or error texts.

The browser demo has a small working copy per repository in memory; its changes last until the page
reloads.
