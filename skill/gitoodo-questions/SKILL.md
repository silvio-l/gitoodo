---
name: gitoodo-questions
description: Ask a human a question through a forge issue (Forgejo, Gitea, GitHub, GitLab) in the machine-readable Gitoodo format, and read the answer back. Use whenever you are blocked on a human decision, need an approval, or want to offer options and a recommendation instead of guessing.
---

# Asking a human via Gitoodo

Gitoodo is an issue- and pull-request-based orchestrator for coding agents. It runs agents like you as workers on
forge issues; each repository is a workplace whose autopilot works through its issues. Gitoodo shows the
human every question waiting for them as an answer card under "Asked of me". It only
recognises questions in the exact format below (full specification, version 2:
https://gitoodo.com/spec/questions/v2/).
An issue waiting for the human without such a block is shown as a task, not a question.

## When to ask

Ask when a decision, approval or fact is missing and guessing would be costly. Do not ask what the repo, the issue or
the hook output already tells you. Bundle related questions (at most 4 per block); do not ask the same thing twice.

Whenever you need a decision, ask it as a block with options and your recommendation (`gitoodo ask` always does), never as
prose. Use `needs-human` without a block only for a manual or physical step that only a person can do (e.g. in a
developer portal or on a device): describe the step and add a `- [ ]` acceptance list. Gitoodo shows such an issue as a
task with that checklist, which the human ticks, then marks done or hands back to the orchestrator.

## How to ask

Inside a worker started by the Gitoodo dispatcher, prefer `gitoodo ask`: it reads a JSON spec from stdin, renders the
block below, posts it to the worker's issue (`GITOODO_ISSUE`) and parks the worker until a human answers
(`docs/orchestrator/dispatcher.md`). It addresses the question by the repo's routing rules (issue label to login), else
to the repo's human, else to the person the account's questions go to (the user's setting); leave `to` out, a
guessed login (`human`, the issue's author) is replaced. Every accepted spec is posted for real: check one with
`gitoodo ask --check`, never with a test question. A question sent back with `explain` is asked again in a new block
with a new `id`; an `other` answer to a choice is the human's own decision and is carried out. Pass the spec as one
JSON object on stdin, e.g. with a heredoc (`gitoodo ask <<'JSON'` … `JSON`); `gitoodo ask --help` lists every field with a minimal example. The spec:

```json
{
  "id": "cache-strategy",
  "context": [
    "The issue list takes 9 s to load with 5,000 issues; users wait on every start.",
    "Both caches fix it, but they differ in what survives a restart, which is a product decision."
  ],
  "questions": [
    {
      "text": "Where should the issue list be cached?",
      "options": [
        { "label": "In memory", "consequence": "fast, rebuilt after every restart" },
        { "label": "On disk", "consequence": "survives restarts, about 50 ms slower" }
      ],
      "recommendation": "a"
    },
    {
      "text": "Should I start with the implementation now?",
      "kind": "yesno",
      "recommendation": "yes"
    }
  ]
}
```

The top level holds only `id`, `to`, `name`, `context`, `deadline` and `questions`; `id` (made up when missing),
`to` (login; default: routing, repo human, the user's setting), `name` and `deadline` (`YYYY-MM-DD`) are optional. Each
question is an object in the `questions` list (never a single `question` field) with `text`, `kind`, `options` and
`recommendation`. `kind` is `single` (default), `multiple`, `yesno` or `text`. `gitoodo ask`
refuses a question the human could not decide from the card alone and names what to fix:

- `context` (1 to 3 lines, at least one sentence) says what the situation is, what is at stake and why you cannot
  decide it yourself.
- Every `text` is a real question ending in `?` that names exactly what the human decides, in one sentence of at
  most 200 characters: background goes into `context`, separate decisions into separate questions, alternatives
  into the options of a choice question.
- Every option of a choice question has a `consequence`.

Bad: context `["Two options."]`, question `"Caching"`, options without consequence – the human has to open the issue
to understand it. Good: the example above.

Otherwise write the block by hand, with the same care:

1. Create or reuse an issue in the relevant repo. Add the label `needs-human` (or the name configured in the profile, if any) and assign the human. The legacy name `an:mensch` is no longer recognised.
2. Put one question block into the issue body or a comment (the latest comment of another user is read first, then the
   issue body):

```text example
<!-- gitoodo:questions v2 id="cache-strategy" kind="worker" -->
@silvio **Silvio** (answer e.g. `1b` or `2 yes`)
The list endpoint is slow with 5,000 issues.
Deadline: 2026-11-20
1. How should the list be cached?
   a) In memory – fast, lost on restart
   b) On disk – survives restarts, slightly slower
   Recommendation: a
2. Start with the implementation now? (yes/no)
   Recommendation: yes
<!-- /gitoodo:questions -->
```

Rules:

- The opening marker is `<!-- gitoodo:questions v2 id="<id>" kind="<kind>" -->`; `kind` is `worker` (a worker needs a
  decision), `approval` (a go/no-go) or `clarification` (the request is unclear). The id is unique in the issue (letters, digits,
  `.`, `_`, `-`, up to 64 characters). Close with `<!-- /gitoodo:questions -->`.
- Header line: `@<login> **<Name>**`, optionally followed by the answer hint.
- 1 to 4 questions, numbered `1.` to `4.`. Up to 3 context lines before the first question, optionally
  `Deadline: YYYY-MM-DD`.
- Choice questions have 2 to 4 options `a)` to `d)`, each `a) <option> – <consequence>`. Add `(multiple)` to the
  question for multiple choice.
- Yes/no questions end with `(yes/no)`, free-text questions with `(text)`.
- Always give a `Recommendation:` line (a key, `a, c` for multiple choice, `yes`/`no`), except for free-text questions.
- Never wrap the block in a code fence (fenced blocks are ignored) and never change the layout; a block that breaks the
  rules is shown as plain text.
- Write the block so the human can decide without opening anything else.
- Ask only what a person alone can decide (product, priority or scope, access they control, a trade-off users
  notice); settle technical details yourself and say what you chose. Never ask what is missing or for more
  information; a free-text question names exactly the value it needs (e.g. the staging URL).
- Never ask a person to open an issue you can file yourself. Under Gitoodo, work outside your issue goes into a
  follow-up with `gitoodo worker follow-up`; when a person asks for an issue in another repository, or the work clearly
  belongs there, add `--repo <owner/name>` for a repository your brief lists, instead of asking about it.
- Never ask about faults of Gitoodo's own machines: a test desktop or its session that does not answer, a worker
  computer that cannot be reached, a hanging desktop command. Not whether access works again, not to sign in, unlock or
  restart a computer, not as a block and not as a `needs-human` step. Gitoodo checks and repairs them itself and guides
  the person in its app when only someone at the computer can help. Such a fault is a blocked state: do the work that
  needs no such machine, and when the rest needs a test desktop that does not work (`DESKTOP_DOWN`), hand the issue back
  with `gitoodo worker needs --desktop NAME --reason "why"` and stop; it starts again by itself once that desktop works.
- Never ask whether a shared resource someone else holds is free again (a test machine slot, a device, a service another
  job uses), and do not wait for it in your run. Save partial results, `gitoodo worker push`, then run `gitoodo worker
needs --resource NAME --reason "why" [--minutes N]` and stop; the issue goes on from your branch once the wait is over.
- Never offer an option in which the person types a command in a terminal for a step the tool can do itself (#1644).
  Ordinary delivery checks whether a rebase preserves the forge's changes and can be pushed automatically. When
  Gitoodo requires approval to replace the forge branch, ask with the id `replace-branch` (a later ask
  `replace-branch-2`), question 1 as a yes/no question whether the
  worker may replace the branch (a choice never counts as an approval, #1651); name the forge's head commit id (7 or more
  characters) in question 1, because the approval covers only that state. After an
  approving answer the worker runs `gitoodo worker pr --replace`, which replaces the branch only while the forge still
  has that commit and the worker last fetched it.
- Write the human-read parts (context, questions, options, consequences) in the language your brief names for the forge
  (under Gitoodo, `gitoodo worker context` gives it as `forge_language`); without one, in the issue's language. The
  machine-read parts stay English.

## How to read the answer

The human answers in a comment (the app posts it, or a human types it). Look at the comments after your question for an
answer marker with your block id:

```text answer
<!-- gitoodo:answer v2 id="cache-strategy" -->
1b 2 yes

Please keep the TTL configurable.
```

- Line 2 is the answer line, tokens in question order: `1b` is question 1, option b; `3ac` is multiple choice with a
  and c; `2 yes` / `2 no` is yes/no; `4 "text"` is free text as a double-quoted JSON string. Questions may be missing:
  treat them as unanswered and ask again.
- A single-choice question may come back with several keys (`1bc`): the human combined options. Treat every listed
  option as chosen and carry out all of them together; if they truly exclude each other, ask a short follow-up instead
  of picking one yourself.
- `2 explain` (optionally `2 explain "what is unclear"`) sends question 2 back: the human needs a more detailed
  explanation. Ask exactly the sent-back questions again in a new block with a new id, explain them more thoroughly
  (address the note if there is one) and keep their kind and options. Treat every other answered question of the old
  block as answered and do not ask it again.
- `2 other "own text"` answers choice question 2 with "none of these fits" and the human's own text: none of your
  options is wanted. This is a binding answer, not a request for an explanation: carry out what the text says instead
  of any option, and ask again only if the text itself leaves a real decision open.
- Everything after the blank line is the human's note for you. Read it as part of the answer and follow what it
  asks. Files the human attached (a screenshot, a reference image, a document) are linked at its end;
  `gitoodo worker context` saves them under `attachments`, so open them there.
- Always write the strict block yourself; Gitoodo only tolerates slips in blocks written by others. A comment without
  the marker may still be a plain human answer such as `1c` or `2 yes` (see
  https://gitoodo.com/spec/questions/v2/#plain-answers): Gitoodo counts
  it as an answer to the latest question block above it, so read it as one when it fits your questions.
- The human may answer in any app language (`ja`/`nein`, `sí`, `是`, `1b` …); read the meaning, not the word.
  The question counts as answered when the last comment after it that carries no Gitoodo machine marker is from
  the asked human: a comment with `<!-- gitoodo:auto -->`, a lease or another question block is Gitoodo's, even when
  the orchestrator writes with the human's own account, and neither answers nor reopens the question. An answer marker with your block id from the asked human answers it for good; a later remark by anyone else does not reopen it. When you post any other comment in the issue (a status
  note), end it with `<!-- gitoodo:auto -->` on its own line, so it is never read as the human's reply. Once the block is answered, continue with the chosen options, remove the label `needs-human` (or the name your profile configures) as your project rules
  require, and mention what you decided.
- The asked human may forward your question to someone else: a comment with `<!-- gitoodo:forwarded v2 id="<your id>" -->`
  and a new block (your id plus `-f1`, addressed to the new person) with the same questions. Your block is then not
  answered yet in substance: wait for the answer to the new block and read it like an answer to yours.

## When the human hands an issue back

A task (an issue waiting for the human without a question block) can come back to the orchestrator with
"Back to the orchestrator" (the button label follows the human's language, so do not search for a fixed wording). If the human wrote a note, the comment carries it as their instruction to you, below a
label naming the author (in the human's language, for example `@octocat`) and between the markers `<!-- gitoodo:instruction v2 -->` and
`<!-- /gitoodo:instruction -->` (https://gitoodo.com/spec/questions/v2/#instructions). Gitoodo puts the newest one
first in your brief (`Latest instruction from the human`; `human_instruction` in `gitoodo worker context`).

- Follow the newest instruction of the human. It overrides the issue body and its checklist where they differ.
- When the checklist says a human must do a step but the human handed it back, do the step yourself: use browser
  automation, the forge API or the other APIs and tools you have, as the instruction says. Tick the checklist items
  you verified.
- Operate user interfaces (native apps, the system's own dialogs, browsers) with Agent Desktop first (in a Gitoodo
  worker through `gitoodo desktop`). A browser extension of your coding agent may do browser work when it is connected
  and fits; when it is not connected or fails, use Agent Desktop, which drives the browser too. Never stop or hand a
  step to a person because an extension is missing.
- Ask back with a question block only if you are truly blocked (no access, no tool that can do it, or a decision only
  the human can make), and say exactly what you tried. Never hand the same step back without trying.

## Promises of the repository

A repository may keep promises in `.gitoodo/promises.md` on its base branch (the one pull requests go to): one sentence per promise, a check
command and the paths it covers (https://gitoodo.com/docs/dev/promises/). Your brief lists the ones your issue touches
under `Promises of this repository`. Keep each of them: never change, weaken or remove a promise, its check or its
paths, and never make a check pass by changing what it tests. When the task would break a promise, ask with
`gitoodo ask` and name the promise. `gitoodo worker pr` runs the checks of every promise your branch touches and
refuses to deliver while one fails; `gitoodo worker promises` runs them without delivering.

## Build output

Keep your worktree's build output small: remove regenerable, git-ignored build output you no longer need (build
folders, compiled artefacts, test output), for example after a build and test cycle and before you finish; the next
build creates it again. Never delete sources, anything git tracks, or caches outside your worktree. When it grows large
or the disk runs low, Gitoodo reminds you between turns with the size and the folders.

When you check your work on another computer over ssh (a test machine the repository names), put every checkout,
build and test file there into the scratch folder your brief names (`~/.gitoodo-scratch/<run>`), never into a new
folder elsewhere in that computer's home folder, and remove it when you are done. Gitoodo removes what is left there
after your run ends.

## Releases, milestones and tags

Never create, rename, close or delete milestones, forge releases or git tags, and never move issues into or out of a
milestone, not even when a plan, an issue or a document suggests it. Releases belong to the human, who manages them in
Gitoodo. If the work seems to need one, say so or ask; a question about a release is answered by the human, never
assumed.

## If nothing answers

Do not repeat the question. Continue with the recommended option only if the consequence is reversible and the question
says so; otherwise stay blocked and keep the issue assigned.
