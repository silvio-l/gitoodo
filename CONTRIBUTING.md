# Contributing to Gitoodo

Thanks for considering a contribution. Bug reports, ideas and pull requests are welcome.

## Reporting bugs and ideas

Use the issue templates of this repository, or **Give feedback** in the app. For a bug, copy the
build details from Settings → About Gitoodo. Never paste a token, a private repository URL or an
unredacted log. Security problems go through a private advisory, see [SECURITY.md](SECURITY.md).

## Contributing code

1. Fork the repository and create a branch from `main`.
2. Keep the change focused: one logical change per pull request.
3. Run the gates (below) and make sure they pass.
4. Open a pull request against `main` and describe what changed and why.

This repository is the public mirror of the released state; accepted changes are carried over by
the maintainers and come back with the next sync.

### Prerequisites

Rust (stable, edition 2024), Node.js (current LTS) and the
[Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS. Build and run
instructions are in the [README](README.md#development).

### Gates

`scripts/ci-gates.sh` runs every repository gate: typos, `cargo fmt`, `clippy -D warnings`,
`cargo test`, `cargo machete`, `cargo deny`, Prettier, `tsc`, ESLint, Knip, Vitest, the frontend
build and the site build. Tools that are not installed are skipped with a `SKIPPED:` line (repeated
in the summary at the end), so such a run is not a full check; `GATES_FULL=1` makes them required:

```sh
npm ci
GATES_FULL=1 bash scripts/ci-gates.sh
```

Extra tools: `cargo install cargo-machete cargo-deny`, plus `typos` and `gitleaks`. GitHub CI runs
the frontend and Rust jobs for code, configuration and workflow changes. Documentation-only
changes since a verified full CI run get a targeted formatting check and, for the docs trees,
a site build with link validation. The two full jobs show as skipped on these runs.
Replay the path selection locally with `python3 -I scripts/public-ci.test.py` from the source checkout.

### Mutation tests

`scripts/mutants.sh` runs `cargo-mutants` against the critical Rust modules configured in
[`.cargo/mutants.toml`](.cargo/mutants.toml) (`dispatch/lease.rs`, `dispatch/merge.rs`,
`forge/http.rs` retry policy, `question.rs`, `orchestration/split.rs`,
`orchestration/dependencies.rs` and `logging/redact.rs`). Because mutation testing is too
expensive for every pull request, it runs on a weekly schedule in CI and locally on demand:

```sh
cargo install --locked --version 27.1.0 cargo-mutants
bash scripts/mutants.sh --in-diff    # only code touched by your current diff
git diff origin/dev...HEAD > pr.diff
bash scripts/mutants.sh --in-diff pr.diff  # changed lines in a committed branch
bash scripts/mutants.sh              # all configured critical modules
```

If `cargo-mutants` is not installed, `scripts/mutants.sh` skips cleanly with a short hint instead
of failing (set `MUTANTS_REQUIRED=1` to require it). Surviving mutants are printed as a summary
list (`file:line: mutation`); either add a test that catches the fault or add a commented entry to
`exclude_re` in `.cargo/mutants.toml`.

The first full run on 2026-11-28/29 (cargo-mutants 27.1.0) tested all seven configured
modules (1,030 mutants after excluding equivalent and infinite-loop cursor/retry mutations
in `.cargo/mutants.toml`): 955 caught, 75 unviable, 0 missed and 0 timed out
(`forge/http.rs`: 26/3, `logging/redact.rs`: 93/0, `orchestration/dependencies.rs`: 151/4,
`orchestration/dispatch/lease.rs`: 78/9, `orchestration/dispatch/merge.rs`: 156/18,
`orchestration/split.rs`: 121/11, `question.rs`: 330/30 caught/unviable). Adding the
answer, property and `question` / `dispatch_merge` / `merge_gate` integration suites plus
targeted unit tests closed all surviving mutants.

### Rules of the code base

- All network access happens in Rust (`crates/core`). Tokens live only in the system secret store
  or the service environment, never in files, logs, error texts or the frontend.
- The question format has one source, [docs/question-format.md](docs/question-format.md); the
  parser, the skill and the tests follow it.
- Every feature must work for any user, account and forge: no fixed paths, accounts or hosts.
- Define built-in AI instructions in English, outside UI translation tables. Request the answer
  language separately and preserve user-provided text; see [the prompt audit](docs/prompts.md).
- Test data uses invented names, hosts and documentation addresses only, and secret-shaped test
  values are built from parts so secret scanners do not flag them.

## Licence

By contributing you agree that your work is released under the [MIT licence](LICENSE).
