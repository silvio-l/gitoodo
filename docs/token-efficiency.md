# Token efficiency of workers (#1431)

What a Gitoodo worker spends tokens on, what was changed for it, and what was deliberately left as
it is. The worker's start is the place where savings multiply: every issue starts one, and whatever a
session loads or reads early is sent again with every later model call of that session (cheaper as a
cache read, but never free).

## Inventory

| Layer                                    | State                                                                                                                                                   | Where                                                                  |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| Agent start (MCP, skills, plugins, etc.) | Lean since before #1431: start context of a one-line task −32 % for Claude Code, −26 % for Codex (measured, `docs/orchestrator/dispatcher.md`)          | `crates/core/src/agent/lean.rs`                                        |
| Sub-agents                               | Off unless the repository allows them; other agent sessions are ended                                                                                   | `brief::agent_rule`, `worker_sub_agents`                               |
| Model choice                             | The user's setting per step; small issues may use a smaller model (`meta.small`)                                                                        | `docs/agents.md`                                                       |
| Start prompt                             | Rules (workflow, ask, follow-ups, sub-agents, build output, machine, desktops) plus the brief (language, split offer, failed checks, issue, discussion) | `dispatcher::spec_on`, `dispatcher::brief_for`, `orchestration::brief` |
| Issue context                            | Brief: body ≤ 8,000 chars, comments ≤ 1,500 each and 6,000 total, newest first, lease and status notes left out; `gitoodo worker context` on demand     | `orchestration::brief`, `mcp::worker_context`                          |
| Repository instructions                  | `CLAUDE.md` of this repository, about 5.8 kB; read by Claude Code at the start and cached; curated only by pull request (see below)                     | `CLAUDE.md`                                                            |
| Questions                                | One JSON spec on stdin, checked before posting, so a vague question costs no second round with a human                                                  | `gitoodo ask`, `docs/question-format.md`                               |

## Change: one copy of the issue

**Finding.** The worker prompt said "First run `gitoodo worker context` to read the assigned issue".
That instruction dates from before the brief carried the issue (9c9cb04f). Since #565 the start
prompt contains the issue body, the trusted discussion and the newest instruction, so the first call
read the same issue a second time. For issue #1431 the call returned 6,022 bytes of JSON: the body
again (4,011 chars), a lease audit comment (384 chars, which the brief already filters out), the
ledger entry (440 chars) and the language rule the prompt already has (512 chars). In a session
that means about 1,500 tokens more in the context from the second turn on, one extra model round
trip and one extra forge read per worker start. Every later turn reads those tokens again.

At the same time the brief cut the body at 2,000 characters while the context call cut it at
4,000, so a long issue lost its end in the brief, and its last part was lost even with the call.
Issue #1431 itself is longer than both bounds.

**Change.**

- The brief carries the body up to 8,000 characters, the same bound `gitoodo worker context` now
  uses (`brief::BODY_CHARS`). Short issues (most of them) are unchanged; long ones are complete in
  the one copy the worker reads.
- A worker restarted for failed checks finds them in its brief (`failed_checks::brief_section`),
  which was the only remaining reason for the first call.
- The prompt says the brief holds the issue and names `gitoodo worker context` for a fresh read
  during a long run.
- `gitoodo worker context` leaves Gitoodo's own lease and status notes out, as the brief does
  (`brief::automated`), and no longer counts them as comments of people without write access.

**Measurement.** Prompt changes are deterministic, so the numbers below are exact for the given
issue and do not vary between runs. Live A/B runs of whole worker sessions are not possible from
inside a worker (a worker must not start other agent sessions).

| Issue #1431, start of a local worker   | Before                       | After             |
| -------------------------------------- | ---------------------------- | ----------------- |
| Issue body the worker can see          | 4,011 chars (brief: 2,000)   | up to 8,000 chars |
| Tool calls before the work starts      | 1 (`gitoodo worker context`) | 0                 |
| Duplicate issue context in the session | 6,022 bytes (≈ 1,500 tokens) | 0                 |
| Forge reads at the worker's start      | brief + context call         | brief             |

For a short issue (body ≤ 2,000 chars) the prompt is the same size as before and the whole context
call is saved. For a body between 2,000 and 8,000 characters the prompt grows by the part that was
cut before, which the worker used to read through the context call anyway (up to 4,000) or never
saw at all (beyond 4,000).

