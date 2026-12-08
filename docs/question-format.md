# Gitoodo question format (version 2)

This document is the single source of truth for the format that agents use to ask a human a question in a forge
issue or comment, and for the answer comment that Gitoodo posts back. The parsers (`src/question/` and
`crates/core/src/question.rs`), the agent skill
(`skill/gitoodo-questions/SKILL.md`) and the tests follow it. The examples below are extracted and parsed by a test,
so they cannot drift from the parsers. Both question parsers read the examples directly from this document and
compare their complete results against `tests/question-examples.expected.json`. When changing the format, update
the examples and their shared expected results together; do not copy example inputs into another fixture.

Version 2 replaces version 1; v1 blocks and answers are no longer read. The machine-read parts are fixed and
English (markers, `kind`, `Deadline:`, `Recommendation:`, `(yes/no)`, `(multiple)`, `(text)`, the answer tokens `yes`,
`no`, `explain`, `other`). The human-read parts (the header line, context, questions, option labels, consequences, reasons)
are written in the language Gitoodo writes in on the forge (en, de, es, ar, hi, zh-Hans): the setting "Language on the
forge" (the app language, English, the issue's language or a fixed language), which a repository can override. "The
issue's language" is read from the issue's title and body without code, links and mentions; when the text is short,
mixed or in another language, the app language is used. Readers never depend on that language: answers are
understood in every supported language (`yes`, `ja`, `sí`, `نعم`, `हाँ`, `是`, …; see "Answer comment").

The format is an open standard: any agent, tool or forge integration may write and read it without Gitoodo. Its
public, versioned home is https://gitoodo.com/spec/questions/v2/, generated from this document when the
site is built. Section anchors are the GitHub-style slugs of the headings (`#answer-comment`, `#tolerant-reading`,
`#plain-answers`), so links into this document work the same in the repository and on the site.

## Compatibility promise

Version 2 is stable. Within version 2 these never break:

- A block or answer comment that follows the exact grammar of this document stays valid and keeps its meaning: the
  markers, `v2`, the `id` and `kind` attributes, the header, context, `Deadline:`, question, option and
  `Recommendation:` lines, the kind suffixes and the answer tokens (`1b`, `2 yes`, `3 "text"`, `explain`,
  `1 other "text"`).
- The machine-read parts stay English and keep their spelling; the block kinds `worker`, `approval` and
  `clarification` keep their meaning.
- A reader never demands more than this document demands today, so a writer that follows it is understood by every
  version 2 reader.
