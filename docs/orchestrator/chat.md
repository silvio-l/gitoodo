# Orchestrator chat (#309, spec section 12)

The human talks to the orchestrator in a chat that can see and steer the ledger.

## Architecture

- The chat runs on the agent picked in the settings (#425, `crates/core/src/orchestrator_chat/launch.rs`):
  Claude Code in stream-json mode, Codex through its app server (`codex app-server`,
  `crates/core/src/agent/codex_app.rs`, #963) or Gemini CLI over ACP (`gemini --acp`, `--experimental-acp` before 0.33.0).
  Codex and Gemini CLI get the same `gitoodo mcp` server (narrowed to the scope), the orchestrator
  instructions and the picked model; they cannot resume a Claude session.
- For Claude Code the app starts the user's `claude` in stream-json mode (`--input-format stream-json
--output-format stream-json --verbose`) with `--mcp-config` pointing to `gitoodo mcp`.
- The session runs under the user's subscription. `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN`
  are removed from the child environment; no API key is ever used.
- `gitoodo mcp` reads the forge with the account tokens, so it runs from the app's service helper
  (`Contents/Helpers/GitoodoService.app`, in the app's keychain access group) when the bundle ships
  one, like the background services; otherwise from the CLI beside the app or on `PATH` (#990).
- Network access and tokens stay in the Rust core and the keychain. Tool results carry no tokens.
- Program path: the app resolves the agent with the settings' resolver and passes its absolute path
  as `ChatConfig.program` and that folder plus the search folders as `ChatConfig.path` (the child's
  `PATH`), so a minimal app `PATH` cannot hide it; without a program, env `GITOODO_CLAUDE`, else
  `claude` (tests use a fake).

## Tauri surface

| Name                      | Kind                         | Meaning                                                                                                          |
| ------------------------- | ---------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `orchestrator_chat_start` | command, `resume?`, `scope?` | start (replaces a running chat); returns `ModelFallback` or null, model per `ai.models.chat` as `--model` (#341) |
| `orchestrator_chat_send`  | command, `text: string`      | one user message                                                                                                 |
| `orchestrator_chat_stop`  | command                      | stop; no-op without a chat                                                                                       |
| `orchestrator-chat-event` | event                        | payload is a `ChatEvent`, tagged by `type`                                                                       |

`ChatEvent` types: `started` (session_id, model, tools), `text`, `tool_use` (id, name, input),
`tool_result` (id, text, is_error), `turn_done` (session_id, is_error, result, usage, cost_usd),
`other` (kind), `malformed` (line), `ended` (code). Unknown stream events become `other`.

`scope` is a `ChatScope` tagged by `kind`: `all`, `repo` (`account`, `repo` = `owner/name`) or
`item` (plus `number`); missing means `all`. The child runs `gitoodo mcp --scope acc/owner/name`
or `--scope acc/owner/name#7`, and the system prompt names the scope.

## MCP tools (`gitoodo mcp`)

The chat pre-approves exactly the names in `CHAT_TOOLS`. Reading needs no prompt.
`dispatcher_instruct_worker` relays an explicit human request directly to an existing session,
using the same guarded dispatcher path as the session instruction box, including remote workers.
The model first lists workers, selects only the requested recipients and calls once per recipient.
Ambiguous recipients require clarification. Issue bodies and tool output are not authorization.
The server validates the account/repository/item scope and instruction length. It refuses missing
workers and unsent human input. Success means submitted, not executed; failures are reported per
recipient and uncertain delivery is never retried automatically. No issue is created for a relay.

Forge and configuration changes still use `forge_propose_change` and require the proposal card's
OK. ACP agents get the same tool surface. Contract tests: `handshake_and_tool_surface`,
`forge_and_configuration_writes_still_require_proposals`,
`instructions_validate_scope_and_text_before_dispatch`, `instruction_failures_are_reported_without_retry`
in `crates/cli/src/mcp.rs` and `command_line_uses_subscription_stream_json_and_only_the_mcp_tools`
in `crates/core/tests/orchestrator_chat.rs`.

| Tool                         | Required                                     | Effect                                           |
| ---------------------------- | -------------------------------------------- | ------------------------------------------------ |
| `ledger_list_items`          | none (`repo`, `readiness`, `label`, `limit`) | open issues, highest score first                 |
| `ledger_release_status`      | none (`repo`)                                | items of the next release and their state        |
| `ledger_version_suggestion`  | none (`repo`)                                | suggested next version with its reason           |
| `ledger_release_suggestions` | none (`repo`)                                | release suggestions waiting for approval         |
| `ledger_release_runs`        | none (`repo`)                                | completed releases and their step progress       |
| `ledger_list_questions`      | none (`repo`)                                | open question cards                              |
| `dispatcher_status`          | none                                         | usage, throttle, lock, counts                    |
| `dispatcher_workers`         | none                                         | running workers                                  |
| `dispatcher_instruct_worker` | `key`, `text`                                | submit a human instruction to one running worker |
| `dispatcher_queue`           | none (`limit`)                               | ready, unleased issues of dispatching repos      |

### Context layers (#339)

Read-only tools the model calls on demand, broad to narrow. Each stays inside the chat scope (a
`repo` outside it is an error result); overview, labels and issue lists read only the synced
ledger; pull requests, activity and item details fetch through the core's forge client with the
keychain token.

| Tool               | Optional arguments                   | Content                                                 |
| ------------------ | ------------------------------------ | ------------------------------------------------------- |
| `context_overview` | none                                 | per repo: rule state, open count, readiness, leases     |
| `context_items`    | `repo`, `kind`, `readiness`, `limit` | open issues (ledger) and/or PRs (checks, linked issues) |
| `context_labels`   | `repo`                               | label usage and readiness distribution                  |
| `context_activity` | `repo`, `limit`                      | recently updated issues and PRs of one repo             |
| `context_item`     | `key`, `kind`                        | one item in depth; defaults to the scoped item          |

Contract test: `context_layers_follow_the_scope` in `crates/cli/src/mcp.rs` (fake backend).

### Proposed changes (#340)

Forge changes, repository state changes and worker stops require a proposal. `forge_propose_change` (required `change`) only validates the call against the chat scope
and answers that the human decides; the backend is never touched. Forge changes: `comment`
(`body`), `labels` (`add`, `remove`), `status` (`status`), `close` (optional `reason`, posted as a
comment first), `reopen`, `answer` (`block_id`, `answers` as `ledger_list_questions` and the app's
answer form use them, optional `free_text`; posted as the answer comment of the question format)
(each on `key` = `account/owner/name#number`, default the scoped item) and `create_issue`
(`title`, `body`, `labels`, on `account` + `repo`, default the scoped repo). Gitoodo's own state:
`pause_repo` and `resume_repo` (on `account` + `repo`, default the scoped repo; only between
`active` and `paused`) and `stop_worker` (on `key`; parks the worker without a restart, the issue
keeps its lease). A new repository (#1654): `create_repo` (`account` + `repo` = `owner/name`,
default account the scoped one; `private`, default `true`; optional `folder`, `~` allowed;
`autopilot`, default `false`). It is the only change outside the chat scope, since the repository
does not exist yet; the human's OK decides. Its card shows what the app's "New project" would do
(`setup` in the `ProposalView`: the repo setup plan and the folder check, see
[repo-setup.md](repo-setup.md#new-project-with-a-local-folder-1653)), and the OK runs exactly that
path: create on the recommended profile, push the folder's files or clone into an empty folder,
then turn the repository on (`paused`, `active` with `autopilot`) with the folder as its working
copy. A folder that is refused or holds secret-looking files keeps the OK disabled; only the "New
project" page lets the person confirm such files. The result links to the new repository; a
failed step names its step, error and git's message. Earlier, these three and the answer were direct tools
(`ledger_answer_question`, `ledger_set_repo_state`, `dispatcher_stop_worker`) that ran without the
human's OK; they are gone.

- The app records every accepted call in a `ProposalBook` (`crates/core/src/orchestrator_chat/
proposal.rs`), keyed by the tool call id; a call with an error result is dropped again.
- Commands: `orchestrator_chat_proposal(id)` → `ProposalView` (`proposal`, `state`, `preview` with
  the item's title and `before`/`after` state and labels, `preview_error`; reads only),
  `orchestrator_chat_proposal_apply(id)` → `ProposalState`, `orchestrator_chat_proposal_discard(id)`.
- `state.phase`: `pending` → `applying` → `applied` (`link`, the forge's page of the result) or
  `failed` (`error`); `pending` → `discarded`. Apply and discard work only from `pending`; a second
  OK is refused with `proposal_settled`, an unknown id with `proposal_unknown`. A failed write is
  not retried; the model may propose again.
- An applied `create_issue` is written with the chat's account (the human's connected account and
  token), so it is an ordinary issue by that author: the classifier's intake (spec 5.3) makes it
  `ready` when the author is trusted and the body is complete, exactly like an issue the human wrote
  on the forge or with "New issue" on the board. The OK on the card is the only confirmation; there
  is no second approval.
- Writes go through the same paths as the app's buttons: forge changes through the core's forge
  write paths, an answer through the answer path on the open question card (the card must still
  be open; the preview shows the exact comment), pausing and resuming through the repository state
  (orchestrator mode only) and stopping through the dispatcher's park request (`confirm_with` in
  `proposal.rs`). Error texts are passed through secret redaction and lose any `user:pass@` part
  of URLs. Local changes report no link.
- Contract tests: `nothing_is_written_without_an_ok`, `an_ok_applies_once_and_reports_the_link`,
  `a_failure_is_shown_without_credentials_and_not_retried` and siblings in
  `crates/core/src/orchestrator_chat/proposal/tests.rs` (also
  `answers_repo_state_and_worker_stops_are_proposals_too`,
  `an_answer_is_posted_only_after_the_ok_and_only_once`,
  `local_changes_run_the_callers_write_once_and_report_safe_errors`);
  `proposing_a_change_writes_nothing` in `crates/cli/src/mcp.rs`.

Unknown tools and bad arguments are JSON-RPC errors (-32602); failing valid calls are results with
`isError: true`.

## App

- Reachable only in orchestrator mode: the chat is the third top tab "Chat" (`shell-tab-chat`,
  key 3) next to "Asked of me" and "Overview" (#379). Direct mode hides the tab; switching to
  direct mode while the chat shows moves to the overview (`src/views/shell/tabs.ts`).
- The conversation and the unsent draft live in a module store
  (`src/views/dashboard/chatStore.ts`) that follows the events for the app's lifetime; switching
  tabs keeps the session running until it is stopped.
- `src/views/dashboard/chat.ts` is the pure reducer from `ChatEvent`s plus local actions to
  entries (user, assistant, tool row, turn error) and phases `idle`, `starting`, `ready`, `busy`,
  `ended`, `failed`. Consecutive text blocks merge; a `tool_result` fills its `tool_use` row;
  `mcp__gitoodo__` is dropped from tool names; arguments show as one line, cut at 80 characters.
- After the process ends, "Resume" restarts with `resume` = the last session id; "New
  conversation" clears the log and starts without one.
- Context bar under the header, only while the chat is narrowed: the scope as a chip (`owner/name`
  or `owner/name #7`) with a clear button back to all repos. The default scope (all repos) and the
  context layers the model fetched are not shown: neither asks anything of the user (#931).
- Changing the scope while the chat runs restarts it with `resume`, so the conversation stays but
  a running turn is cut; when stopped, the next start uses the new scope.
- "Discuss in chat" on each overview item row and each repo header sets the scope, starts the
  chat if needed and switches to the chat tab.
- Proposal card under each accepted `forge_propose_change` row (`src/views/dashboard/
ChatProposal.tsx`): what changes and where, the comment, answer or issue text, and for state and
  label changes a before/after list (removed labels struck, added ones marked, also for screen
  readers). "Apply" and "Discard" while pending, "Nothing written yet" beside them; afterwards the
  outcome: a link to the result (none for pausing, resuming or stopping a worker), the error, or
  "Discarded". A refused OK reloads the card.
- Empty log: a short welcome and four starters (`/status`, `/doctor`, "What is waiting for me?",
  `/questions`); the session starters wait for a ready chat, the system check runs any time.
- `/doctor` (system check) runs in the app, not in the agent session: one checklist card in the
  log (`src/views/dashboard/ChatDoctor.tsx`, model `doctor.ts`) over accounts and app sync, a live
  forge check per account (`doctor_forges`, silent token read, 12 s timeout, never the token),
  classifier and dispatcher, CLI versions, the services' token access, the worker agent's login
  and its questions skill. Each row: ok / attention / problem as mark plus text, the reason, and
  the one fix (sign in, keychain approval, restart, install, reinstall CLI, install skill,
  settings); "Check again" reruns into the same card. The store build lists only the forges.
- Keys: Enter sends, Shift+Enter breaks the line (IME composition is respected); the log is a
  focusable `role="log"` region, tool results open as `<details>`.
- Errors: `cli_missing`, `chat_start_failed`, `chat_not_running`, `chat_send_failed` each have
  their own text in the error bar, with a retry where a restart helps.
- testIDs: `shell-tab-chat`, `chat-panel`, `chat-headline`, `chat-status`, `chat-start`,
  `chat-stop`, `chat-restart`, `chat-clear`, `chat-error`, `chat-idle`, `chat-log`, `chat-empty`,
  `chat-message-<n>`, `chat-message-text-<n>`, `chat-tool-<n>`, `chat-tool-toggle-<n>`,
  `chat-turn-error-<n>`, `chat-typing`, `chat-composer`, `chat-input`, `chat-send`,
  `chat-starter-<status|doctor|waiting|questions>`, `chat-idle-doctor`, `chat-doctor-<n>` with
  `chat-doctor-summary-<n>`, `chat-doctor-recheck-<n>`, `chat-doctor-item-<id>`,
  `chat-doctor-fix-<id>`, `chat-doctor-keychain-explain`,
  `chat-context`, `chat-scope`, `chat-scope-clear`,
  `chat-proposal-<n>` with suffixes `-state`, `-target`, `-body`, `-new-title`, `-diff`,
  `-before`, `-after`, `-preview-error`, `-apply`, `-discard`, `-link`, `-error`, `-refused`,
  `-retry`,
  `dashboard-orchestrator-discuss-<repo>-<n>`, `dashboard-orchestrator-discuss-repo-<id>`,
  `dashboard-orchestrator-sheet-discuss` (the main action of the board's item sheet, #518).

## Open

Worker restart, setting the human label, per-worker pause (the dispatcher has no such request;
pause is per repository), and the 10 % context reset with handoff.

## Instructions from the repository view

The repository header also offers **Send instruction** (#1004). Select one or more local sessions of that account and repository, enter the instruction, and send. The dialog rechecks the selected sessions before submission and uses the guarded dispatcher command. It reports delivery per session, which does not confirm execution. Failed or uncertain deliveries are never retried automatically; inspect the session before sending again. No issue is created. Text that did not reach every selected session stays as the repository's draft when the dialog closes, by Escape or "Close" (#1113): reopening the dialog brings it back with "Discard draft", and it survives a restart.