**Quality.** Nothing is left out: the worker sees the same or more of the issue, failed checks and
the human's instruction as before, and the command stays for fresh reads. Tests:
`dispatcher::tests::the_worker_prompt_reads_the_issue_from_its_brief`,
`failed_checks::tests::the_brief_section_lists_what_failed`,
`mcp::tests::a_worker_context_leaves_out_gitoodos_own_notes`.

## Not changed, and why

- **Shortening the rule texts** (ask, machine, desktop rules): each one answers a failure seen in
  real runs and is pinned by contract tests. Shortening them saves a few hundred tokens of cached
  prompt at the risk of the failures they prevent. Without live A/B runs there is no evidence that
  the shorter version keeps the quality, so they stay.
- **Moving the fixed rules ahead of the issue-specific text for cache hits across workers:** the
  rules interpolate the issue number, the branch and the machine, and a prompt cache lasts minutes.
  The gain only applies to workers started within minutes of each other and is not measurable here.
  It stays a hypothesis.
- **Repository instructions (`CLAUDE.md`):** they are the maintainers' rules (instruction hierarchy)
  and are cached after the first turn; trimming them is their decision, not a worker's. Since #2241
  the context optimisation proposes trims and the lessons workers collected as a pull request with
  the token count per file before and after, and a person decides (see below).
- **Gemini CLI:** handled on its own in #1555, see "Gemini CLI workers (#1555)" below.

## Context files of each repository (#2241)

