# Prompt library (#1820)

Texts you give coding agents again and again (a review request, "plan first", "test first") are
saved once and inserted wherever text goes to an agent. The library belongs to this computer, not
to a repository; it lives in the app's state folder as `prompts.json` (`crates/core/src/store/prompts.rs`,
`schema_version` 1, written atomically).

## Where it is

| Place                                 | What "Prompts" does                                                                                                             |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| Session terminal (header)             | Pastes the prompt into the agent's input as one bracketed paste. It is never sent: the user reads it and presses Enter.         |
| Orchestrator chat (beside the hint)   | Puts the prompt at the caret in the input field, on lines of its own; the picker offers to keep the typed text as a new prompt. |
| New task (beside "Description")       | Puts the prompt as a block into the description.                                                                                |
| Settings → AI agents → Prompt library | Lists, searches, adds, edits, copies, deletes, imports and exports. The picker's "Manage library" opens it.                     |

The button is hidden on ended sessions and on plain shells (#1645), which have no agent. The
picker lists recently used prompts first; the search folds case and accents, every word must
match, and `#tag` matches tags only. Arrow keys choose, Enter inserts, Esc clears the search and
then closes. An empty library offers five examples with English instructions and titles and tags in the app's language.

## Import

"Import …" opens the system's file dialog in Rust (`prompt_import_pick`); paths never reach the
web view. Several files can be picked at once (at most 200, each at most 4 MiB, UTF-8 with or
without BOM). A preview lists what was found, how many prompts the library holds already (same
text, whitespace ignored; they stay out) and which files gave nothing and why. Nothing is added
before "Add".

| File                                          | Read as                                                                                                                                           |
| --------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `.json`                                       | A list of prompts or strings, an object with such a list (`prompts`, `items`, `snippets`, `templates`, …), a name → text map; folders become tags |
| `.csv`, `.tsv`                                | One row per prompt; a header names the columns (`title`/`name`, `prompt`/`text`/`content`, `tags`), else title and text in that order             |
| `.md`, `.markdown`, `.txt`, `.prompt`, `.mdc` | One prompt per file, title from front matter or the file name (the command files of coding agents, e.g. `.claude/commands/*.md`)                  |
| Markdown exported by Gitoodo                  | Its `##` sections, each one prompt with its tags                                                                                                  |
| `.toml`                                       | A command file (title from `title`/`name`, else the file name) or a list of prompts                                                               |

## Export

"Export …" asks for the format and, while a search narrows the list, whether all prompts or only
the shown ones go out, then opens the save dialog in Rust (`prompt_export_save`).

- JSON (`{"format": "gitoodo-prompts", "version": 1, "prompts": [...]}`): backup and moving to
  another computer.
- Markdown: readable and fit for a repository; each prompt is a `##` section with a fenced block,
  and Gitoodo reads it back as it wrote it.
- CSV (`title,prompt,tags`): spreadsheets and other prompt tools.

All three formats read back without loss (`crates/core/src/prompts/export.rs`, round-trip test).

## Limits

At most 2000 prompts, 120 characters per title, 50 000 per text, 12 tags. Logs name counts only,
never a prompt's text or a file's path.

## Language of AI instructions (#2220)

Gitoodo defines every built-in AI instruction in English, including headings, context wrappers,
retry messages and example prompts. UI labels can be translated. The requested answer language
is a separate setting: the clarification prompt still asks for the app language, detected issue
language or custom language in an English sentence. User text, issue bodies, comments, files,
stored prompts and custom automation/primer templates remain user data in their original language;
changing the UI language must not rewrite them. Previously saved examples are user-owned library
entries and are not silently replaced.

Frontend definitions live in `src/core/builtinPrompts.ts`, outside the translation catalogue.
`src/i18n/aiPrompt.ts` only holds language names and detection word lists. New built-in prompts
must follow this separation. Do not pass translated UI labels to an agent as instructions.

### Audit inventory

The audit traced prompt construction and sending in the frontend, Rust core, CLI, Tauri adapters
and bundled agent guidance. Searches covered prompt/system/instruction builders, agent launch and
send calls, translation lookups, embedded text files and non-English literals. Human-facing
messages and quoted user/forge data were reviewed separately from built-in instructions.

| Surface                                                                    | Definition / assembly                                                                                         | Result                                                                                                                                         |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Clarify with AI: question card, free question, human task                  | `src/question/aiPrompt.ts`, `src/core/builtinPrompts.ts`                                                      | Removed six-language instruction templates; English wrappers and instructions, independent answer language                                     |
| Library examples                                                           | `src/views/prompts/examples.ts`, `src/core/builtinPrompts.ts`                                                 | Five English bodies; translated titles/tags                                                                                                    |
| Automation daily preset                                                    | `src/views/settings/automations.ts`, `src/core/builtinPrompts.ts`                                             | English body independent of app language                                                                                                       |
| Chat starters and slash-command expansions                                 | `src/views/dashboard/ChatView.tsx`, `triggers.ts`                                                             | Waiting starter moved out of translations; other expansions already English                                                                    |
| Worker briefs and their fragments                                          | `crates/core/src/orchestration/brief.rs`, `inputs/mod.rs`, `failed_checks.rs`, `review_feedback.rs`           | English; forge-language rule fills `{name}` from the resolved forge/app locale (`<language>` placeholder in `rule_texts()`, #2419)             |
| Worker startup, idle reminders, resume and transport fallbacks             | `crates/cli/src/dispatcher*.rs`, `satellite.rs`, `crates/core/src/agent/{worker,resume,command_line}.rs`      | Already English                                                                                                                                |
| Orchestrator and answer chat, scoped context, tool descriptions            | `crates/core/src/orchestrator_chat/{session,scope}.rs`, `agent/{session,context}.rs`, `crates/cli/src/mcp.rs` | Already English; replies in the app language (#2313); localized forge messages remain contextual data                                          |
| Own coding-session primer                                                  | `crates/core/src/agent_session/primer.rs`                                                                     | English; `{language}` names the app language to reply in (#2313); custom templates retained                                                    |
| Triage and invalid-answer retry                                            | `crates/core/src/triage/prompt.rs`                                                                            | Already English; requested free-text output language filled via `{LANGUAGE}` from the forge/app locale                                         |
| Pull request review                                                        | `crates/core/src/pr_review/prompt.rs`                                                                         | English; finding language filled from the repository's forge/app locale                                                                        |
| Task title, bug report sorting, idea interview                             | `crates/core/src/{task_title,bug_report,idea_interview}.rs`                                                   | Already English, including file/history wrappers and schemas; output follows the input text's language                                         |
| Reporter and inquiry reply drafting                                        | `crates/core/src/reply/{prompt,inquiry}.rs`                                                                   | Already English; output follows the reporter's or inquiry's language, quoted drafts remain data                                                |
| Stalled worker, resolver, release session                                  | `crates/core/src/{stall_solve,resolver}.rs`, `orchestration/release_run/session.rs`                           | Already English; reply language filled from the app language                                                                                   |
| Memory and repository context optimization, automation event context       | `crates/core/src/memory/optimize.rs`, `repo_context/plan.rs`, `automations/events.rs`                         | English; context optimization reasons follow `language` from the repository's forge/app locale (#2419)                                         |
| Bundled skill and repository agent guidance                                | `skill/gitoodo-questions/SKILL.md`, `skill/agents-section.md`                                                 | Already English                                                                                                                                |
| Library import/export, custom automation prompts, historical queue presets | `crates/core/src/prompts/`, `automations/{prompt,queue_jobs}.rs`, `old_queue_prompts.txt`                     | User content is preserved; historical translated queue strings are recognition data for disabling obsolete jobs, not active prompt definitions |

Regression checks exercise clarification output and example insertion in every supported app
language, the automation preset and waiting starter, and absence of their old translation keys.
They also retain coverage for answer-language detection, secret redaction and untrusted-data
fences. The original clarification test failed in all five non-English UI languages before the fix.
