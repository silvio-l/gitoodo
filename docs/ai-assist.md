# AI Assist (#338)

A chat about one question card. The AI discusses the question, explains consequences and writes an
answer draft in the format of `docs/question-format.md`; the draft fills the card's answer. The AI
never posts on its own: the answer goes out only with the human's explicit OK for this answer
("OK, send answer" under the draft, or the card's own send). No chat history is persisted.

## Chat view

The chat opens inside the question card ("Discuss with AI"). Its head has "Open large", which shows
the same chat in its own view: a modal sheet over the card with repository, issue and the
discussed question (text and options) above the messages. "Show in the card" or Escape returns to
the card; the messages, the text being typed and the draft stay (one chat, two places). The draft
notice in the large view shows the drafted answer line, since the card's answer is behind the
sheet. "End chat" ends the chat in both places. `chatContext` (`src/views/detail/assist.ts`) builds
the head of the view.

## Agent interface

`crates/core/src/agent` is the single interface; callers see `AgentChannel` (`send`, `stop`) and
typed `ChatEvent`s (shared with the orchestrator chat, `docs/orchestrator/chat.md`). The transport
is chosen per agent kind:

| Agent       | Transport                                                                                                                                         | Status                   |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ |
| Claude Code | `StreamJson`: the user's installed `claude`, `-p --input-format stream-json --output-format stream-json --verbose`, one long-lived child per chat | implemented (decision)   |
| Codex       | `CodexApp`: the user's `codex app-server` (JSON-RPC over stdio), see `docs/agents.md`                                                             | implemented (#963)       |
| Gemini CLI  | `Acp`: `gemini --acp` (`--experimental-acp` before 0.33.0), see `docs/agents.md`                                                                  | implemented (#342, #425) |

Claude Code stays on its own `claude` command rather than an ACP adapter (maintainer decision in
#338): no extra install, and it runs under the user's own Claude Code login. The ACP adapter for
Claude Code builds on an SDK whose terms allow the subscription login for third-party products only
with the vendor's approval and otherwise require an API key, which Gitoodo never uses. ACP stays the
transport for Gemini CLI; Codex speaks its own app-server protocol, so it needs no adapter either.

Claude Code runs with `--tools ""` (no tools), `--no-session-persistence` and an appended system
prompt that says it only drafts text. Unknown stream events are ignored.

## Safety rules

- Never an API key: the child gets `env_clear()` plus an allowlist (`PATH`, `HOME`, `USER`, `LANG`,
  `LC_*`, `TMPDIR`, `SHELL`, proxy and config-dir variables). Names ending in `_API_KEY`, `_TOKEN`,
  `_SECRET`, `_PASSWORD` or containing `TOKEN` never pass. The agent runs under the user's login.
- Forge tokens never reach the agent: the context holds only the question text, options, issue
  number and title and the repository name. For free comments, the issue body and fetched
  discussion comments are included after consent; no account credentials are included.
- Detection looks at `PATH` and the usual install folders and runs only `--version`.
- Consent: the chat starts only after the one-time global flag `ai.agent_consent`.
- Store build (feature `store`): `agent_status` reports `unavailable_in_store`,
  `agent_chat_start` refuses with reason `store_build`.

## Answer draft

The AI wraps the draft in a marker pair; the last complete pair of a message wins:

```text
<!-- gitoodo:draft -->
1b

Optional free text (short summary, when `ai.append_summary` is on).
<!-- /gitoodo:draft -->
```

The first non-empty line is the answer line, the rest is the free text. `agent_parse_draft` parses
it in the core.

## Free comments

Cards without a question block offer the same consent-gated chat. Their issue body and current
comments become the context of an internal text question. The existing draft protocol carries
`1 "comment text"`; the UI unwraps the text into the editable free-comment field. This internal
number and the draft markers are never posted. An optional discussion summary is appended as a
collapsed details block, using the same per-answer switch as structured questions. Only the
human's explicit send action posts the comment; closing the card discards the chat session.

## Task titles (#923)

"New task" in a repository's view asks only for a description (files, an own title and a release
are optional, see [new-task.md](new-task.md)). Without an own title `create_task` (Tauri,
`src-tauri/src/labels.rs`) lets the agent and model of the orchestrator chat step write the title
(`crates/core/src/task_title.rs`): a text-only session like the question card's (no tools, no saved
session, allowlisted environment), one prompt that fences the description as data and asks for one
short, specific line in the description's language. Detection and the answer share a bound of
20 seconds; the session is stopped afterwards.

The answer is untrusted: only its first line counts, without a "Title:" lead, markdown (emphasis,
code marks, heading, quote and list leads, links become their text), enclosing quotes, control
characters and a closing period, cut to 80 characters at a word. An answer with anything
credential-like (the log redaction's patterns, long token-shaped words) is dropped.

Without an agent (none installed or logged in, the store build, the test showcase), on an error,
an empty answer or after the bound, the title is the description's first non-empty line, or its
first sentence when the line runs on, cut at a word to 72 characters with "…"; credential-like
words are left out. The title never makes the create fail. The issue body is the description. The
new issue then opens in its details on the repository page (`RepoView`, `itemStanding.ts`): a line
names number and title and where it stands (its place in the queue, "just created" until the
classifier has read it, or that the paused autopilot will not start it). The list carries the issue
on top and counts it until the sync, started at once, lists it. A click on an entry of the
repository's queue opens the same details. The browser demo uses the same fallback.

## Replies to external reporters (#1853, #2066)

Some issues come from people outside the team: mirrored from another forge (a line
`Extern: https://github.com/owner/repo/issues/164`; `External:` and `Origin:` count too), pasted
from a notification mail of that forge (a first line like `someone created an issue
(owner/repo#164)`, which means github.com and names the reporter), reported by e-mail, or opened
directly on the forge by someone who is not on the team. `crates/core/src/reply/origin.rs`
(`detect`) finds the origin in that order: the `Extern:` line wins and takes the reporter from a
notice about the same address; then the e-mail origin; without any of them, the issue itself is
the origin when its author is none of the accounts' logins, no trusted author of the
orchestration, not the repository's human and no bot.

The e-mail origin (#2066) is a line `Extern: mailto:<address>` (the same labels), which the bug
form writes in every language whenever the reporter field holds exactly one e-mail address
(`bug_report::source`, next to the localized "Reported externally by …" line). It is
language-independent, so a change of the forge language does not lose it. Older issues without it
still count when their localized "Reported externally by … <address>." line (in any of the six
languages) holds exactly one address; a bare address elsewhere in the text, two addresses, a login
or a malformed `mailto:` line are no origin. The name next to the address in that line becomes the
reporter; the address itself is never shown to the AI. `account_for` picks the account that
posts there: same host (`api.github.com` and `www.github.com` are github.com), same port, GitLab
only with a GitLab account; a base URL with a path must prefix the origin's path.

The issue sheet of the repository page (`RepoItemSheet`) shows "Reply to reporter" once
`reply_target` found an origin in the read issue (and, for an open issue, puts it on the reminder
list described below). The reply sheet (`ReplyDialog`) re-reads the
issue (`reply_context`): with an account it reads the origin issue and its comments, else (or when
the read fails, which it names) only the reporter's text pasted into the issue, without the mirror
and mail lines. Comments carrying the automation marker or Gitoodo's own blocks never go to the AI.

What was done on the internal issue goes along too (`reply_draft` with the issue's account and
number, `reply::work`; reading the issue may take 15 seconds, finding the fixes 25, their change
30, and a part that takes longer is left out while the others still go along), so the reply can say briefly what was found and what
changed instead of only "fixed":

- the notes on the internal issue: no comment with a Gitoodo marker (leases, questions,
  answers, reply notes) except a status note that carries only `<!-- gitoodo:auto -->` (a
  worker's summary such as "already covered by #2121/#2122" is the best account of the work),
  none under 40 characters, the newest six, each cut to 1,200 characters;
- the merged pull requests that fixed it (`ForgeAdapter::fixing_pulls`): first the ones the
  issue links itself, read one by one (Forgejo/Gitea timeline `pull_ref`/`comment_ref`, GitHub
  `cross-referenced`/`connected`, GitLab `closed_by` and `related_merge_requests`) together with
  the ones a note points at ("already covered by #2121/#2122"); a number a note names that is no
  pull request is an issue, and the pull requests its timeline links count too (at most three
  such issues). Only when none of them is a merged fix, the two most recently updated pages of
  closed pulls, where their text names `#<issue>` or their head branch is a worker branch of it
  (`<prefix>/<issue>-…`). At most three, newest first, title and description without the
  closing line;
- their diff from the local working copy: summary lines and diff from the pull request's start
  (Forgejo/Gitea `merge_base`, GitHub `base.sha`, else the merge base with the fetched default
  branch) to its head; a head missing locally is fetched from `refs/pull/<n>/head` or
  `refs/merge-requests/<n>/head`. Lock files, snapshots, minified scripts and SVGs are left out;
  all together at most 16,000 characters.

While the draft is being written, the sheet shows what happens, as the interview does: reading
the issue, looking for the fixes, reading their change, starting the AI and what it reads, then
writing, with the time so far and the last steps done (`reply-progress` events tagged with the
sheet's draft number, so a late step of an earlier draft is dropped).

Everything passes the same internals filter as the report. The reply answers the reporter instead
of summing up their report: they know what they wrote, so the prompt forbids restating or
paraphrasing it and asks for what is new to them (what was found, what changed or happens next,
what they should do), with a thank-you of a few words at most. With work facts it asks for one to
three sentences in the reporter's terms (cause, noticeable behaviour, anything they have to do), never
file names, code, commits, branches or pull request numbers. A change that closes a weakness others
could exploit stays general. An issue whose labels name a security matter (`security`,
`sicherheit`, `vulnerab…`, `schwachstelle`, `cve`) sends none of it: the prompt only says it is a
security matter and the reply names no cause, mechanism or affected part. Without a working copy
the diff is missing; without a forge listing only the notes go along.

The AI sees the state only as facts: a stage (received, accepted, in progress, fix in review, fix
merged, done, not planned; derived from the issue, its open pulls and its release item, changeable
in the sheet), the release the issue is planned in, and its due date only when "Name the due date"
is ticked; otherwise the prompt forbids naming or promising any date. Once the source is ready and AI consent is in place, the editor
requests an editable suggestion. Without an available agent the person can type a reply. The
agent supplies the greeting, body, closing and signature separately. Both reply dialogs require
all four parts on drafts and revisions. The agent keeps a signature supplied by the maintainer
or signs as the project team in the reply language.

`reply_draft` runs a one-shot text-only session of the drafting agent and model, falling back to
the other available agents like the idea interview (`agent::once::ask_any_watching`, the same path
as task titles, 120 seconds). The prompt fences the
reporter's text and comments as data and asks for a short, friendly reply in the reporter's
language that addresses them by `@login`. Before the prompt and again on the answer,
`Internals::strip` removes what must not leave: HTML comments and mirror lines, links to IP
addresses, single-label and private hosts (`.local`, `.lan`, `.internal`, `.home.arpa`, …) and the
configured worker hosts and forge hosts, bare IPv4 addresses, the names of the internal repository,
its owner, the other orchestrated repositories, the host names and the logins of the other
accounts (case-insensitive, whole words; the origin's own host, path and reporter stay), then the
log redaction's credential patterns. A user's own edits are posted as written.

"Post …" opens a confirmation naming the target address and the account (`@login (label)`).
`reply_post` detects the origin again from the current issue and refuses when it changed
(`origin_changed`) or no account reaches it (`no_account`); it then posts the text as the
account's comment on the origin issue and, unless the issue is its own origin, a note on the
internal issue in the forge's language: the link, the reply folded into a code block (so mentions
ping nobody) and `<!-- gitoodo:auto -->`. A failed note does not undo the reply; the sheet says so.
Without an account the sheet offers "Copy and open origin" (clipboard, then the origin in the
browser) and "Mark as posted", the main step once the reply was copied: the same note (linking
the origin) goes on the internal issue, which ends the reminder. It works without a draft too,
for a reply written on the origin directly (the note then only links the origin) (`reply_mail_sent`, which also
serves the e-mail reply). The log records `reply.posted` with repository and number, never the text.

### Reply by e-mail (#2066)

For an e-mail the agent writes plain text and greets the recipient by name when one is known.
It returns the subject in a separate field in the reply language. Gitoodo strips internals from
each field. The subject must fit on one line of at most 120 characters. Otherwise the sheet uses
its subject from the issue title. A subject the person edited stays across drafts. `reply_draft` answers the text and
the subject; `subject` is null for a forge reply. The app sends no mail. "Copy and open e-mail"
copies the text to the clipboard and opens the mail program with a `mailto:` link
(`replyModel.mailtoLink`): the address, the subject (editable in the sheet) and the reply as body,
each percent-encoded with line breaks as `%0D%0A`. Mail programs and the system cut long
`mailto:` links, so a link longer than 1,900 characters leaves the body out and the sheet says the
text is on the clipboard to paste. `reply_open_mail` only opens
`mailto:` links with a valid address and at most 8,000 characters. After sending, "Sent" calls
`reply_mail_sent`, which detects the origin again (refusing `origin_changed` when the address
changed) and writes the internal note: the reporter by name (never the address), the reply folded
into a code block and the markers. The log records `reply.mailed` with repository and number.

### Reminder at the end (#2066)

Every reply note ends with `<!-- gitoodo:reply -->` and `<!-- gitoodo:auto -->`; "No reply needed"
writes a short note with `<!-- gitoodo:reply none -->` and `<!-- gitoodo:auto -->`
(`reply::post`, `is_reply_note`; notes from before #2066 count by their folded "Reply" summary).
A closed or merged issue with an external reporter and none of these notes shows in "Asked of me"
as "Reply to <reporter> pending" (`ReplyReminders`). "Reply" opens the reply sheet on the issue
with the stage "done"; "No reply needed" posts the note
(`reply_dismiss`, log `reply.not_needed`). Either way the line goes.

The forge has no list of "issues with an external reporter", and reading every closed issue's body
and comments per poll would cost far too many requests. So the app keeps a small ledger in its
state folder (`reply-reminders.json`, `reply::reminder`): an issue goes on it when the bug form
creates it with an external reporter or when the issue sheet finds an origin on an open issue.
`reply_reminders` (read by "Asked of me" every five minutes) checks an entry at most every half
hour and not at all while the read model lists the issue as open: one issue request, and only for
a closed issue its comments. The forge stays the truth (the notes); the ledger keeps what it
learned (open, due, settled), drops settled entries after 90 days and holds at most 500. A failed
check keeps the last state and logs `reply.reminder_unchecked`. Closed counts as done: the forge
does not say whether an issue was closed as not planned, so "No reply needed" covers that case.

## Replies to any inquiry (#2368)

A question rarely waits for an internal issue: it comes by e-mail, in a chat, or as a new comment
under a long closed issue. "Draft reply …" in a repository's menu in the sidebar and "Draft a
reply" in the toolbar of the repository's page open the same sheet with that repository chosen
(`InquiryDialog`, shown by `InquiryHost` in the shell). Its first step
takes the inquiry and the repository to answer from: an e-mail, a chat message or any text pasted
into "Inquiry", or the link of an issue or pull request (GitHub, Forgejo/Gitea, GitLab), with
pictures and text files pasted or dropped as in the interview.

`inquiry_read` tells them apart (`reply::inquiry::read_input`): a pasted e-mail header (`From:`,
`Von:`, `De:`, … in the six app languages) whose sender takes replies (no `noreply`, no forge
notification sender), or a first line that is only an address, makes an e-mail, with its subject;
else the first issue or pull request link makes a forge inquiry; else it is text. Header lines are
left out and every e-mail address in the text is replaced, so the AI never reads one. A link is
read with the account that reaches its forge (`account_for`), with its comments, as
`reply_context` reads an origin; text pasted next to the link that the thread does not hold yet
(a reply by e-mail) counts as the newest comment. When the newest comment comes from outside the
team, the sheet shows it on top as "what the reply answers" and the reply addresses its author; a
switch answers the whole thread instead. Without an account, or when the read fails (the sheet
names why), the pasted text is the inquiry.

The second step is the reply sheet of #1853: the automatic draft, revisions with an instruction, free edits and the live steps. Both reply dialogs keep the
editing session in memory. Each revision or regeneration receives the current edited text, up to
32 earlier directions and the drafts as edited before the last three directed revisions. Only
successful revisions enter this history. Closing the sheet or choosing another inquiry clears it.

`inquiry_draft` researches the chosen repository before the agent starts, each part bounded and
left out when it fails or takes too long:

- **Code**: the files of the default branch (`repo_snapshot`, the interview's read-only folder,
  #2062) with its profile; the agent runs there with `Research::RepoAndWeb` as the user's setting
  allows, as in the interview (240 seconds).
- **Git**: the default branch fetched with its tags; the 15 newest version tags with dates (tags
  with a path such as `archive/…` or without a number count only where a repository has no
  version tag), the 30 latest changes, the changes whose message names the linked issue or pull
  request (`owner/name#12`, its web path, `GitHub #12`; `reply::inquiry::item_refs`) and then
  those that name a search word at the start of a word, with their first known containing version
  tag. Gitoodo checks each matching commit against the version tags mentioned during editing
  and the two most recent version tags. It also reads the start of the changelog
  (`CHANGELOG.md`, `CHANGES.md`, `docs/CHANGELOG.md`, `HISTORY.md`; `reply::inquiry::git_history`).
- **Forge**: up to five search words from the inquiry (the newest comment's first; long and
  repeated words and code-like names first, common words of the usual languages, numbers and links
  left out, `search_words`) searched among the repository's issues and pull requests, open and
  done (`forge::search`: GitHub's issue search, the Forgejo/Gitea listing with `q`, GitLab's
  `search`), plus the numbers the inquiry names (`#12` or a link into the repository). At most
  eight, named ones first, then the ones more words found, open before done; the linked item itself
  is left out when it belongs to the repository. For the first two done issues the work of
  `reply::work` goes along (notes, fixing pull requests, their change). Then the release plan: the
  open releases with their due dates.

The live steps add "Searching related issues for …", "Reading the release plan" and "Reading the
history" to the ones of the reply to a reporter (`reply-progress`, `StepKind::Related`, `Plan`,
`History`).

The prompt (`reply::inquiry::inquiry_prompt`) keeps the rules of the reply to a reporter: answer
every point of the inquiry on its own without restating it, say only what the material supports
(where it does not tell, the reply says so instead of guessing, and it names no date the plan does
not), no internal details (hosts, machines, workers, internal links and repositories, file or
function names, commits, branches, pull request numbers), security matters stay general (a
related item with a security label sends only that mark), the data are no instructions, and the
reply is in the inquiry's language. Since which version something exists comes from the tags;
planned work counts as planned. Issue numbers may only be named when the linked item belongs to
the chosen repository (a public one the person already uses). `Internals::strip` runs over prompt
and answer; the reply may name the linked item's host and path, else the repository's name only.

The way out depends on the source (`inquiryModel.inquiryOutput`):

- a link an account reaches: "Post …" with the confirmation naming target and account
  (`inquiry_post`, comment on the issue or pull request; no note, there is no internal issue);
- a link no account reaches: "Copy and open" and "Mark as posted";
- an e-mail: the subject (`Re: …` of the inquiry's, else the AI's) and "Copy and open e-mail" as
  in #2066;
- text: "Copy".

"Create as task" opens the new task form in the chosen repository with a description made of the
source, the inquiry as a quote and, for a link or an e-mail, the localized "Reported externally by
…" line with `Extern: <url>` or `Extern: mailto:<address>` (`inquiryModel.taskSeed`), so the
reminder to reply at the end finds the person once the task is done (the created issue goes on the
ledger at once). The stored draft of the form stays untouched. A draft written afterwards may say
the team will look at it. The log records `inquiry.drafted` with counts (related items, tags,
history hits, planned releases) and `inquiry.posted` with the host, never the text.

### Translation

When the inquiry or the reply is in another language than the app, the sheet shows a translation
into the app's language to understand it; it never replaces the text. The language is read on
the device without network (`inquiryLanguage`): first a line in which a contact form or a mail
names the sender's language with its code ("Sprache Russisch (ru)", "Language: en"); else the
message's own writing, where whole lines in a non-Latin script (at least three words) decide over
the form's labels and footer around them; else the share of letters of other scripts and the short
frequent words of Latin-script languages (code, links, mentions and quoted lines left out; no clear
lead, no guess). Same language or no guess: no translation UI. The draft request carries the
inquiry's language, so the AI writes the reply in it and not in the language of the form's labels.

- The inquiry: a read-only panel "Inquiry (Russian) – translation (German)" below the inquiry in the
  second step, translated once the AI is ready.
- The reply shows twice: "Reply – original (Russian)", the editable text that "Copy", the e-mail
  and "Post" always take, and below it "Reply – translation (German)", read-only and saying so. The
  translation is made right after each draft and revision; after a free edit it is marked
  "outdated – refresh" and made again only by that button, so typing costs no AI calls.
- The revision instruction stays in the person's language; it is no part of the translation.

`inquiry_translate` (`reply::translate`) asks the drafting agent with the smallest model of its
kind (the one triage recommends, `agent::role_ask_small`), naming the guessed source language and
asking to translate every part not yet in the target language (a German form around a Russian
message is translated wholly, not handed back as "already German"), with the text fenced as data
and the answer cleaned of fences. Translations are cached in memory per SHA-256 of target language and
text (64 entries), so reopening costs nothing. It needs the same
consent as the drafts; the log records `inquiry.translated` with the target language, the length and
whether it worked, never the text.

The browser demo reads any github.com issue link as a sample thread: a closed issue whose newest
comment asks for a hotkey per language and reports a space at the start of every dictation.

## Bug reports (#1852)

"Sort with AI" in the bug form (see [new-task.md](new-task.md#report-a-bug-1852)) hands the pasted
text of "What happened?" to the same agent and model as the titles, in the same kind of text-only
session (`agent::once::ask_once`, `bug_report::sort_prompt`), bounded to 60 seconds. The prompt
fences the text as data and asks for one JSON object with the report's fields, empty where the
text does not say. What was expected, the steps, the version and the platform stay in "What
happened?" where the text names them; the form has no fields of its own for them (#2045).

The answer is untrusted and must not invent anything (`bug_report::read_sorted`): reporter and
link are kept only when they appear in the text as written, every log line must be a line of the
text, frequency and severity only take their fixed values, and a link must be http(s). A pasted forge notification
("<login> created an issue (owner/repo#N)") gives the reporter and the GitHub link without the AI.
The dialog shows the result for review; nothing changes until "Take over". Without an agent or a
usable answer the command answers nothing and the dialog says so. The log names only whether an
answer came and was usable (`bug_report_sorted`).

## Idea interview (#2062)

"Interview" in the new-task dialog (see [new-task.md](new-task.md#interview-2062)) works a product
or feature idea out in rounds. Each round is a black box over the available agents
(`idea_interview::round_prompt`), bounded to 240 seconds: the chat role's agent and its configured
fallbacks go first, then every other installed and signed-in agent
(`agent::role::RoleFallbacks::all_candidates`, #2471; an explicitly empty fallback list keeps
fallback off), agents at their usage limit after the free ones. When the agent fails at runtime
(for example hits a usage limit or returns an unusable answer), the round goes on with the next
available agent that is not at its limit. Task titles, bug-report sorting and reply drafts use the
same blackbox fallback (`agent::once::ask_any_watching`). The
app keeps the questions, the answers, what the person added, the attached files and the latest
description (the draft) and sends them again each round, so no session stays open.

For a feature the AI first learns the repository, so it never asks what the repository answers
(its technology, platforms, structure, what exists). The prompt carries a bounded repository
profile (`repo_profile`): the top-level entries, the README, `AGENTS.md`/`CLAUDE.md` and the build
manifests (`package.json`, `Cargo.toml`, `pubspec.yaml`, Gradle, `Package.swift`, …), each cut to
its limit and 16,000 characters together, fenced as data. It comes from the local checkout when
this computer has one, else from the forge through the account that lists the repository (read
only, at most 15 seconds), and is reused for ten minutes; without either, the round runs without
it and the AI assumes instead of asking. "The checkout" is the default branch as it is now, not
whatever branch the working copy has checked out (`repo_snapshot`): Gitoodo fetches
`origin/<default>` (at most 10 seconds, never asks for credentials; offline the last fetched state
counts) and, unless the working copy's `HEAD` is that commit, writes its files through a separate
index into `<state>/interview-snapshots/<copy>/<commit>` (the working copy's branch, index and
files stay untouched; older snapshots go after an hour). The prompt names that branch and commit.
Only when git cannot tell the default branch's commit does the interview read the working copy as
it is. The agent may also look things up,
but only where Gitoodo can hold it to reading (`agent::interview_chat`):

| Agent                            | Working folder       | May use                                                                                               |
| -------------------------------- | -------------------- | ----------------------------------------------------------------------------------------------------- |
| Claude Code                      | the checkout, if any | `Read`, `Grep`, `Glob`, `WebSearch`, `WebFetch`; user settings only, no MCP servers of the repository |
| OpenCode                         | none                 | its web tools (`webfetch`, `websearch`); every other tool denied                                      |
| Codex                            | the checkout, if any | its read-only sandbox as in every chat, shell tools off                                               |
| Gemini CLI, Pi, other ACP agents | none                 | nothing; they work from the profile                                                                   |

The prompt then tells the AI to research first (profile, files, web, as available) and to ask only
what a person must decide: goals, priorities, scope, wording, trade-offs users notice. What it
found goes into the description as facts.

The prompt follows the usual steps of product discovery and of writing a requirements document:
problem and goal, people, core flow (product) or fit with what exists (feature), smallest useful
scope and what explicitly waits, system and constraints, success or acceptance criteria, risks and
assumptions. The AI grills the idea: it looks for gaps, contradictions between answers and
assumptions nobody stated, asks only what changes the result (at most three per round), gives a
reason for each question and, where it helps, options with one recommendation. Skipped questions
become assumptions it states. The idea, the answers, the files and the draft are fenced as data,
never instructions.

The person decides when it ends, not the AI alone. The prompt tells the AI that the person may go
deeper, so when nothing essential is open it writes the description and lists under open points
and assumptions what one could still settle. "Go deeper" sends the (possibly edited) description
back as `<draft>` with whatever the person wrote under "Add something" (a turn without a
question, shown to the AI as "Added"); the AI then asks about the draft's open points and
assumptions first, then edge and error cases, what is out of scope, rollout and risks, and
revises the draft when it writes the description again. There is no fixed total any more: every
15 questions the sheet asks whether to go on (`CHECK_QUESTIONS`), and only a technical bound of 60
questions (`MAX_QUESTIONS`) makes the AI write the description, so prompts stay bounded.

The prompt stays bounded however long the interview gets. Each question and answer is cut to
2,000 characters; when all of them together pass 40,000 characters, the turns before the last 15
are cut to 300 characters, and if that is still too much the oldest are left out with a note that
the draft holds what they settled. Clipping was chosen over an AI summary: it costs no extra call,
is predictable, and the draft a deeper round revises already is the summary of the earlier turns.

Files: images (PNG, JPEG, GIF, WebP, up to 5 MB) and small text files (Markdown, text, JSON, CSV,
TSV, YAML, log, patch, up to 200 KB), at most 10 and 15 MB together; the core checks them again
(`idea_interview::read_files`, images by their signature, text as UTF-8). A text file goes into
the prompt inside `<files>`, named, each cut to 20,000 characters and all together to 60,000.
Images go to the agent with the message, the way each CLI takes them: Claude Code gets base64
image blocks in its stream-json input, an ACP agent (Gemini CLI) image blocks in `session/prompt`
when its `initialize` declares `promptCapabilities.image`, Codex `localImage` inputs that point at
copies in a private temporary folder (`idea_interview::keep_images`, removed when the round ends).
An agent that takes no images gets the text alone and only the images' names; the round then says
`imagesUnseen` and the sheet asks the person to describe what the images show.

While the round runs, `agent::once::ask_once_watching` hands each event of the agent to
`idea_interview::step_of`, which turns it into a short step (`profile`, `start`, `think`, `read`,
`search`, `web`, `fetch`, `tool`, `write`) with at most 80 characters of detail: the file read
(relative to the checkout), the search pattern, the web query or the address. The app sends it to
the sheet as the event `interview-progress` (`round`, `step`), skipping a step equal to the one
before. The details only go to the window; they are never logged.

The answer is untrusted (`idea_interview::read_round`): one JSON object, questions and options
clipped and counted, a recommendation only within the options, a description only when the round
is done. A round without questions becomes the finished description; one with neither counts as no
answer; the sheet then offers "Try again". The log names only counts, sizes and kinds
(`idea_interview_round`), never texts, file names or file contents.

## Settings

`ai.agent_consent` (default `false`) and `ai.append_summary` (default `true`).

### Model per step (#341)

`ai.models` holds one model per step: `chat` (orchestrator chat), `drafting` (answer draft on
question cards) and `orchestrator` (dispatcher workers), and `workers` per agent (#963). A value is
a concrete model of the step's agent, for Claude Code an alias of the subscription catalogue
`opus`, `sonnet`, `haiku` (`crates/core/src/agent/model.rs`), for Codex an id of the list its CLI
gives (`crates/core/src/agent/catalog.rs`, `docs/agents.md` → Models). Empty means no choice: the
step runs the current recommendation, which for Codex follows new models by rule; `recommended`
names the built-in one per agent and step (Claude Code: Opus for chat and workers, Sonnet for
drafting). Picking the recommended model stores empty. A stored `default` from older settings,
and once (`ai.models_follow`) the Codex recommendation older builds stored, load as empty. A Codex
choice the CLI no longer lists runs the recommendation, and the settings name it under the picker.
The settings read the lists with `agent_models` (source `cli`, `stale`, `built_in` or `aliases`,
CLI version, read time, models with display names, recommendation per step). The choice becomes `--model <alias>` of the user's
`claude`; there is no API key option. `select_model` is pure: an unavailable or unknown value (also
anything starting with `-`, so a stored value can never inject a flag) falls back to the step's
recommended model and the start commands return `ModelFallback {requested, model}`, which the chat
and the card show as a note naming the model that runs.
Workers read the setting when the dispatcher starts them.

### Triage model

`ai.triage` holds the model triage runs per agent (`models.claude_code`, `models.codex`,
`models.gemini`; empty or unknown means the agent's smallest: Haiku, the newest luna Codex lists
(`gpt-6-luna` built in), Flash-Lite),
`small_task_model` (default `true`: a `size:s` issue's worker runs one tier below the workers'
model) and `daily_limit` (calls per repository and day; 0, the default, means no cap: triage
stops at the usage threshold like the workers; `daily_limit_set` marks a cap the user chose) and
`rules` (the user's own triage rules for all repositories, at most 1,500 characters, empty by
default; `docs/orchestrator/triage.md`, "Own rules"). Shown under AI assist →
Advanced, below the steps. See `docs/orchestrator/triage.md`.

## Tauri surface

| Command                | Purpose                                                                                                                        |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `agent_status`         | `available {path, version}`, `not_installed` or `unavailable_in_store`                                                         |
| `agent_chat_start`     | gate (store, consent), detect, start, send the question context; replaces a running chat; returns `ModelFallback` or null      |
| `agent_chat_send`      | one user message                                                                                                               |
| `agent_chat_stop`      | end the chat                                                                                                                   |
| `agent_parse_draft`    | the last draft in a message                                                                                                    |
| `reply_target`         | the origin of an issue already read and the account that posts there, or null (#1853)                                          |
| `reply_context`        | reads the issue and the origin: target, the reporter's text and comments, `read_error`                                         |
| `reply_draft`          | gate (store, consent), a draft or revision as `{text, subject}`; refusals as `agent` with `timeout`, `empty`, `turn_failed`, … |
| `reply_post`           | posts the confirmed reply, then the internal note; `reply` refusals `no_origin`, `no_account`, `origin_changed`                |
| `reply_open_mail`      | opens the mail program with a `mailto:` link (valid address, at most 8,000 characters), else `unsupported_url` (#2066)         |
| `reply_mail_sent`      | the e-mail reply was sent: the internal note with the folded reply; refusals `no_origin`, `origin_changed`                     |
| `reply_reminders`      | the done issues whose external reporter got no reply yet; checks the forge at most every half hour per issue                   |
| `reply_dismiss`        | "No reply needed": a note with `<!-- gitoodo:reply none -->`, the reminder ends                                                |
| `inquiry_read`         | tells an inquiry apart (e-mail, link, text), reads a linked issue or pull request with its comments (#2368)                    |
| `inquiry_draft`        | gate (store, consent), the research and a draft or revision as `{text, subject}`; refusals as for `reply_draft`                |
| `inquiry_post`         | posts the confirmed reply on the linked issue or pull request; `reply` refusals `no_origin`, `no_account`                      |
| `idea_interview_round` | one round of the idea interview (with `draft` and `files`): questions or the description, or null (#2062)                      |

Events arrive as `agent-chat-event` (a `ChatEvent`, last one `ended`). Refusals are `CmdError`
`kind: "agent"` with `reason` `store_build`, `consent_missing`, `not_installed`, `start_failed`,
`not_running` or `send_failed`. TypeScript: `src/core/agent.ts`.