Every worker of a repository loads its context files (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`) at
the start, so their size multiplies like the start prompt. They also grew in two places: the
maintainers' own rules, and lessons workers proposed for one repository but stored as memory
entries that went into every brief.

- **Lessons about one repository leave the memory.** `worker remember --scope repo` and global
  proposals that name a repository's code, tests or libraries become repository notes (no brief,
  no card); see `docs/memory.md`, "Repository notes". The memory section of every brief carries
  only harness-wide lessons.
- **The notes reach the context files by pull request.** The context optimisation
  (`docs/orchestrator/automations.md`, "Context optimisation") takes each note into the right
  file or says why not, and merges, shortens or removes items, one at a time, never rewriting a
  file. Its pull request states the tokens per file before and after (the memory's estimate,
  about a quarter of the characters); the repository settings show the current count.
- **It costs little.** At most one session per repository and week, only when notes wait or the
  files grew by 20 % and 300 tokens, only below the usage threshold, on the small-task model, and
  never while its last pull request is open.

## Codex workers (#1554)

### Codex inventory

Codex 0.162.1 on Windows, measured on 2026-11-23. Two kinds of evidence: `codex debug prompt-input`
renders the instructions a session would send to the model without calling it (deterministic, so
no variance between runs), and the session logs of 40 earlier Codex sessions on this machine
(3,392 model calls) show where a real session spends its tokens.

- **Cost structure:** 98.7 % of all input tokens are cache reads (291.5 M of 295.3 M); output is
  about 0.2 %. What a session carries on every call counts, not what it writes.
- **Start context:** lean already (plugins, apps, skills, memories and extras off, `agent::lean`);
  the multi-agent role text stayed (change below).
- **`AGENTS.md`:** Codex reads `AGENTS.md` only, up to `project_doc_max_bytes`; a repository with
  only `CLAUDE.md` gives a Codex worker no repository instructions. A question of quality and of
  the maintainers' files, not of tokens, so not changed here.
- **Reasoning effort:** the user's setting; reasoning summaries are already off in every logged
  turn.
- **Tool output:** the model sets the output budget per command and Codex cuts longer output with
  a marker; median output 543 chars, 95th percentile 15,466.
- **Compaction:** automatic near the model's window; 1 of 40 sessions compacted.
- **Resume:** a restarted worker continues its newest session (`codex resume <id>`,
  `agent::resume`), so its cached history is reused instead of rebuilt.
- **Prompt caching:** automatic; the stable prefix (base instructions, tools, developer text) is the
  same for every call of a session.
- **Long prompts on Windows:** a prompt beyond the command-line bound of a `.cmd` shim goes into a
  file the worker reads first, one extra call (`agent::command_line`).

### Change: no multi-agent role text without sub-agents

**Finding.** A worker without sub-agents starts with `features.multi_agent=false` and
`features.multi_agent_v2=false` (#952). Codex 0.162 still puts two developer messages into every
such session: `<multi_agent_role>` (2,400 chars: the agent may spawn sub-agents, the collaboration
tools, four concurrency slots) and `<multi_agent_mode>` (271 chars). They cost tokens on every model
call and tell the model the opposite of the worker's rule. The documented setting
`agents.enabled=false` ("Enable or disable multi-agent tools") removes both.

**Change.** A Codex worker without sub-agents also gets `-c agents.enabled=false`
(`worker::CODEX_AGENTS_OFF`). With sub-agents allowed nothing changes.

**Measurement.** `codex debug prompt-input` with the worker's lean settings and the task "Fix the
issue." (developer and user messages; base instructions and tool list are not part of this output):

| Codex worker without sub-agents      | Before      | After         |
| ------------------------------------ | ----------- | ------------- |
| Unattended (full access)             | 4,527 chars | 1,856 chars   |
| Guarded (`workspace-write`)          | 4,568 chars | 1,897 chars   |
| Per model call (≈ 4 chars per token) |             | ≈ −670 tokens |

Replayed over the 40 logged sessions (all of which carried the role text): 3,392 model calls ×
670 tokens are about 2.3 M input tokens, 0.8 % of their input (per session 0.4 % to 4.6 %, median
1.0 %); against the lean start context of 11,908 tokens it is about −5.6 %. Most of it is saved at
the cache-read rate. The token count is an estimate from characters; the character counts are
exact. Whether Codex also drops the agent tools from the tool list is not visible in this output
and is not counted.

**Check on Codex 0.169.0 (macOS, 2026-11-24).** In this version `codex debug prompt-input` also
prints the tool list. With both multi-agent features off, `agents.enabled=false` still removes
`<multi_agent_role>` and `<multi_agent_mode>` and, in addition, the `collaboration` tool namespace
(spawning, follow-up and waiting tools for sub-agents): the rendered input shrinks from 70,041 to
58,423 chars (−11,618 chars of JSON, ≈ −2,900 tokens per model call). So the estimate above is a
lower bound for current Codex versions.

**Quality.** The text never helped a worker without sub-agents, since such a worker may not spawn
any; removing it removes a contradiction. Tests:
`worker::tests::sub_agents_are_off_per_run_unless_the_repo_allows_them` and the dispatcher's
sub-agent test (`spec_on` for a Codex worker, with and without sub-agents).

### Not changed, and why (Codex)

- **A lower `tool_output_token_limit`:** outputs above 8,000 chars carry 76 % of all tool output in
  the logs, but they are mostly build and test logs the model asked for with its own budget. A lower
  global bound cuts exactly the failure output a worker needs and makes it run the command again;
  the saving cannot be shown to keep the quality.
- **A lower `model_auto_compact_token_limit`:** earlier compaction shrinks later calls but loses
  details of the work so far and costs a summary call; only 1 of 40 sessions reached the window.
- **`model_verbosity`, reasoning effort:** output and reasoning are about 0.2 % of the tokens; the
  effort is the user's choice per step.
- **`web_search`:** full-access sessions default to live search; workers use it for documentation,
  and turning it off would trade quality for one tool definition.
- **`project_doc_fallback_filenames = ["CLAUDE.md"]`:** would give Codex workers the repository's
  rules at the cost of more context. That is a decision about quality and the maintainers' files,
  outside this issue.
- **Prompt file on Windows:** only prompts beyond 8,000 chars on a `.cmd` shim take the extra read;
  starting the agent's executable instead of the shim would change how every Windows worker starts,
  for one call.

## Gemini CLI workers (#1555)

Checked against Gemini CLI 0.70.0 (npm, published 2026-11-19): its option definitions, policy
engine, extension loader, MCP client and system prompt in the published package, plus the official
documentation (sources below). 0.71 came out on 2026-11-24 and is not used as evidence yet.

### Gemini CLI inventory

| Layer                        | Before #1555                                                                                                | Now                                                                                    |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Extensions                   | Every installed extension (its context file, MCP servers, commands, skills, hooks, policies)                | None (`-e none`)                                                                       |
| MCP servers                  | Every server of the user's settings, each with its tool definitions in every call                           | Only those the repository allows (`--allowed-mcp-server-names`); none by default       |
| Sub-agents                   | `invoke_agent` tool plus a system-prompt section that tells the model to delegate ("You MUST delegate")     | Off unless the repository allows them: a policy denies the tool, the section drops out |
| `GEMINI.md`, settings, login | Loaded                                                                                                      | Unchanged: the repository's instructions and the user's settings are theirs            |
| Model and thinking           | The user's model per step (Pro, Flash, Flash-Lite); Gemini CLI's own thinking default (8,192 tokens)        | Unchanged (below)                                                                      |
| Tool output, compression     | Gemini CLI truncates tool output at 40,000 characters and compresses the history at half the context window | Unchanged (below)                                                                      |
| Session resume               | A worker whose host was lost starts afresh with its brief (`docs/orchestrator/dispatcher.md`)               | Unchanged (below)                                                                      |
| Token caching                | Only with an API key or Vertex AI login; the Google sign-in gets none                                       | Unchanged: the sign-in method is the user's choice                                     |

### Change: lean Gemini start and sub-agents off

- **Extensions off (`-e none`).** Gemini CLI enables no extension when the list is exactly
  `none` (`ExtensionEnablementManager.isEnabled`). An extension brings its own context file, which
  goes into the system instruction of every call, and its MCP servers with all their tool
  definitions.
- **MCP servers by name.** `--allowed-mcp-server-names` blocks every server whose name is not in
  the list (`isBlockedBySettings`). An empty list blocks nothing, so a repository without servers
  sends `gitoodo:none`, a name no configuration can have. The flag also covers servers an
  extension would bring.
- **Sub-agents off by policy.** Gemini CLI has no command-line switch for its sub-agents, but its
  policy engine leaves a tool that a global rule denies out of the model's tools
  (`getExcludedTools`), and the system prompt shows the "Available Sub-Agents" section only while
  `invoke_agent` is among the enabled tools. Gitoodo's rule denies `invoke_agent` and the built-in
  agents' names (`codebase_investigator`, `generalist`, `cli_help`; Gemini CLI treats an agent's
  name as an alias of `invoke_agent`) with priority 999. As a `--policy` file it sits at the user
  tier (4.999), above the yolo allow-all of the default tier (1.998). None of the names is within
  typo distance of a built-in tool, so the policy validator prints no warning.
- **The user's own policies stay.** A `--policy` replaces Gemini CLI's user policy folder
  (`getPolicyDirectories`) and the `policyPaths` of its settings instead of adding to them. The
  worker therefore names `~/.gemini/policies` first (Gemini CLI resolves `~` to its own home, which
  follows `GEMINI_CLI_HOME`). Where the user's or the system's settings name `policyPaths`, the
  worker starts without Gitoodo's policy, as before, and the brief's rule and the process check
  still apply.

**Measurement (static, decision `1b` on #1555).** Gemini CLI is not installed or signed in on the
worker machines, and a worker must not start other agent sessions, so no live run was made and
**the token numbers below are not measured**. What is counted comes from Gemini CLI 0.70.0's own
prompt and tool code; the token figures assume about four characters per token.

| Per model call of a worker without sub-agents        | Before                   | After | Counted from                               |
| ---------------------------------------------------- | ------------------------ | ----- | ------------------------------------------ |
| "Available Sub-Agents" section with the three agents | 3,554 chars (≈ 900 tok.) | 0     | `renderSubAgents` with the built-in agents |
| `invoke_agent` tool definition                       | 519 chars (≈ 130 tok.)   | 0     | `AgentTool` declaration as JSON            |
| Tools offered to the model for delegation            | 1                        | 0     | policy exclusion                           |
| Context file and tools of each installed extension   | its size                 | 0     | `-e none`                                  |
| Tool definitions of each MCP server not allowed      | its tool list            | 0     | `--allowed-mcp-server-names`               |

The sub-agent saving applies to every worker. Like every start-context saving it counts on every
later call of the session, at least at the cache-read rate where caching applies. The extension
and MCP savings depend on the machine: with no extension and no server installed they are zero,
and with a typical server they are its tool list on every call. A sub-agent call also costs a
second model session that reads the task again, so a worker that no longer delegates saves those
calls too. That part cannot be counted without live runs.

**Quality.** Nothing the issue needs is left out: the repository's `GEMINI.md`, the permission
mode, sandbox, model, login and settings stay, a repository that needs a server allows it by name,
and one that wants sub-agents switches them on. The behaviour is the one Claude Code and Codex
workers have had since #952 and the lean start. Tests: `lean::tests::a_gemini_worker_starts_without_extensions_and_mcp_servers`,
`lean::tests::the_gemini_host_writes_the_sub_agent_policy`,
`lean::tests::gemini_settings_with_own_policy_paths_keep_them`,
`worker::tests::a_gemini_worker_starts_lean`.

### Not changed for Gemini CLI, and why

- **Model and thinking budget:** the model is the user's setting per step, and smaller issues
  already go to a smaller model. Lowering Gemini CLI's thinking budget for workers (a
  `modelConfigs` override in the settings) trades reasoning for tokens; without live runs there is
  no evidence that results stay as good, so the budget stays.
- **Tool output and compression:** Gemini CLI truncates tool output at 40,000 characters
  (`tools.truncateToolOutputThreshold`) and compresses the history at half the context window
  (`model.compressionThreshold`). Tighter values save tokens only by hiding output or history
  from the model, which is the kind of loss #1431 rules out without measurement. Both can only be
  set through settings files, which Gitoodo does not write for the user.
- **Session resume:** Gemini CLI 0.70 has `--resume`, but resuming a lost worker by session id is
  a robustness feature; it saves the tokens of a fresh start only after a host is lost. It belongs
  in its own issue, not here.
- **Token caching:** unchanged since #1431. It works with an API key or Vertex AI only, and the
  sign-in method is the user's.

## Sources (retrieved 2026-11-20; Gemini CLI entries 2026-11-24)

Evidence ranks: official documentation first; third-party guides only where they agree with it.

- Anthropic, "Maximizing the value of your Claude Code sessions",
  <https://claude.com/resources/articles/maximizing-the-value-of-your-claude-code-sessions>:
  cache reads cost a tenth of normal input; context that is no longer needed should leave the
  session. Conclusion: a duplicate at the start of the session costs on every turn, at least at the
  cache-read rate.
- Gemini CLI, "Token caching", <https://www.geminicli.com/docs/cli/token-caching>: caching only with
  API-key or Vertex AI login. Conclusion: nothing to set for Gemini workers on the user's behalf.
- Gemini CLI, "CLI reference", <https://geminicli.com/docs/cli/cli-reference>: `-e`/`--extensions`
  ("If not provided, all extensions are enabled"), `--allowed-mcp-server-names`. `-e none` and
  `--policy` are not documented there; both were checked in the 0.70.0 package
  (`@google/gemini-cli` on npm). Conclusion: the flags exist and act as described above.
- Gemini CLI, "Policy engine", <https://geminicli.com/docs/reference/policy-engine>: global deny
  rules leave the tool out of the model's tools; agent names act as aliases of `invoke_agent`;
  tiers and priorities. Conclusion: a deny rule switches sub-agents off without a CLI switch. The
  page does not say that `--policy` replaces the user folder; the package code does.
- Google, "Context caching", <https://ai.google.dev/gemini-api/docs/caching>: implicit caching
  carries no guaranteed saving, and cacheable prefixes have a minimum size. Conclusion: stable
  prefixes help, but the saving cannot be counted on in advance.
- D. Vaughan, "Codex CLI Performance Optimisation: Token Overhead, Hidden Costs and Tuning
  Tactics" (2026-04-08),
  <https://codex.danielvaughan.com/2026/04/08/codex-cli-performance-optimization/>, and "What
  Context Does a Coding Agent Actually Need to Act?" (2026-08-08),
  <https://codex.danielvaughan.com/2026/08/08/what-context-does-a-coding-agent-need-to-act-minimal-context-codex-cli-tool-output-token-limit-compaction/>:
  third-party sources saying that input tokens (instructions, tool output) dominate cost and that
  less context in the same task performs as well or better. They agree with the official
  documentation above. Their percentages are not verified here and are not used.
- OpenAI, Codex "Configuration reference",
  <https://learn.chatgpt.com/docs/config-file/config-reference> (retrieved 2026-11-23, no date on
  the page): `agents.enabled` switches the multi-agent tools off; `tool_output_token_limit` bounds
  each stored tool output; `model_auto_compact_token_limit` sets the compaction threshold;
  `project_doc_max_bytes` and `project_doc_fallback_filenames` govern `AGENTS.md`; `web_search`
  defaults to live search under full access. Conclusion: `agents.enabled=false` for workers without
  sub-agents; the other keys stay as they are (see above).
- Codex CLI 0.162.1, `codex debug prompt-input` and `codex features list` (run 2026-11-23): the
  measurement above; with both multi-agent features off the role text was still present.
- Codex CLI 0.169.0, `codex debug prompt-input` (run 2026-11-24): the setting also removes the
  `collaboration` tool namespace; check above.
