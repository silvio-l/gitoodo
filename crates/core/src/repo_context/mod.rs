//! Per-repository context optimisation (#2241).
//!
//! Memory keeps only lessons for every repository (`docs/memory.md`). What a worker learns about
//! one repository becomes a note of that repository ([`notes`]). The built-in automation
//! `context-optimization` ([`job`]) takes a repository's notes into its agent context files
//! (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`) by pull request: point by point ([`items`], [`plan`]),
//! never touching security, trust or check rules, with the tokens before and after. A repository
//! gets at most one run a week, only when notes wait or its files grew clearly, and none while
//! its context pull request is open ([`runs`]). Gitoodo never merges that pull request
//! ([`forge`]). Context files a repository keeps only locally (git ignores them) get a proposal
//! a person accepts or discards instead of a pull request ([`proposals`], #2545); duplicates among
//! them get a proposal to become one source and references to it ([`merges`], #2547).

pub mod forge;
pub mod items;
pub mod job;
pub mod merges;
pub mod notes;
pub mod pass;
pub mod plan;
pub mod proposals;
pub mod runs;
pub mod scope;
mod texts;
mod words;

#[cfg(test)]
mod migration_tests;

/// The agent context files the optimisation curates, at the top of the repository. When none
/// exists, the first may be created.
pub const CONTEXT_FILES: &[&str] = &["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
