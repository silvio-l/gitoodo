# New task: files, formatting, type, priority, release and bug reports

"New task" in a repository's view (`src/views/overview/NewTaskDialog.tsx`) opens an issue the
autopilot takes. Describe the task and create it; type, priority and release stand below the
description with sensible defaults, so they can be checked without being needed. There is no title
field: the core always writes the title from the description, as described in
[ai-assist.md](ai-assist.md#task-titles-923).

## Files (#1459)

Screenshots and logs go in with the description: paste them (Cmd/Ctrl+V), drop them on the field
or pick them with "Attach file". An image shows as a thumbnail below the field and inline at the
cursor, where its reference (`![name](attachment:<id>)`) was put; "x" removes the file and its
reference, "+" puts a reference back that was deleted. Pasting text stays text: only a paste that
carries files attaches them.

Pasting and dragging are said where the files go (#1658, #1838): "or drag files here or paste
them with Cmd/Ctrl+V" stands beside "Attach file". It takes what the system's clipboard holds as an image: a screenshot copied to the
clipboard (PNG or TIFF, which arrives as PNG), an image copied in a browser (the image is attached,
its HTML is dropped), a file copied in the file manager, and several at once. A pasted screenshot is named
after the time (`screenshot-2026-11-21-175805.png`); a name the dialog already holds gets a number
(`screenshot-2026-11-21-175805-2.png`, `login-2.png`), so two screenshots pasted within a second
stay apart. The limits below apply to pasted files as to picked ones.

Dropping works anywhere on the dialog (#1838); while files are dragged over it, "Drop images
here" covers the description. The desktop webviews hand a file drop to the shell, which names the
files' paths and the point of the drop (`tauri://drag-*`), not their contents: the dialog checks
the point against its own rect, asks the core what the paths are (`dropped_files`: name, size,
whether a file) and reads only the files it takes (`dropped_file_read`, base64), so the same limits
and messages apply. The core reads only the paths of the window's last drop
(`src-tauri/src/task_drop.rs`), never more than 10 MiB, and only a kind a task takes; it logs
neither paths nor contents. In the browser the page gets the drop with the files themselves. A file
dropped beside the dialog is ignored instead of opening in place of the app.

| Rule     | Value                                                                                                                                                       |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| types    | PNG, JPEG, GIF, WebP, PDF; text as `.txt`, `.log`, `.md`, `.json`, `.csv`, `.patch`; documents as `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp` (#2196) |
| per file | 10 MiB                                                                                                                                                      |
| together | 25 MiB, at most 10 files                                                                                                                                    |
| refused  | SVG (it can carry scripts), archives, programs, empty files                                                                                                 |

The dialog checks type and size before it reads a file, so a refused one never costs memory; the
core (`crates/core/src/task_files.rs`) checks again by the bytes themselves (a renamed program is
no PNG) and has the last word. Only the core talks to the forge; the webview hands over base64.

**Upload and order.** The forge decides how files reach an issue
(`ForgeAdapter::attachment_support`, `crates/core/src/forge/attachments.rs`):

- GitLab uploads to the project first (`POST /projects/:id/uploads`), then creates the issue with
  the links. A failed upload creates nothing.
- Forgejo and Gitea attach files to an issue (`POST /repos/:o/:r/issues/:n/assets`). The core
  creates the issue without the ready label, uploads, writes the links into the body and adds the
  ready label last, so the autopilot never takes an issue whose files are missing. A failed upload
  leaves that issue not ready; the dialog says so and "Try again" continues it (`resume`), uploading
  only the files the issue does not have yet. A draft keeps the issue number, so closing the dialog
  in between opens no second issue.
- GitHub has no interface for issue files. The dialog says so in place of the attach button; a
  pasted image gets the same calm note.

Every `attachment:<id>` link becomes the forge's address; files the text does not mention are
listed at the end (`![name](link)` for images, `[name](link)` otherwise), so people on the forge
see them too.

**Workers.** The brief tells a worker when the issue links files (`orchestration/brief.rs`).
`gitoodo worker context` lists them under `attachments` with name, type and `path`: the main
machine downloads them (with the account's token, only from the forge's own address) into
`<temp>/gitoodo-attachments/` (owner-only, files older than a week are removed). A worker machine
gets them inline with the forwarded context (12 MiB at most) and saves them locally; an older
worker machine gets the names and links only. A file that is too large or unreadable is listed
with `skipped` and the reason.

## Files with an answer (#2196)

Every answer to a question card can carry files, the same kinds under the same limits as a new
task (table above): a screenshot, a reference image, a log or a document. "Attach file" stands below
the note ("Anmerkung (optional)") with "or drag files here or paste them with Cmd/Ctrl+V" beside
it; a paste with the focus on the card (Cmd/Ctrl+V without a text field gives the note the focus
first) and a drop anywhere on the question take files the same way (`src/ui/files/useFileIntake.ts`,
shared with the new-task dialog), and the chips below the note show them with "Remove"
(`src/ui/files/FileChips.tsx`). A paste that carries text and only a picture of it (an office app
copies both) goes into the note as text. A modal open above the question gets the paste or the drop
instead. The files live in memory per question until the answer is sent (`answerFiles.ts`), so a
failed send brings them back with the draft; they are not stored across a restart.

On send the core (`answer::answer_block_once`) checks the files before anything else, reads the
issue's comments for an answer that is already there (#1873), uploads the files (Forgejo and Gitea
to the issue, GitLab to the project) and only then posts the answer comment with the files linked
after the note: `![name](link)` for images, `[name](link)` otherwise, one per line. The marker and
the answer line stay as they are (`docs/question-format.md`, "Answer comment"). A file that is
refused or fails to upload posts no answer; the card comes back with its files and says which file
and why. GitHub has no interface for issue files: the card offers no button there, and a pasted or
dropped file gets the same calm note as in the new-task dialog. The phone sends answers without
files for now (#2198).

Workers see the files like an issue's own: the brief says when the newest answer links files, the
answer section quotes the note with the links, and `gitoodo worker context` saves them under
`attachments` (Forgejo and Gitea list them with the issue's files; for GitLab the links of the
trusted answer count as well).

## Formatting (#1460)

The description and the comment fields (issue dialog, comment composer of an issue's details) are
a Markdown field with visible formatting: headings, bold, italic, strikethrough, lists, task boxes
(clickable), code, links and images show formatted as you type; the marks (`**`, `# `, `](url)`)
show only on the line the cursor is on. The text stays plain Markdown byte for byte, pasted
Markdown stays as it was. Shortcuts: Cmd/Ctrl+B bold, +I italic, +K link, +E code, Enter
continues a list (an empty item ends it), Cmd/Ctrl+Enter creates or sends. Tab moves on to the
next control, so the field is no keyboard trap.

The field is CodeMirror 6 (`@codemirror/state`, `view`, `commands`, `language`) with the GFM parser
of `@lezer/markdown`, all MIT and maintained. It is built from the parser directly, without the
Markdown language package that pulls the HTML, CSS and script modes. It loads on first use as its
own chunk (about 310 kB, 100 kB gzipped), so the main bundle and the start time stay as they were;
until it is there a plain text area takes the text. It needs no `eval`, no inline scripts and no
remote images (images render from `data:` only, as the content policy allows), it follows the app's
colour tokens in both themes and writing directions, and the screen reader gets a labelled
multi-line text box. Formatting is decoration only (`src/ui/markdown/live.ts`), and the edits behind
the shortcuts are pure functions (`src/ui/markdown/format.ts`), both tested without a DOM.

## Type, priority, release, draft (#1461, #1635, #2045)

The optional fields stand open below the description (#1825), without a fold and without a title
field (#2045: both took height and the written title serves): the type and the priority (below), and, where the repository plans releases, the release the task goes into (the
open releases, "next release" while the next one has no version yet, and "No release", like
"Assign release"). The next release is chosen from the start, so a new task goes into it unless
you pick another one or none; a draft keeps the choice, and a draft whose release is gone falls
back to the next one. A failed release assignment leaves the task as it is and says so; it can be
assigned in the task.

The description starts about fourteen lines tall and grows with its text up to half the window,
then scrolls inside, so the buttons stay within reach.

**Type and priority (#1635).** Type is "No type" (default), "Bug", "Feature" or "Task"; priority is
"Automatic" (default) or `priority:p0` to `p3`. The core (`task_files::chosen_labels`) sets the
repository's own label for the type where it has one (`typ:bug`, `bug`, `kind/bug`, the names
`triage::plan::type_of` knows), else Gitoodo's `type:bug`, `type:feature` or `type:chore`, and the
profile's name of the priority label, creating a label the repository lacks, the same choice
triage makes. A label the forge cannot create is left out and logged (`task_label_create_failed`);
the task is still created. A person's labels are never overwritten by triage, which then only adds
what is still missing.

The dispatcher (`catalog::issue_priority`, used by `read_model::score` and the priority steps)
reads a chosen priority label first. Without one, a bug (any bug label `type_of` recognises) counts
as `priority:p1`, so it goes before a feature or task of the same age; every other type and an
issue without a type label count as `priority:p2`, as before. An explicit priority always wins
over the type, also a lower one (a bug with `priority:p3` stays p3).

Closing the dialog without creating keeps the draft per repository: text, type, priority,
release and files while the app runs, all of them but the files also across a restart (files are
not written to disk; their references then go). "Discard draft" starts empty. After creating, the task
opens in its details on the repository page with the link to the forge.

Left out on purpose: templates (a repository's issue templates are for people on the forge; the
description is free text the title is written from) and "start right away" (the autopilot takes ready issues anyway; a paused one waits
for the switch on purpose).

## Report a bug (#1852)

"Report a bug" in the "More" menu of the repository's toolbar opens the same dialog as "New task" on
its bug form. A switch "Task | Bug" below the heading changes the form at any time without losing
anything: the task's description is the bug's "What happened?", files, priority and release are
shared, and the bug's other fields wait in the draft while the task form is open (the
draft keeps them and the open form across a restart, like the rest). "New task" and "Report a
bug" each open on their own form, with whatever the draft holds.

The bug form (`BugFields.tsx`, pure parts in `bugReport.ts`) is kept short (#2045): what was
expected and the steps to reproduce go into "What happened?" in the reporter's own words, and the
worker finds version and platform itself, so the form has no fields for them. In this order:

| Field                     | Notes                                                                                                                       |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| What happened? (required) | The Markdown field with files, as for a task, a little shorter at first; "Sort with AI" beside its label                    |
| How often?                | Not stated, always, sometimes, once                                                                                         |
| How bad?                  | Not stated, crash or data loss, does not work (no workaround), works with a workaround, cosmetic; sets the priority (below) |
| Where from?               | Found it myself, or reported by someone else with the link to the report and the reporter's name                            |
| Log excerpt               | Folded away until opened; whole log files and screenshots are attached as files                                             |

**Priority.** The severity sets the priority field: crash or data loss P0, does not work P1 (the
catalog's priority of a bug without a priority label, `catalog::BUG_PRIORITY`), with a workaround
P2, cosmetic P3. "Not stated" leaves "Automatic", so the bug counts as P1. The priority can still
be changed below; a later change of the severity sets it again.

**The issue.** The core (`create_task` with `bug`, `crates/core/src/bug_report.rs`) always sets
the bug type label (`typ:bug` or the repository's own), and writes the body in the repository's
forge language (its override, else the app setting; "language of the issue" reads the report's
own text), one section per filled field and none for an empty one:

````markdown
## What happened

The OpenAI API key is lost every time the app is closed and reopened (1.5.2, Windows 11). It
should stay across restarts. Settings → API keys → enter the key, quit the app and start it again.

## Environment

- Frequency: always
- Severity: does not work, no workaround

## Logs

<details>
<summary>Log excerpt</summary>

```text
2026-11-23T12:16:53 [WARNING] Preflight FAIL: no API key
```

</details>

## Source

Reported externally by artepdoos.
Extern: https://github.com/owner/repo/issues/164
````

A reporter reached by e-mail is written with the address, and the address gets its own line:

```markdown
## Source

Reported externally by Ana Lima <ana@example.org>.
Extern: mailto:ana@example.org
```

The `Extern: <url>` line stays English in every language, like the question format's markers: the
reply to an external reporter (#1853) finds the origin there. The `Extern: mailto:<address>` line
(#2066) is written when the reporter field holds exactly one e-mail address; the reply then goes
out by e-mail, and once the issue is done "Asked of me" reminds to reply (see
[ai-assist.md](ai-assist.md#reminder-at-the-end-2066)), so the text needs no note about it. The
link line is written only for an http(s) link; the dialog refuses to create while the link field holds something else. The reporter is
named without `@`, so the forge notifies nobody. A log is fenced longer than any backtick run in
it. The title is written from "What happened?". A caller that still sends the former fields
(`expected`, `steps`, `version`, `platform`) gets no section for them. Files go in as for a task;
those the text does not link are listed at the end.

**Workers.** The brief of an issue with a bug label (`brief::is_bug`) asks the worker to reproduce
the bug before changing anything and to keep a regression test that fails without the fix
(`brief::BUG_RULE`), or to say what it tried when it cannot.

**Sort with AI.** Paste a report into "What happened?" (a user's message, a forge notification)
and "Sort with AI" lets the configured AI distribute it over the fields (see
[ai-assist.md](ai-assist.md#bug-reports-1852)). The result is shown for review: each field it
found with its value; "Take over" fills them in (the others stay as they were, a reporter or link
makes it an external report, a severity sets the priority), "Discard" changes nothing. The pasted
text is kept as "Original report", folded, at the end of the issue. Without an AI (none
installed, the store build) or without a usable answer the dialog says so and the fields stay
empty to fill in by hand.

## Screenshots: capture and mark up (#1857)

What a developer reporting a bug needs from a screenshot tool, inside the dialogs that take
pictures ("Neue Aufgabe" and feedback). Chosen after taking a dedicated macOS screenshot tool
apart (its classes, menus and settings): capture, then mark up, then attach.

**Taken over**

- **Capture** ("Screenshot", macOS): Gitoodo's window steps aside and the system's own
  `/usr/sbin/screencapture -i` lets the person drag an area or press Space to pick a window; Esc
  cancels and nothing is attached. The picture opens in the editor at once (`src-tauri/src/screenshot.rs`).
  The temporary file is removed before the command returns; the picture is never logged. On first
  use macOS asks for Screen Recording; without it the picture shows only the desktop, and a failed
  capture says where to allow it. Windows and Linux keep the system shortcut and paste
  (Win+Shift+S or the desktop's tool, then Ctrl+V); the button is not shown there.
- **Mark up** (pencil on an attached picture, or right after a capture; `src/ui/annotate/`):
  arrow (A), box (R), highlighter (H), text (T), numbered step markers (N, counting on from the
  highest), conceal (B) and crop (C), five colours that look the same in light and dark mode, undo
  and redo (Cmd/Ctrl+Z, Shift+Cmd+Z or Ctrl+Y). Enter applies, Escape cancels. Marks are drawn at
  the picture's own resolution, their weight grows with it (a Retina shot gets thicker lines).
  **Conceal** pixelates for good: each block of at least 12 image pixels (more on large pictures)
  takes the average colour of the area, so text below can be neither read nor restored; the
  unconcealed original never leaves the machine. "Apply" without a mark keeps the picture as it
  was; a marked picture becomes a PNG with the same name stem, replaces the attachment in place
  (the description's link to it stays) and is checked against the same limits as any file. A GIF
  is not offered for marking (it may move). In feedback the marked picture goes through the core's
  metadata cleaning again.

**Left out on purpose**: uploading to a storage bucket or the tool's own cloud and sharing links
(the forge is where a picture goes), the screenshot library and history, pinning pictures on the
screen, scrolling capture, text recognition (OCR), the colour picker and pixel ruler, backdrops
and window shadows, delayed capture and global capture hotkeys (Gitoodo is not running as a
capture tool; a global hotkey would clash with the system's own), and a freehand pen (an arrow
or a box says the same, more clearly).

## Interview (#2062)

Next to "Prompts" above the description, "Interview" (not in bug mode) opens a sheet that works
an idea out with the AI before it becomes a task. The person picks **feature idea** (for this
repository, the default) or **product idea** (a new project) and writes the idea in a few
sentences; a description already in the field is the starting text. The AI then asks in short
rounds of at most three questions, each with a one-line "why" and, where it fits, a few options
with one marked as recommended. An empty answer skips the question: the AI decides itself and
notes it as an assumption. The footer shows the progress as it is ("Round 3 · 9 questions"); there
is no hidden limit.

The person decides when it ends. "Summarise now" asks for the description at any time. When the AI
has enough on its own, the sheet says so ("The AI has enough for a description – you can go
deeper.") and shows the description (sections for goal, scope, acceptance criteria, assumptions and
open points) for review; it can be edited. Below it, "Add something" takes more in the person's own
words, and "Go deeper" sends both to the AI, which asks next about the open points and
assumptions the description lists, then about edge cases, what is out of scope, rollout and
risks, and revises the description at the end. Every 15 questions the sheet asks whether the AI
should keep asking or write the description, instead of ending; only a technical bound of 60
questions makes the AI write it (prompt size, see [ai-assist.md](ai-assist.md#idea-interview-2062)).
"Apply" puts the description into the description field (replacing it when it held only the idea,
otherwise below it), "Discard" leaves the field as it was (after asking, see below).

Files: the sheet takes images (PNG, JPEG, GIF, WebP, up to 5 MB each) and small text files
(Markdown, text, JSON, CSV, TSV, YAML, log, patch, up to 200 KB each), at most 10 and 15 MB
together, by "Attach file", by dropping them on the sheet or by pasting, at the start and in any
later round; each shows as a chip with its size and a remove button, and a refused file is named
with the reason. Every round sends all of them: the AI reads text files in the prompt and sees the
images where its agent takes images (otherwise the sheet says so and asks to describe them). On
"Apply" the files join the task's own files by the task's rules (`carryFiles`: limits, the types
the forge takes, unique names) and the description links them at its end, so they go up with the
task like any other attachment; a file the task cannot take (a YAML file, or over the task's
limits) is named. Where the forge takes no files the attachments stay out of the task with a note.
While the sheet is open, pastes and drops go to it, not to the task dialog beneath. How the AI
asks is described in [ai-assist.md](ai-assist.md#idea-interview-2062).

While a round runs, the sheet shows live what the AI does instead of a fixed line: the current
step with a spinner and the time so far (`m:ss`), for example "Reading the repository's profile …",
"Starting the AI agent …", "Reading src/main.rs", "Searching the code for “fn login”", "Searching
the web for “…”" and "Writing the next questions …", a moving band below it, and the last four
steps done with a check mark. After 20 seconds a line says that reading the repository can take a
minute or two. The steps come from the agent's own events (`interview-progress`, see
[ai-assist.md](ai-assist.md#idea-interview-2062)); a step of an older round is ignored.

### Pausing and continuing

The interview is kept per repository beside the task draft (`interviewPause.ts`, `localStorage`
key `gitoodo.ideaInterview.<account>/<repo>`, versioned; another version or broken data is dropped
without a word). Every change is written at once: the scope, the idea, the turns, the draft, the
rounds, the current round's questions and the answers given so far. So nothing is lost however the
sheet closes. "Continue later" in the footer closes it and keeps it; Escape and closing the window
keep it too. "Cancel" (and "Discard" on the description) asks once in the sheet, "Discard the
interview?", with "Back", "Continue later" and "Discard". Before the first round nothing is kept
unless the person typed an idea of their own or attached a file.

Files stay in memory while the app runs. Across a restart text files are kept up to 1 MB of
content; images (and text over that) are kept only by name, and the resumed sheet names them and
asks to attach them again. A round that was running when the person left is sent again on resume
from the stored turns: rounds are stateless in the core, so no session is needed there.

Ways back in: "New task" for that repository shows "Idea in progress: Round 2 · 5 questions,
paused 10 min ago" with "Continue interview" and "Start over" (which asks once before it discards
the paused interview); "Interview" continues it as well. In the repository view a chip "Idea in
progress – continue" under the head opens the dialog straight into the interview.

## Logging

`task_created` (with `bug_report`), `task_create_failed`, `bug_report_sorted` and `idea_interview_round` in the app, `worker.attachments`,
`worker.attachments_failed` and `worker.attachment_unreadable` in the CLI and services; see
[logging.md](logging.md). These never carry texts, file names or tokens; the forge audit log names an uploaded file (`attachment_upload`) like any other forge write.