- The rule for detecting an answered question stays the same, and the forge remains the only source of truth. The one
  clarification (#764): a comment carrying a Gitoodo machine marker is never the human's reply, even under the human's
  login (see "Gitoodo comments").
- The URL above and its section anchors stay valid for as long as version 2 exists.

What may change within version 2:

- Tolerant reading may accept more slips, words and languages. It never changes how an exact block is read.
- Explanations, examples and the wording of this document may be clarified without changing a rule.
- How an app presents a card (layout, hints, controls) is not part of the format.

Anything that would break a valid version 2 block or answer gets a new version with its own marker (`v3`) and its
own URL (`/spec/questions/v3/`). The version 2 page stays published with its rules unchanged.

## Design goals

- Works on Forgejo, Gitea, GitHub and GitLab without any server-side support.
- Reads well as plain Markdown when the app is not used (a human can answer with a normal comment).
- Machine-readable: the app renders an answer card, the agent parses the answer.
- Agents write the exact format below; the app reads leniently (see "Tolerant reading") so that slips, hand-written
  questions and plain human answers still work. Anything that is not clearly a question stays plain text. Nothing
  ever crashes or half-renders.

## Question block

A block is delimited by two HTML comments. HTML comments are invisible in the rendered Markdown of all four forges,
and the text between them renders as normal Markdown (a numbered list with the options as lines below each item).

```text
<!-- gitoodo:questions v2 id="<id>" kind="<kind>" -->
@<login> **<Name>** (<hint how to answer, e.g. `1b` or `2 yes`>)
<up to 3 context lines>
Deadline: <YYYY-MM-DD>
1. <Question>?
   a) <Option> – <consequence>
   b) <Option> – <consequence>
   Recommendation: a
2. <Question>? (yes/no)
   Recommendation: yes
<!-- /gitoodo:questions -->
```

### Delimiters

- Opening: `<!-- gitoodo:questions v2 id="<id>" kind="<kind>" -->`. `v2` is the format version; `<id>` matches
  `[A-Za-z0-9._-]{1,64}` and identifies the block inside its issue. The answer repeats it. `<kind>` is `worker`,
  `approval` or `clarification` (see "Block kinds"); both attributes are required, in this order.
- Closing: `<!-- /gitoodo:questions -->`.
- A body may contain several blocks. Ids must be unique per issue; for a repeated id the first block wins.
- Blocks inside fenced code blocks (``` or ~~~) are ignored, so documentation can quote the format.

### Block kinds

The `kind` tells the orchestrator (and the app) why the question is asked. It never changes how the block is
parsed or answered; the parsed block carries it as `kind` next to `id`.

| Kind            | Asked by                      | Meaning                                                                                                                       |
| --------------- | ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `worker`        | an agent working on the issue | The worker is blocked on a human decision and continues after it.                                                             |
| `approval`      | the classifier                | A yes/no gate, e.g. for an issue or PR of an untrusted author.                                                                |
| `clarification` | the classifier                | The issue is contradictory or unclear (`needs-clarification`), or a dependency cycle needs a decision (`dep-cycle-N`, #2109). |

Unmarked questions (found in running text) have the kind `worker`.

### Who is asked

A worker never picks the addressee. Each account has one setting, "Agents' questions go to" (Settings → Accounts and
the account step of the onboarding; by default the account's own login, the user the token belongs to; for a bot or
worker account the app asks instead of assuming). A repository's `human` and its routing rules override it there.
`gitoodo ask` writes that person into the header; a `to` that is none of these people (a placeholder such as
`human`, a guess such as `x`, the agent account that opened the issue) is replaced. "Questions for me", the
notifications and the answer detection use the same setting: a `worker` card in a repository with Autopilot rules
that names nobody of these people, and any card that names a placeholder, is read as addressed to the person who
decides, so it shows and that person's reply answers it. A card someone forwarded on purpose keeps its addressee.
The issue's assignees and its author never decide who is asked: they are often the worker or an agent account.
The hint how to answer (`answer like …`) is written in the language Gitoodo writes in on that issue (the repository's
forge language, else the app setting), whatever language the worker started its spec in.

An issue with an open question is never shown as stuck: it waits in "Questions for me" with its question, also while
its labels still say `stalled`. "Stuck" is only for an issue whose runs and resolver neither solved it nor asked.

`gitoodo ask --check` tests a spec and prints the block without posting it. A block whose `id` is already on the
issue is refused, so a retry or a probe never posts the same question twice.

### Content

All lines are optional, except at least one question.

| Part           | Syntax                                                | Notes                                                                                                                                                                                                             |
| -------------- | ----------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Header         | `@<login> **<Name>** (…)`                             | First line. Addresses the human; text after the bold part is free. A login that is no trusted person of the repo (unknown on the forge, no write access) counts as addressed to the user who reads the questions. |
| Context        | up to 3 plain lines between header and first question | More than 3 makes the block invalid.                                                                                                                                                                              |
| Deadline       | `Deadline: YYYY-MM-DD`                                | Among the context lines; does not count as one. At most once.                                                                                                                                                     |
| Question       | `<n>. <text>` with `n` = 1, 2, 3, 4 in order          | 1 to 4 questions per block.                                                                                                                                                                                       |
| Option         | `a) <label>` or `a) <label> – <consequence>`          | Keys `a` to `d` in order. The dash is an en dash or `-`.                                                                                                                                                          |
| Recommendation | `Recommendation: <value>` below the question          | At most once. Agents should always give one (see the skill).                                                                                                                                                      |

### Question kinds

The kind is given by an optional suffix at the end of the question line.

| Kind            | Suffix       | Options             | `Recommendation:` value          | Answer token   |
| --------------- | ------------ | ------------------- | -------------------------------- | -------------- |
| single choice   | none         | 2 to 4 (`a` to `d`) | one key, e.g. `a`                | `1b` or `1bc`  |
| multiple choice | `(multiple)` | 2 to 4 (`a` to `d`) | keys separated by commas: `a, c` | `1ac`          |
| yes/no          | `(yes/no)`   | none                | `yes` or `no`                    | `2 yes`        |
| free text       | `(text)`     | none                | not allowed                      | `3 "any text"` |

A recommendation may be followed by ` – <reason>`; the reason is ignored.

A single choice asks for one option, but the human may combine several: a click in the app picks one option, and
an option can be added on purpose (the card's "choose several" control or a Cmd/Ctrl-click). The answer then carries
every chosen key like a multiple choice (`1bc`). Agents read such an answer as "all of these options" (see the skill).
The question block itself is unchanged: a single choice still has at most one recommended key.

## Answer comment

The app posts one comment per answered block:

```text
<!-- gitoodo:answer v2 id="<id>" -->
<answer line>

