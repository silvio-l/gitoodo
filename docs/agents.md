# Coding agents (#442)

Gitoodo does not ship an AI model. Every AI step runs on a coding agent you install and log in to
yourself. Settings → Coding agents picks the agent and the model for each role.

## Supported agents

Gitoodo supports Claude Code, Codex, Antigravity, Gemini CLI, OpenCode, Pi and a configurable ACP agent.

A Google AI Pro or Ultra subscription runs on Antigravity (`agy`): since 2026-06-18 Gemini CLI no
longer serves sign-ins of individual subscriptions, only an API key, which Gitoodo never asks for.
Gemini CLI stays for those who sign in with their own API key.

| Agent       | Install                                                        | Chats (orchestrator chat, answer drafts) | Workers (dispatcher) | Login                              |
| ----------- | -------------------------------------------------------------- | ---------------------------------------- | -------------------- | ---------------------------------- |
| Claude Code | `npm install -g @anthropic-ai/claude-code`                     | `claude`                                 | `claude`             | run `claude`, sign in              |
| Codex       | `npm install -g @openai/codex`                                 | `codex app-server`                       | `codex`              | run `codex login`                  |
| Antigravity | `curl -fsSL https://antigravity.google/cli/install.sh \| bash` | `agy acp`                                | `agy`                | run `agy`, sign in                 |
| Gemini CLI  | `npm install -g @google/gemini-cli`                            | `gemini --acp`                           | ACP terminal         | run `gemini`, sign in              |
| OpenCode    | `npm install -g @opencode/cli`                                 | `opencode acp`                           | ACP terminal         | configure the provider in OpenCode |
| Pi          | `npm install -g @earendil-works/pi-coding-agent`               | `pi --mode rpc` for text chats           | Pi terminal UI       | configure the provider in Pi       |
| ACP agent   | install an ACP-compatible program                              | configured command                       | configured command   | managed by the program             |

Open a running worker’s terminal to see its output and send input. Pi, Claude Code,
Codex and Antigravity display their own terminal interfaces. For Gemini CLI, OpenCode
and configured ACP agents, Gitoodo streams text and tool calls. Press Enter to queue
a follow-up in the same session. To interrupt its current answer, enter `/interrupt`.
The worker finishes after the current answer and any queued follow-ups.

For a local model, configure the provider in OpenCode or Pi, then enter the model identifier
in Gitoodo. In the dispatcher settings you can also supply a program and arguments for an ACP
agent. Guarded ACP workers require a separate command that enforces the administrator’s sandbox.
OpenCode and Pi workers run in unrestricted repositories.

The settings check each step against the program that
step starts, and the install commands name only the agents' own packages.