<optional free text, Markdown>
```

- Line 1 is the marker with the same `id` as the block.
- Line 2 is the answer line: space-separated tokens, one per answered question, in question order:
  - single or multiple choice: number plus the chosen keys in alphabetical order, no separator: `1b`, `3ac`;
  - yes/no: number, a space, `yes` or `no`: `2 yes`;
  - free text: number, a space, then the text as a double-quoted JSON string (`\"` and `\n` escapes): `4 "Berlin"`;
  - "please explain better", for every kind: number, a space, `explain`, optionally a space and a note what is unclear
    as a double-quoted JSON string: `2 explain` or `2 explain "What does staging mean here?"` (see "Explanation
    requests");
  - "none of these fits", for single and multiple choice: number, a space, `other`, a space and the person's own
    answer as a non-empty double-quoted JSON string: `1 other "Only test it internally first"` (see "Own answers").
- Questions can be left out (partial answers are valid). Each number occurs at most once.
- After one blank line follows optional free text, the person's note ("Anmerkung"). It is plain Markdown and not
  interpreted (see "Notes").

An answer line that does not match this grammar makes the whole comment "not an answer" (it stays an ordinary
comment). The tokens are case-insensitive when parsed; the app always writes the lowercase English tokens.

Every supported language is understood when reading, in the answer comment and in plain answers:

| Meaning | Words                                                                      |
| ------- | -------------------------------------------------------------------------- |
| yes     | `yes`, `ja`, `sí`, `si`, `نعم`, `हाँ`, `हां`, `是`, `好`                   |
| no      | `no`, `nein`, `لا`, `नहीं`, `नही`, `否`, `不`                              |
| explain | `explain`, `erklären`, `explicar`, `اشرح`, `समझाएं`, `解释`                |
| other   | `other`, `anders`, `andere`, `otro`, `otra`, `أخرى`, `آخر`, `अन्य`, `其他` |

A word ends at whitespace, `,`, `;`, `.` or a quote; digits and keys (`1ac`) stay as described above.

### Explanation requests

Instead of choosing, the human can send a single question back with `<n> explain` when the question, the options or
the decision criteria are not understood. It is allowed for every question kind and can be combined with answers to
the other questions of the same block (`1b 2 explain "What does b cost?" 3 yes`). The optional note is a JSON string like
a free-text answer; an empty note is written as no note.

The agent re-asks exactly the questions marked `explain` in a new block (new `id`) with a fuller explanation of the
question, the options and the decision criteria, and keeps the other questions as answered. For the app the block
counts as answered like after any other partial answer, so the question is no longer open until the new block arrives,
which then shows up as a new question.

### Own answers

When none of the options of a single or multiple choice fits, the human answers that question with `<n> other "…"`
and writes what they want instead (#1200). The text is required and replaces every option: an own answer never
carries option keys, and it is not allowed for yes/no or free-text questions. It can be combined with answers to the
other questions (`1 other "Only test it internally first" 2 yes`).

An own answer is a real answer, not an explanation request: it answers the question and, like any other answer, the
block. The agent treats the text as a binding instruction in place of the options and does not ask the question
again unless the text itself leaves a real decision open.

### Notes

Every answer a person gives through the app may carry a note: the free text of an answer comment (a question or an
approval, also when a whole group of approvals is answered at once) and the note of a finished task (see
"Instructions"). Before it is posted the app

- trims it and normalises line ends to `\n`;
- writes every `<!--` as `&lt;!--`, so a note can never open a Gitoodo marker (an answer, a question block, the
  automation marker) or hide text; it renders the same;
- closes a code fence the note leaves open, so the fence cannot swallow the rest of the comment;
- caps it at 4000 characters, marking a cut with `…`.

An empty note is left out. Readers take the free text as written; they never interpret it as an answer line.

Files attached to an answer (#2196) are uploaded to the forge first and linked at the end of the note part, one per
line: `![name](link)` for an image, `[name](link)` for any other file. Without a note the links form the note part on
their own. They are not part of the answer line; readers take them as part of the note.

## Gitoodo comments

The orchestrator may write with the user's own account (no separate worker account), so the login alone cannot tell a
worker's question or a status note from the human's reply. Every comment that Gitoodo, its dispatcher, its classifier
or a worker posts therefore carries a machine marker on a line of its own:

- a question block (`<!-- gitoodo:questions v2 … -->`), a lease (`<!-- gitoodo:lease v1`) or an intake marker
  (`<!-- gitoodo:intake-rejected -->`, `<!-- gitoodo:intake-milestone-created -->`), or else
- the automation marker as the last line: `<!-- gitoodo:auto -->`.

A comment with any of these markers is written by Gitoodo, whatever account posted it. The answer marker
(`<!-- gitoodo:answer v2 …`), the forward marker (`<!-- gitoodo:forwarded v2 …`) and the instruction marker
(`<!-- gitoodo:instruction v2 -->`, see "Instructions") belong to a human acting through the app; a comment with any of
them is the human's, even when it also carries a question block (a forward). A comment
without any marker is written by a person.

A note on the internal issue about a reply to an external reporter carries `<!-- gitoodo:reply -->` before the
automation marker; the decision that no reply is needed carries `<!-- gitoodo:reply none -->` (#2066). Either one ends
the reminder to reply in "Asked of me"; both are only read together with `<!-- gitoodo:auto -->`.

For comments written before the automation marker existed, readers also treat these unmarked status notes as Gitoodo's:
a comment that starts with `gitoodo: `, one that starts with `Gitoodo could not bring this branch up to date with`, and
`Milestone <name> is closed; removed from it (backlog).`

Writers other than Gitoodo (an agent asking through `gitoodo ask` or the skill) post question blocks, which are marked
already; they add `<!-- gitoodo:auto -->` to any other comment they post in the issue on Gitoodo's behalf.

### A block the human can decide from alone

The card is all the human should need (#949). Writers therefore give every block a context of one to three lines
that says what the situation is, what is at stake and why the writer cannot decide it; every numbered item is a real
question ending in `?` (`？` and `؟` count too); every option says its consequence after the dash; every choice has a
recommendation. A block asks only what a person alone can decide; an open "what is missing" or "which information"
question is never asked, and a free-text question names exactly the value it needs (#1566). A fault of Gitoodo's own
machines (a test desktop or its session that does not answer, a worker computer that cannot be reached) is never asked
at all, not even as a yes/no question whether access works again: Gitoodo checks and repairs it, holds the issue and
guides the person in its app; the worker hands the issue back with `gitoodo worker needs --desktop NAME` instead. The grammar keeps
these optional so that blocks written by hand stay valid; `gitoodo ask` enforces them for workers and names every
miss. Text the writer puts in the same comment around the block is shown on the card as its explanation.

## Detecting an answered question

Only blocks and answers posted by trusted people count (the worker account, the repo's human, trusted authors,
people with write access or organisation membership; `docs/security.md`). A block or answer marker in
a comment of anyone else is ignored and never shown to a worker as a question or answer.

A block is answered when the last comment after the question that is not a Gitoodo comment (see "Gitoodo comments")
was written by the asked human, the login in the header (`@<login>`). Gitoodo comments after the answer (a lease when
a worker starts, a status note) are skipped and never reopen the question. The content of that comment does not
matter otherwise; an answer comment of the app, a plain answer or a free remark all close the question, a status note
of Gitoodo posted under the same login does not. A comment of the asked human that carries an answer marker with the
block's `id` answers it for good: a later comment of anyone else does not reopen it. A block without a header login is answered by a comment that contains an answer
marker with the block's `id` and a valid answer line, or by a plain human reply (see "Plain answers") that fits the
block. Only comments after the question count; the app and agents compare by position in the issue (body first, then
the comments in order). A plain reply answers the latest card that was asked before it, never an older one. A block
whose `id` appears in a later forward marker (see "Forwarding") is answered for good. Without any of these the question
is open.

The app answers a block once (#1873). Right before it posts an answer comment it reads the issue's comments again and
posts nothing when a comment of the same account already carries an answer marker with the block's `id` (posted from
another computer or the browser); the client that answered second is told "already answered" instead. A marker in
anyone else's comment does not stop it, and when the comments cannot be read nothing is posted.

## Forwarding

The asked human can hand a question on to another trusted person. From the asked human's account, the app posts one
comment that holds, per forwarded block:

1. a forward marker on its own line, outside code fences, naming the old block:
   `<!-- gitoodo:forwarded v2 id="<old id>" -->`
2. a new block of the same kind with a new `id` (the old one plus `-f1`, `-f2`, … until it is unused in the issue,
   at most 64 characters), the header `@<new login>`, and the same context, deadline, questions, options and
   recommendations.

The comment starts with one visible line that names the forwarding person, for example `Forwarded by @alice`. Markup
in that line is removed, so it can never open or close a block.

```text
Forwarded by @alice
<!-- gitoodo:forwarded v2 id="db-choice" -->
<!-- gitoodo:questions v2 db-choice-f1 worker -->
@bob **Bob**

### 1. Which database?
...
<!-- /gitoodo:questions -->
```

The old block is answered by the forward itself: the comment is by the asked human, and the marker keeps it answered
after the new person replies. The new block is open until `@<new login>` comments, like any other block. The app also
assigns the issue to the new person and removes the forwarding person from the assignees.

Rules of the app (not of the format): only blocks of kind `worker` whose header names the forwarding person can be
forwarded; the new person must be trusted (a configured login, write access to the repo, or membership in the owning
organisation); nobody receives a forward while they hold 10 or more open blocks in that repo. In a public repository
the forwarded question is as public as the original. The forward dialog suggests only people: never the forwarding
person's own accounts, the worker accounts the orchestrator writes or wrote as on that forge, or forge system accounts
(the deleted-user placeholder `Ghost`/`ghost`, the actions bot `forgejo-actions`/`gitea-actions`, GitHub apps
`…[bot]` and users of type `Bot`, GitLab bot and access-token users).

The forge is the only source of truth: there is no `answered` label and no state outside the issue.

## Instructions

A task (see "Invalid and partial blocks") ends with "Erledigt" or "Zurück an den Orchestrator". Both post one comment
from the person's account: a fixed first line in the language on the forge and, if the person wrote one, the note (see
"Notes") below a bold label that names them. On a hand-back the note is the person's instruction to the orchestrator
and its workers, and it sits between two markers, each on a line of its own:

```text instruction
Zurück an den Orchestrator.

**Anweisung von @silvio:**

<!-- gitoodo:instruction v2 -->
Prüft das selbst, z. B. per Browserautomatisierung und den APIs.
<!-- /gitoodo:instruction -->
```

- The instruction is the text between the first opening marker outside code fences and the next closing marker,
  trimmed. A comment without a complete, non-empty pair carries no instruction. The note cannot contain either marker,
  as every `<!--` in it is escaped.
- Only an instruction of a trusted person counts (see "Detecting an answered question"); the newest one wins.
- It overrides the issue body and its checklist where they differ, also for steps they leave to a human: the worker
  does them itself with the means the instruction names (browser automation, the forge API, other APIs and tools) and
  asks with a question block only when it is truly blocked. Gitoodo gives it to the next worker first, ahead of the
  issue body (`gitoodo worker context` reports it as `human_instruction`).
- The note of "Erledigt" is a plain remark under its label, without markers.

## Tolerant reading

The exact format above is what agents write (the skill never changes). The app additionally reads what humans and
less careful agents produce, in four tiers. Each block carries an `origin`: `strict` (exact block), `tolerant`
(marked block with slips), `unmarked` (found in running text); the card shows a subtle hint for the last two.
Everything else is plain text (tier four). Answers are always written in the strict form.

Fenced code (``` or ~~~) is never read, in any tier, and neither are quoted lines (starting with `>`).

### Marked blocks with slips

If the exact grammar fails, a block with a valid opening marker (`v2`, valid `id`, valid `kind`) and its closing marker is read
again with these rules; the first block of an id wins in both tiers.

- Question lines: `1.`, `1)`, `**1.**`, `### 1.` (one to six `#`) or `Frage 1:` (also `Frage 1.`, `**Frage 1:**`; the
  colon only after `Frage`), one to three digits, numbered 1, 2, 3, … in order; up to 5 questions. A line with another
  number is an ordinary line of the question above it. The list starts at the first line numbered 1. The text after
  the number must not be empty; the prefix is not part of the question text.
- Before the list: an optional first line `@<login> …` (the addressee is the text after `Frage an`, else a leading
  bold name, else the login), `Deadline:` or `Frist:` lines (any case, bulleted or bold; the first valid date counts) and context lines (the first 3 are kept,
  further ones are dropped).
- Kind hints at the end of the question text, in any case: `(yes/no)`, `(ja/nein)`, `(sí/no)`, `(j/n)` for yes/no,
  `(multiple)`, `(mehrfach)`, `(Mehrfachauswahl)` for multiple choice, `(text)`, `(Freitext)` for free text. Without a hint the kind
  follows from the content: two or more options give a single choice (multiple choice if the recommendation names
  several keys), a lone yes/no recommendation a yes/no question, no options and no recommendation a free-text question.
- Options: `a)`, `a.`, `(a)`, `A)`, `A.` or `**a)**`, optionally after a list bullet (`-`, `*`, `+`) and indented or
  not; keys in order from `a`; 2 to 4 options, else the block is not read. An indented line right after an option
  continues that option (joined with a space); a blank line, an option or a recommendation line ends it.
- Option separator between label and consequence: an en dash, an em dash or a hyphen with whitespace on both sides,
  or a colon followed by whitespace; the first one counts.
- Recommendation keywords in any case, colon optional, optionally bulleted or bold: `Recommendation`,
  `Recommended`, `Empfehlung`, `Empfohlen`, `Vorschlag`. The value is read up to the first separator (so a reason may follow,
  `Empfehlung: c – because …`). Values: keys (`b`, `ab`, `a, b`), keys with a number (`1c`, `1b)`; the number must be
  that of the question) or in parentheses (`c)`), and any yes/no word of the table above or `j`/`n` for yes/no (stored as `yes`/`no`). The first usable one
  counts. A recommendation that names a key without an option, repeats a key, or is given to a text question or a
  question with options but a yes/no or text hint, makes the block unreadable, as do a single option and an option
  out of order.
- Any other line inside a question is ignored.

### Unmarked questions

Outside markers a numbered list is read as a card when all of these hold:

- it starts at a question line numbered 1 (any form above) and continues over question lines, options,
  recommendation lines, blank lines and indented lines wrapping an option; the first other line ends it; numbering
  must run 1, 2, 3, … and have at most 5 questions;
- every question text ends with `?` after the kind hint and the `Frage n:` prefix are removed;
- at least one question is clearly a question: it has a kind suffix, two or more options, or a yes/no
  recommendation. A list of bare `1. …?` lines is not a card.

Unmarked cards have no addressee, context or deadline. Their `id` is derived from the content, so it stays the same
on every poll: `u-` plus the 16 hex digits of the FNV-1a 64-bit hash (offset `0xcbf29ce484222325`, prime
`0x100000001b3`) over the UTF-8 bytes of the question texts, each lowercased with whitespace collapsed to single
spaces, joined by `\n`. The text of a broken or unsupported marked block is never read as an unmarked card.

### Plain answers

A human answers with an ordinary comment, e.g. `1c`, `1 yes, 2 b`, `1 ja` or `3 "Berlin"`:

- The comment must not contain an answer marker. The first line that is not blank and not quoted (`>`), after
  removing fenced code, is the answer line; the rest is free text.
- The line consists only of entries separated by whitespace, `,` or `;`. An entry is a number (one to three
  digits), optionally followed by `:` and/or whitespace, and then keys (`c`, `ac`), a yes/no word in any
  supported language (any case), a quoted JSON string, an explain word with an optional quoted note after whitespace,
  or an other word followed by whitespace and a quoted JSON string. It ends at whitespace, `,`, `;`, `.` or the end of the line.
- Each number occurs once, and every entry must fit its question in the block: the question exists, the kind
  matches, the keys exist and are unique (a single choice may name several), a text is not empty, an own answer
  (`other`) belongs to a choice question.
- Anything else is an ordinary comment and does not answer.

A comment in the exact answer format is read by the strict rules only.

## Invalid and partial blocks

A marked block is plain text, and shows no card, when neither the exact grammar nor the tolerant reading accepts it:

- the version is not `2` (this includes every `v1` block), the `id` or the `kind` is missing or malformed, or the
  closing marker is missing;
- there is no question, or more than 5 (more than 4 in the exact grammar), or no `1.` question to start the list;
- a choice question has fewer than 2 or more than 4 options, or the keys are not `a`, `b`, … in order;
- a `yes/no` or `text` question has options, or a `text` question has a recommendation;
- a recommendation names an unknown option or repeats a key.

The exact grammar is stricter: it also rejects stray lines, a numbering gap, more than 4 questions, more than 3 context
lines, a second `Deadline:` or `Recommendation:` line and several recommended keys for a single choice; such a block is read
tolerantly instead if the rules above allow it.

There is no partial rendering: a block is either a valid card or plain text. Other valid blocks in the same body are
unaffected.

A waiting issue with no valid open block is not a question but a **task** for the human ("Aufgabe"): a hands-on step
only a person can do, described in the body. Its `- [ ]` / `- [x]` task list (outside code fences and HTML comments) is
the acceptance checklist; ticking an item in the app rewrites only that box in the issue body. "Erledigt" removes
`needs-human` and comments, "Zurück an den Orchestrator" also sets `ready`; both may carry the person's note, on a
hand-back as the instruction to the worker (see "Instructions"). Decisions always belong in a block with
options; see `docs/counters.md` for how tasks are counted.

## Examples

Single choice with a deadline:

```text example
<!-- gitoodo:questions v2 id="db-choice" kind="worker" -->
@silvio **Silvio** (answer e.g. `1b` or `2 yes`)
The sync job needs a store for seen notification ids.
Deadline: 2026-11-20
1. Which store should hold the seen ids?
   a) SQLite – one more dependency, but queryable
   b) JSON file – simple, enough for a few thousand ids
   Recommendation: b
<!-- /gitoodo:questions -->
```

Yes/no and single choice together:

```text example
<!-- gitoodo:questions v2 id="release-1" kind="worker" -->
@silvio **Silvio** (answer e.g. `1b` or `2 yes`)
Release 0.2.0 is ready on dev.
1. Release now? (yes/no)
   Recommendation: yes
2. Which channel?
   a) Staging only – safe
   b) Staging and production – needs your approval
   c) Hold back
   Recommendation: a
<!-- /gitoodo:questions -->
```

Multiple choice and free text:

```text example
<!-- gitoodo:questions v2 id="platforms" kind="worker" -->
@maik **Maik**
1. Which platforms should the first beta support? (multiple)
   a) macOS
   b) Windows
   c) Linux – not planned
   Recommendation: a, b
2. What should the beta be called? (text)
<!-- /gitoodo:questions -->
```

A marked block with slips (tolerant): addressee without bold, `1)` and `A.` with bullets, bold recommendation,
upper-case kind suffix.

```text example
<!-- gitoodo:questions v2 id="naming" kind="worker" -->
@silvio Frage an Silvio
Which name do we ship?
Deadline: 2026-11-30
1) Name for the app?
   - A. Gitoodo – short
   - B. Git-to-do
   **Recommendation:** a
2. Ship it? (YES/NO)
<!-- /gitoodo:questions -->
```

Questions without markers in the form people actually write them (from an issue), with an option wrapped over two
lines:

```text example
Offen ist nur Akzeptanzpunkt 3: Nachweis in der echten App.

1. Wie soll der Nachweis erbracht werden?
   a) Ich teste selbst in der echten App
   b) Ich lasse es per Skript pruefen
   c) Der Punkt wird gestrichen
   Recommendation: c – Code ist gegated und getestet.
```

Other forms of numbering, options and recommendations (unmarked): bold number, parenthesised options, `Empfohlen`
with a question number.

```text example
**1.** Welche DB?
(a) SQLite
(b) JSON
**Empfohlen:** 1b)
```

```text example
Frage 1: Welche DB?
**a)** SQLite
**b)** JSON
Vorschlag: b)
```

```text example
### 1. Welche DB?
- a) SQLite
- b) JSON
Recommendation: b
```

Yes/no hints `(j/n)` and `(yes/no)`:

```text example
1. Release jetzt? (j/n)
Recommendation: yes
```

```text example
1. Release now? (yes/no)
Recommended: yes
```

Multiple choice and free text hints:

```text example
1. Welche Plattformen? (Mehrfachauswahl)
a) Mac
b) Win
Empfehlung: ab
```

```text example
1. Name? (Freitext)
```

Mixed forms, bulleted upper-case options, em dash and colon separators, a wrapped option and a `Frage n:` question:

```text example
1) Wohin soll der Build gehen?
* A) Staging — nur intern
* B) Produktion: braucht
    deine Freigabe und ein
    Zeitfenster
* C) Nirgends
Empfehlung: 1c
Frage 2: Auch Windows bauen? (Ja/Nein)
```

Questions without markers, as a person or an agent without the skill would write them (unmarked):

```text example
Before I continue I need two decisions from you.

1. Which database should hold the cache?
   a) SQLite – queryable
   b) JSON file – simple
   Recommendation: b
2. Should the old endpoint stay? (yes/no)
   Recommendation: no

Thanks!
```

An unmarked free-text question with a kind suffix:

```text example
Quick check:
1) Wie soll das Release heißen? (text)
```

The matching answer comments:

```text answer
<!-- gitoodo:answer v2 id="release-1" -->
1 yes 2a
```

```text answer
<!-- gitoodo:answer v2 id="platforms" -->
1ab 2 "Gitoodo Beta"

Windows build only after the macOS one is stable.
```

An answer that sends question 2 back for a better explanation, with a note:

```text answer
<!-- gitoodo:answer v2 id="release-1" -->
1 yes 2 explain "What is the difference between staging and production?"
```

An answer where none of the options of question 2 fits, with the person's own text:

```text answer
<!-- gitoodo:answer v2 id="release-1" -->
1 yes 2 other "Only the internal test channel, production after the audit"
```

Invalid blocks, which are rendered as plain text. Missing closing marker:

```text invalid
<!-- gitoodo:questions v2 id="broken-1" kind="worker" -->
@silvio **Silvio**
1. Is anything closing this block?
   a) No
   b) Yes
```

A single-choice question with one option and a recommendation for an unknown key:

```text invalid
<!-- gitoodo:questions v2 id="broken-2" kind="worker" -->
1. Only one option?
   a) Yes
   Recommendation: c
<!-- /gitoodo:questions -->
```

An unsupported version:

```text invalid
<!-- gitoodo:questions v3 id="future" kind="worker" -->
1. From the future? (yes/no)
<!-- /gitoodo:questions -->
```

A heading list is not a question list:

```text invalid
### 1. Setup
Install the package.
### 2. Usage
Run it.
```

Bare numbered questions without any option, hint or recommendation:

```text invalid
Open points:
1. Who owns the release?
2. When is the freeze?
```

Plain numbered list without questions:

```text invalid
Steps to reproduce:
1. Open the app
2. Click the tray icon
3. Nothing happens
```

Quoted question list (quotes are never read):

```text invalid
> 1. Which store?
>    a) SQLite
>    b) JSON file
```

Question list inside fenced code (here `~~~`, so it can sit inside this fence):

```text invalid
The format looks like this:

~~~
1. Which store?
   a) SQLite
   b) JSON file
~~~
```

Prose that merely contains option letters:

```text invalid
Options a) keep it, b) drop it or c) wait - which one do you prefer?
```

Plain replies and what they mean for the block with the same id are listed in
`tests/question-replies.expected.json`; both parsers are checked against it.