Chat protocols for Claude Code, Codex, Antigravity and Gemini CLI (#934):

- Claude Code: its stream-json mode.
- Codex: its app server (`codex app-server`, JSON-RPC over stdin/stdout: `thread/start`,
  `turn/start`, streamed `item/agentMessage/delta`, `turn/interrupt`). Approval requests are
  declined; the gitoodo MCP server is handed over per thread and is the only one whose tool calls
  run. No separate adapter is needed (#963). The contract tests are in
  `crates/core/tests/agent_codex_app.rs` (handshake, streamed turn, MCP tool call, cancel, crash,
  stop, refused approval, an old Codex without the app server).
- Antigravity: ACP (`agy acp`). The model is set per session with `session/set_model` after
  `session/new` (the CLI's default is `gemini-4-neon-high`); a model the CLI refuses leaves its
  default and is logged as a warning.
- Gemini CLI: ACP (`--acp`; before Gemini CLI 0.33.0 `--experimental-acp`, see "What the
  installed agent can do" below). The contract tests in `crates/core/tests/agent_acp.rs` run every chat
  contract (handshake, streamed turn, only the gitoodo MCP tools allowed, cancel, crash, stop)
  against a fake agent that speaks that dialect (#342).

## What the installed agent can do

An agent's options change between its versions, and a start with an option the installed
version does not know fails before it begins. So the machine that starts an agent (this computer
or a worker machine) asks the agent itself first (`agent::capability`): its `--help` for the
options and its `--version` where the help could not be read, each read once per program file
(path, size and modification time, so an update is read again at its next start, without a
restart) and given 5 seconds at most.

- Gemini CLI starts with `--acp` where its help lists it, or with an unreadable help from version
  0.33.0 on (the first version that has it); an older or unknown version keeps
  `--experimental-acp`, which every version with the agent mode still takes. This holds for
  workers, chats and the sign-in check.
- Options Gitoodo adds that the installed agent does not list are left out instead of failing
  the start: Codex's `--enable` and `--dangerously-bypass-hook-trust`, Antigravity's `--add-dir`.
  An unreadable help (an odd wrapper, a stub that prints no options) leaves every option in, and
  the version thresholds of the hooks decide as before.
- Hooks only newer versions know follow the version read the same way (Codex's version hooks,
  Claude Code's dialog hooks, Antigravity's `SessionStart`).

## No API key

Gitoodo never asks for, stores or passes an API key. The agent runs under its own login (your
subscription). The child process starts from an empty environment plus an allowlist (`PATH`,
`HOME`, locale, proxy and config-dir variables); anything that looks like a key, token, secret or
password never reaches it. Forge tokens stay in the system keychain and never reach the agent.

## API-key budget (#1713)

An agent can be signed in with an API key in its own login instead of a subscription; then every
token costs money. Settings → AI assist → "Billing and budget" shows per agent what its login
files say (Claude Code's `.claude.json`: a Claude plan in `oauthAccount` is a subscription, a
`primaryApiKey` without one an API key; Codex' `auth.json`: `auth_mode`; Gemini CLI's
`settings.json`: `security.auth.selectedType`, `gemini-api-key` and `vertex-ai` billed per token,
`oauth-personal` not). Only the kind of login is read, never a key. What cannot be told reads "not
detected", and the person can set "Subscription" or "API key" there. An agent on an API key gets a
budget in US dollars per calendar month (empty: none). The calendar month, not the week, because
the providers bill and cap API spend per month.

What the workers used: at the end of every run on this computer, and every ten minutes for runs
still going, the dispatcher reads the tokens from the agent's own session log in the run's
worktree (`crates/core/src/agent_spend/logs.rs`) and keeps them per run and model in
`agent-spend.json` of its state folder (70 days, at most 5000 runs), before the cleanup may remove
those logs:

| Agent       | Read from                                                                                                                                | Kept                                                                                                                        |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| Claude Code | `~/.claude/projects/<worktree>/*.jsonl`, each message once                                                                               | input, output, cache read, cache write (5 min and 1 h apart), model; its status line's session cost (`cost.total_cost_usd`) |
| Codex       | `~/.codex/sessions/**/rollout-*.jsonl` whose `cwd` is the worktree                                                                       | the growth of `total_token_usage` per model: input without cached, cached, cache write, output with reasoning               |
| Gemini CLI  | `~/.gemini/tmp/<project hash>/chats/session-*`                                                                                           | per message: input without cached (tool tokens added), cached, output with thoughts                                         |
| Antigravity | `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript_full.jsonl` of the conversations whose workspace is the worktree | per planner step: model, input without cached, cached, output                                                               |

Antigravity signs in with a Google account only, so its runs always count as subscription.

Each model's tokens are kept per prompt size band (above 100K, 200K, 272K tokens), because some
prices change with the prompt size. The app prices them with a fixed price list in
`src/core/priceList.ts` (version `2026-11-23`: Anthropic, OpenAI and Google's pricing pages, read on
that day; the source of each block is in the file). Nothing is fetched. Claude Code's own cost
wins over the estimate; everything else is shown as an estimate ("≈ … estimated"). A model not in
the list, or a prompt size whose price the list does not have, gives "price unknown" and no
projection, never a guess. The overview projects the month's cost to its end against the budget
like a usage window (`docs/metrics.md`).

Stop at the budget (#2373): under the budget field, "Stop at the budget" (off by default, shown
only for an agent billed by API key) makes the budget a hard limit. Once the month's API-key runs
of that agent cost the budget, the dispatcher starts nothing new with it: no worker, no review, no
triage. Runs already going end normally, and the other agents carry on. The work area names the
reason ("monthly budget used up"), and "Questions for me" shows a card per stopped agent with the
spend, the budget and the day the stop ends, and two actions: "Raise the budget" opens Settings →
AI assist at that agent's budget field, "Continue this month" lets the agent run on until the month
ends (kept as `resumed_at` in its billing settings). On the first day of the next month the stop
ends by itself. The dispatcher checks the stops at most once a minute
(`crates/core/src/agent_spend/budget.rs`, with the price list shared with the app in `prices.json`
next to it) and logs a change as `dispatch.budget_holds`. Only priced cost counts: a model without
a price never stops an agent on a guess. Without the switch Gitoodo never stops workers at a
budget.

Workers on other machines (#1859): the satellite reads its runs' tokens there with the same
readers (and Claude Code's status-line cost, which the worker's hook hands to the satellite) at
every run end and every ten minutes for runs still going, and hands each reading to the main host
with its next `report` (`docs/orchestrator/satellites.md`). The main host keeps them in the same
`agent-spend.json`, each run with the machine's name and the billing the login there was read as,
so a run reported twice still counts once. Billing is per machine and agent: the satellite reports
what each agent's login files say there, read the same way as here. A run counts towards the
agent's budget when the login on its machine is an API key; when that login tells nothing, the
billing here applies (the setting, else what is detected here), which also covers a worker using
this computer's transferred sign-in. Settings shows "On <machine>: API key" under an agent whose
login there differs from here, and the budget field as soon as one machine bills by key. A
satellite of an older build reports no spend: Settings and the overview say "Spend of <machine>
not reported", and updating Gitoodo there fixes it. A stop at the budget holds on every worker
machine whose login for that agent is on an API key (or tells nothing and this computer's billing
is an API key), with the spend of all machines together; a machine signed in with a subscription
keeps starting that agent.

Not covered: the app's own chats and triage.

## The coding agents page (#2206)

Settings → Coding agents is the one place for the agents. It reads from top to bottom:

- **Your agents**: one compact card per agent installed here (signed in or not yet), or picked
  for a role though it went missing, so its fix stays in view. Each card shows the name, the
  sign-in and its billing (subscription or API key, as on the AI page's billing), the status
  (ready with its version, not signed in, not installed, "limit reached until …", Gemini CLI's
  ended subscription sign-in), the usage in the 5-hour and the weekly window (orchestrator mode,
  from the dispatcher's status), its roles, and per worker machine whether the agent is ready
  there, ready with this computer's sign-in, receiving it now (the sign-in transfer), signed out,
  not installed, switched off for that machine or not checked yet. An agent that cannot run says
  why, with the command that fixes it and a button that copies it. The cards come by use: those
  with a role first, ready before signed out, then the usual order of the agents.
- **Add more agents** (collapsed): every agent not installed, with one sentence on what it is
  for, the install command and the sign-in command, each with a copy button. Gitoodo does not
  install agents by itself yet; the page says so and asks to run the command and check again.
- **Google's agents share one card.** Antigravity is the way of a Google subscription. Gemini
  CLI shows only as its variant "with API key (pay per use)" under the same card, while it is
  installed or has a role. A Gemini CLI still signed in with a Google account says that Google
  no longer serves this sign-in; while a role or a worker share still uses it, "Switch to
  Antigravity" moves every role, fallback and worker share of Gemini CLI to Antigravity.
- **Roles**: which agent runs which role with which model.
  - **Workers** follow the worker pool: the person's own agents (and any with a share) side by
    side, each with its share of new workers, its model and its state, see
    `docs/orchestrator/dispatcher.md`. Their fallback is the pool's redistribution: an agent
    that cannot run hands its starts to the others. Triage follows the workers.
  - **Orchestrator chat** and **Answer drafts** pick one agent each, plus a **fallback order**
    (`ai.fallbacks.chat`, `ai.fallbacks.drafting` in the settings file). When the role's agent
    is not installed, not signed in or at its usage limit (locked or a window full, by the
    dispatcher's status), the app takes the next agent of the order that is ready; agents at
    their limit are tried last. A stand-in runs its recommended model; the log has
    `chat.fallback`. The orchestrator chat takes only agents that call Gitoodo's tools. Without
    a fallback (the default) the role waits for its agent, as before.
  - **Titles** of new tasks follow the orchestrator chat's agent and its fallback order.
- **Advanced** (collapsed): the program path per agent (only needed when an agent is not found
  by itself), and the ACP agent's command, its own arguments and the sandbox (`acp_guarded`).

Settings → AI assist keeps the consent, the chat summary, billing and budget, triage and the
session primer, and links to this page. Settings → Dispatcher keeps the dispatcher's own
settings and links here for the worker agents.

- Each list shows every supported agent with its state: ready, not installed or not
  logged in. For one that cannot run, it shows the reason and the command that fixes it.
  The step does not start until the agent is ready; the dispatcher skips new workers with the
  reason in the log instead of failing them.
- Detection looks at `PATH`, the login shell's `PATH` (read once) and the usual install folders
  (`~/.local/bin`, npm's global folders, Homebrew, `%APPDATA%\npm` on Windows), runs only `--version` and checks that
  the agent's login file exists (`~/.gemini/oauth_creds.json`, `~/.codex/auth.json`); its content
  is never read. Claude Code has no cheap check, the first prompt shows a missing login.
  Antigravity keeps its login in the system keyring; it counts as signed in when `agy models`
  lists models (no model call, checked at most once a minute), and that list is its model list.
  A Gemini CLI whose settings choose the Google sign-in (`oauth-personal`) counts as not signed in:
  "Google no longer serves this subscription sign-in in Gemini CLI → use Antigravity".
- The check and the start share one resolver: the settings, the orchestrator chat, the answer drafts
  and the task-title agent all start the absolute path the settings show (or the program set under
  Settings → Coding agents → Advanced), with that program's folder and the search folders on the child's `PATH`.
  An app started from Finder or the Dock (a minimal `PATH`) therefore starts the same agent the
  settings call ready. A failed start names the agent and the path it tried; the log has the cause.
- A change applies from the step's next start (next chat turn, next worker).

## Models

The model choice offers the models of the picked agent:

- Claude Code: Opus, Sonnet, Haiku. These are aliases: the CLI always runs the newest model of
  the family (`claude --help`: "an alias for the latest model"), so the list needs no update when
  a new model comes out. The CLI has no command that lists models.
- Gemini CLI: Pro, Flash, Flash-lite, aliases of the same kind.
- Antigravity: the models `agy models` lists (Gemini, Claude and GPT models of the Google
  subscription), with Gitoodo's built-in list until the CLI answered.
- Codex: the models its installed CLI lists (`codex app-server`, `model/list`, every page, hidden
  entries left out), in the CLI's order and with its display names, in every step. A long list
  shows as a drop-down instead of buttons.

Where the Codex list comes from (`crates/core/src/agent/catalog.rs`):

- Gitoodo asks the local CLI when the settings show the agents and when a Codex worker or chat
  starts. No network call of its own: the CLI answers from its sign-in.
- The answer is kept in the app's cache folder (`agent-models/codex.json`) with the CLI version
  and the time of the read. It is asked again after a day or when the CLI version changes; a
  failed read is not retried for ten minutes.
- If the CLI cannot be asked, the last list stays in use; without one, Gitoodo's built-in list
  (`CODEX_MODELS` in `crates/core/src/agent/model.rs`).
- The settings name the source under each picker, for example "List from Codex 0.169.0, read
  today 14:50", "Gitoodo's list until Codex gives its own" or, for Claude Code and Gemini CLI,
  that every name runs the newest model of its family.

Every step always runs a concrete model; there is no "default" choice whose model is unknown.
Each step has a recommended model, marked in the picker and preselected:

| Step                | Claude Code | Codex (built-in) | Antigravity               | Gemini CLI |
| ------------------- | ----------- | ---------------- | ------------------------- | ---------- |
| Orchestrator chat   | Opus        | `gpt-6.2-astra`  | `gemini-4-neon-medium`    | Pro        |
| Answer drafting     | Sonnet      | `gpt-6-luna`     | `gemini-3.8-flash-medium` | Flash      |
| Orchestrator worker | Opus        | `gpt-6.2-astra`  | `gemini-4-neon-medium`    | Pro        |

The Codex recommendation follows new models by rule, without an app update. Codex ids read
`gpt-<version>-<family>`; the built-in recommendation fixes the family (astra for chat and
workers, luna for drafting and triage), and the recommended model is the highest version of that
family in the list read from the CLI (`gpt-6.10-astra` before `gpt-6.9-astra`). If the list has
no model of the family any more, the recommendation follows the `upgrade` the CLI names for the
old model, else the model the CLI marks as its default.

A step without a choice of its own (stored empty) always runs the current recommendation; picking
the recommended model stores no choice, so the step keeps following. A model picked on purpose
stays. If Codex no longer lists it, the step runs the recommended model and the settings say so
under the picker. Changing a step's agent switches it to that agent's recommendation. Settings
from before this change that stored `default`, or the Codex recommendation of the time
(`gpt-6-astra`, `gpt-6-luna`), load once as no choice (`ai.models_follow`). A stored model the
picked agent does not offer (or a hand-edited value) falls back to the recommended one, and the
chat names the model that runs instead.

### Default thinking effort (#2431)

To avoid spending tokens on `high` reasoning by default, Gitoodo starts sessions at **medium**
thinking/reasoning effort wherever the agent provides a session-only switch (nothing is written to
the user's own CLI configuration):

- Antigravity: the recommended model for workers and chats is `gemini-4-neon-medium` (answer drafts
  and triage use `gemini-3.8-flash-medium`); sessions started without a model id also pass
  `--effort medium`. Picking another `-low`/`-medium`/`-high`/`-xhigh` model in Settings overrides
  it.
- Claude Code: `--effort medium` on workers, chats, reviews, triage and own sessions (omitted for
  Haiku models so legacy Haiku 4.5 never rejects it; Haiku 5.5 already defaults to medium).
- Codex: `-c model_reasoning_effort="medium"` on workers, app-server chats, reviews, triage and own
  sessions.
- Pi: `--thinking medium` on workers, RPC chats and own sessions (Pi clamps it to `off` for
  non-reasoning models).
- Gemini CLI, OpenCode and the generic ACP agent keep their own defaults: Gemini CLI has no
  per-session CLI flag for thinking budget, OpenCode's `--variant` depends on each configured
  provider/model, and the ACP agent uses the command line the user set.

### Automatic context compaction

Gitoodo lets the agent summarize older turns as the selected model approaches its context
limit. A summary itself costs tokens and can lose exact build errors or file details. In the
[Codex worker measurements](token-efficiency.md#codex-workers-1554), only one of 40 sessions
reached compaction. A fixed token ceiling across small local models and large hosted models
would change when summaries are paid for.

- Claude Code and Codex use their native automatic compaction. Gitoodo leaves the window and
  the Codex `model_auto_compact_token_limit` to the agent and model configuration.
- Gemini CLI uses its configured `model.compressionThreshold`. Antigravity creates context
  checkpoints at its model's threshold.
- Pi uses its compaction settings in print, interactive and RPC mode. Its defaults reserve
  16,384 tokens and keep about 20,000 recent tokens. A local model can specify its own
  `compaction.modelOverrides` entry in Pi.
- OpenCode workers and ACP chats set `compaction.auto` to true and `background` to false in
  their inline configuration. This avoids paying for a speculative summary when a task ends
  before reaching the threshold. A task that reaches it waits for the summary. OpenCode
  determines the buffer and retained history from its configuration. [OpenCode compaction](https://opencode.ai/docs/compaction/)
- A custom ACP agent manages its own history. The configured program determines its
  compaction settings.

## Sub-agents

A worker is one agent session. Unless a repository allows sub-agents (Settings → Repositories →
repo options, "Workers may use sub-agents", off by default), Gitoodo switches the agent's
sub-agents off for that session: Claude Code's sub-agent tool, Codex's multi-agent features and
Gemini CLI's sub-agent tool (a policy file that denies it, #1555). Another agent program a worker
starts from its shell is ended. Details in `docs/security.md`.

## What a worker loads

Workers start lean so that each turn sends only what the issue needs: no MCP servers, plugins,
skills, slash commands, memory or extra tools of your own, but the repository's instructions
(`CLAUDE.md`, `AGENTS.md`), Gitoodo's hooks, the permission mode, the login and the model. A
repository whose workers need an MCP server names it in its settings → Workers → "MCP servers for
workers" (the name from your agent's configuration). Gemini CLI workers start without extensions and
without your MCP servers in the same way (#1555). Your own sessions
and automations keep your full setup. Details in `docs/orchestrator/dispatcher.md`.

Your own sessions (new session, "Solve with an agent") start with the same permission, sandbox and
folder-trust settings as the repository's workers, for every agent: by default without permission
prompts and without sandbox, with the agent's own checks when the repository's workers run with
permission checks. They keep your model choice and get no worker hooks, brief or tool limits
(`docs/agent-session.md`).

## Start confirmations and sign-in

A worker cannot answer a dialog, so Gitoodo starts every agent past the confirmations it would
otherwise show once per machine or folder, as a setting of that start only (nothing is written to
the user's settings):

- Claude Code: the folder is trusted through the hooks setup, and a session without permission
  checks gets `--settings '{"skipDangerousModePermissionPrompt":true}'`, which skips the
  "Bypass Permissions mode" warning. It is merged into the worker's one `--settings` (Claude Code
  uses only the last one). A session with permission checks does not need it. A session in a
  PowerShell terminal on Windows leaves the pair out (the quoting of JSON there is not reliable),
  so it shows the warning once.
- Codex: the folder is marked trusted and the update offer and full-access notices are switched
  off by `-c` options of that start.
- Gemini CLI: workers use the ACP terminal; sessions start with `--yolo`. Should it
  ask for folder trust or a sign-in anyway, the safety net below catches it.
- OpenCode: unattended workers and own sessions pass `--auto`. OpenCode still enforces explicit
  deny rules, including the worker's sub-agent restriction.
- Pi: tools run without approval prompts. Unattended workers and own sessions pass `--approve`
  to trust project resources for the process.
- Custom ACP: the worker client grants permission requests. A guarded worker requires the
  separately configured guarded command. Chat permissions follow the tools offered to the chat.
- Antigravity: workers run its terminal UI with the brief as first message (`-i`). Session
  settings (`--settings`, never saved) trust the worktree, every `--add-dir` folder and the hook
  folder (`trustedWorkspaces`), so the folder-trust question never shows, and set the permission
  mode for the session. Unattended workers run with
  `--dangerously-skip-permissions --mode accept-edits` and session settings
  `agentMode: "accept-edits"`, `toolPermission: "always-proceed"`, `enableTerminalSandbox: false`,
  `allowNonWorkspaceAccess: true`, and `artifactReviewPolicy: "always-proceed"` (leaving `auto` mode
  and its terminal sandbox off, and preventing pauses on non-workspace files or artifact reviews);
  guarded ones run with `--mode auto --sandbox --add-dir <clone git dir>` and session settings
  `toolPermission: "proceed-in-sandbox"`, `allowNonWorkspaceAccess: false`, and
  `artifactReviewPolicy: "always-proceed"`. The hooks
  (`Stop`, `PreInvocation`, `PreToolUse`, `PostToolUse` →
  `gitoodo hook stop|activity|tool-start|tool-end`, and from Antigravity 1.5.5 on, by the starting
  machine's `agy --version`, `SessionStart` → `session-start`) lie in `.agents/hooks.json` of a
  folder in the host's state folder (`antigravity-hooks`, or `antigravity-hooks-session` for the
  set with `SessionStart`, so two installed versions on one host never rewrite each other's file),
  given as an extra workspace folder; nothing is written into the worktree or the user's
  Antigravity setup.

Before every start of an agent with first-run screens, on every machine (this computer, worker
machines, own sessions), Gitoodo adds the answers that are still missing (#2251,
`agent::first_run`); a choice the person made stays, and so does the rest of each file:

- Claude Code: `hasCompletedOnboarding: true` and, where no theme was chosen, `theme: "dark"` in
  `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`), created when missing, so the theme
  choice and the welcome steps never show and the folder trust above has its file.
- Antigravity: `consumerOnboardingComplete` and `onboardingComplete` in
  `~/.gemini/antigravity-cli/cache/onboarding.json`, so the welcome and colour-scheme steps never
  show.
- Codex gets its answers as start options (above); Gemini CLI, OpenCode and configured ACP workers use the protocol.
  Pi trusts the worktree for the current worker session with `--approve`.

Whether an agent is signed in is read from the agent itself, without printing or storing a token:
Claude Code from `claude auth status` (only an explicit `"loggedIn": false` counts as signed out),
Codex from its app server's `account/read` (no account where Codex needs a sign-in; this also
catches a login whose refresh token no longer works, where `codex login status` still says
"Logged in"), Gemini CLI from the CLI itself: its ACP mode is started without input and with
`NO_BROWSER=true`, and a sign-in screen ("Please visit the following URL to authorize the
application", "Enter the authorization code", "Manual authorization is required", "Please set an
Auth method") means signed out or expired; it makes no model call and ends within 15 seconds.
Checked against Gemini CLI 0.70.0 (#1408): with the Google sign-in chosen
(`security.auth.selectedType: "oauth-personal"`), a missing login file and one whose refresh
token Google refuses (revoked, or expired for good) both show the code flow; an access token that
merely ran out is renewed by Gemini CLI itself. Without a chosen method its agent mode ends at
once without checking; such a machine counts as signed in only while its login file exists. The
dispatcher checks this on this computer and each worker machine checks it for itself in its usage
report, and again before a worker starts (at most once a minute per agent). A machine whose agent is signed
out gets no worker of that agent: the issue waits for another machine or agent ("Asked of me"
names the machine and the sign-in command), and Settings → Worker and test machines shows at the agent of
that machine "Sign in again on this machine … Run `codex login` there."

As a safety net, a worker whose terminal shows a known start confirmation (folder trust,
permission mode, a first-run screen such as the theme or colour-scheme choice) or sign-in screen and
that sent no hook event for 20 seconds is stopped. The machine pauses for that agent with the
reason (for a sign-in: "Codex is not signed in on this machine … Sign in there with
`codex login`."), and the issue goes back into the queue for another machine or agent instead of
counting as stalled. This holds for workers on this computer and on worker machines alike.

## Remote machines

A worker that the dispatcher sends to another machine runs on that machine with the same agent
choice as here (the Workers step, or the rotation of the worker pool). Install the agents there;
Claude Code, Codex, Antigravity and Gemini CLI use this computer's sign-in where they are not signed in on that
machine (#1259: for Claude Code and Codex this computer owns every renewal, the machine never
renews; Gemini CLI's and Antigravity's copies carry their refresh token and renew themselves there, #1408; see
`docs/orchestrator/satellites.md`, "This computer's sign-ins on worker machines"), and follow the
account this computer is signed in with, also after a switch here (#1274: a machine on another
account gets this computer's sign-in; workers paused at the old account's limit go on with the
new one; nothing is set up per account: Claude Code's live access token goes on by itself). The "Add remote machine"
assistant lists every supported agent with its state there; all ready agents are on, and each can
be switched off for that machine (`agents_off`, see `docs/orchestrator/satellites.md`); the
machine list shows the same switches and checks the agents again on its own. A machine
whose agent is missing, signed out or switched off gets no worker of that agent; the sign-in is
checked again with every usage round, not only when the machine was added (see "Start
confirmations and sign-in").

## Data the agents keep

Each agent keeps sessions, transcripts and per-folder state in its own home folder. Gitoodo
removes what its runs left there once their worktree is gone, and never the user's own sessions;
which files per agent and how ownership is proven is in
[repo hygiene](orchestrator/hygiene.md#agent-data-971). Settings → Storage shows per agent what
Gitoodo's runs still hold and what was cleaned last; `gitoodo clean --dry-run` lists it.

## Store build

The Mac App Store build cannot start other programs; the agent pickers show that instead.

## Agent icons

Wherever a worker or run is shown (session tiles and the session opened large, the sidebar's work
lines, the running workers on "In progress" and the overview, the limits in the status bar), a
16 px icon names its coding agent; the agent's name stays as the accessible name and in the
tooltip, which also names the model the workers run on (the Workers step's model, read from the
settings). A worker whose agent the dispatcher does not name (an older dispatcher, an own worker
program) shows a neutral terminal glyph, "Other worker program".

The icon is the agent's own mark: the Claude starburst for Claude Code, the Codex mark for Codex
and the Gemini sparkle for Gemini CLI. Antigravity shows a glyph of Gitoodo's own (an arch over a
line), not Google's mark. The marks are bundled as SVG paths (`src/ui/AgentLogo.tsx`)
and never loaded from the network, so every build, system and the browser demo shows the same
icon, whether or not the agent maker's desktop app is installed. Claude's mark is in its brand
orange (`--color-agent-claude`: the deeper `#c15f3c` in light, `#d97757` in dark), Gemini's in
its brand blue with its colour washes, both at least 3:1 against the light and dark surfaces
(`src/ui/contrast.test.ts`); the Codex mark is monochrome in the text colour. In forced colours all
three take the system's text colour.

Source and licence of each mark are in `src/ui/AgentLogo.NOTICE.txt`: Claude from Simple Icons
(CC0 1.0), Codex and Gemini from Lobe Icons (MIT). The names and marks of Claude Code, Codex and
Gemini CLI are trademarks of their owners and are used only to name the tool a worker runs; no
endorsement is implied. The component is `src/ui/AgentIcon.tsx`; a new agent kind does not
compile without a mark.
