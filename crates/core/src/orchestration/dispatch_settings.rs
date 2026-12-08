//! The dispatcher settings as the app edits them (#368). Numbers and the trusted authors arrive as
//! the typed text, so parsing and every rule stay here, shared with the daemon's own validation in
//! [`Config::field_errors`]; the app only words the problems.

use super::config::{
    AgentPrograms, Config, DispatchField, FieldError, KeepFree, MAX_KEEP_FREE_GB, Problem,
    login_problem,
};
use crate::agent::AgentKind;
use crate::model::MergeMethod;
use serde::{Deserialize, Serialize};

/// Merge styles the core can execute, in the order the app offers them. Which one a repo accepts
/// is up to the forge; this only sets the dispatcher's choice.
pub const MERGE_METHODS: [MergeMethod; 4] = [
    MergeMethod::FastForward,
    MergeMethod::Squash,
    MergeMethod::Merge,
    MergeMethod::Rebase,
];

/// The editable dispatcher settings, field names as in [`DispatchField`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatcherForm {
    pub max_workers: String,
    #[serde(default)]
    pub agent_worker_limits: Option<std::collections::BTreeMap<AgentKind, std::num::NonZeroU32>>,
    pub clone_root: String,
    pub worktree_root: String,
    pub merge_method: MergeMethod,
    /// The program path of each agent's workers (#963); empty means found automatically. `None`
    /// keeps the stored path, so a caller that does not show it never clears it.
    #[serde(default)]
    pub claude_code_program: Option<String>,
    #[serde(default)]
    pub codex_program: Option<String>,
    #[serde(default)]
    pub antigravity_program: Option<String>,
    #[serde(default)]
    pub gemini_program: Option<String>,
    /// OpenCode's and Pi's programs (#1821); `None` keeps the stored ones.
    #[serde(default)]
    pub opencode_program: Option<String>,
    #[serde(default)]
    pub pi_program: Option<String>,
    /// The ACP agent (#1821): its program, its arguments and the whole command line of a guarded
    /// worker; `None` keeps the stored value.
    #[serde(default)]
    pub acp_program: Option<String>,
    #[serde(default)]
    pub acp_args: Option<String>,
    #[serde(default)]
    pub acp_guarded: Option<String>,
    /// Logins separated by commas, blanks or new lines.
    pub trusted_authors: String,
    pub usage_threshold_percent: String,
    #[serde(default)]
    pub worker_pool_enabled: Option<bool>,
    #[serde(default)]
    pub codex_percent: Option<String>,
    /// Antigravity's share of the worker distribution; `None` keeps the stored one.
    #[serde(default)]
    pub antigravity_percent: Option<String>,
    /// Gemini CLI's share of the worker distribution (#963); `None` keeps the stored one.
    #[serde(default)]
    pub gemini_percent: Option<String>,
    /// The shares of OpenCode, Pi and the ACP agent (#1821); `None` keeps the stored ones.
    #[serde(default)]
    pub opencode_percent: Option<String>,
    #[serde(default)]
    pub pi_percent: Option<String>,
    #[serde(default)]
    pub acp_percent: Option<String>,
    #[serde(default)]
    pub redistribute: Option<bool>,
    #[serde(default)]
    pub pause_unknown_usage: Option<bool>,
    /// Per-repo merge style overrides of the configured repos (#383); an absent entry keeps the
    /// repo's current setting.
    #[serde(default)]
    pub repo_merge_methods: Vec<RepoMergeMethod>,
    /// Folders searched for existing working copies (#427, #430); `None` keeps the stored list,
    /// so a caller that does not edit them never clears them.
    #[serde(default)]
    pub projects_folders: Option<Vec<String>>,
    /// "Für dich frei halten" in GiB (#1809): blank is automatic, `0` switches the disk guard
    /// off; `None` keeps the stored value.
    #[serde(default)]
    pub keep_free_gb: Option<String>,
    /// Hygiene settings (#771); `None` keeps the stored value.
    #[serde(default)]
    pub leftover_expiry_days: Option<String>,
    #[serde(default)]
    pub remote_branch_grace_hours: Option<String>,
    /// Whether worker follow-ups wait for approval in every repo without a choice of its own;
    /// `None` keeps the stored value.
    #[serde(default)]
    pub follow_up_approval: Option<bool>,
    /// Whether the resolver may take stuck issues on this computer (every repo with Autopilot on
    /// and its own switch on); `None` keeps the stored value.
    #[serde(default)]
    pub resolver: Option<bool>,
    /// Whether a worker's rebased branch replaces the forge's older one without asking when the
    /// base moved on again (#2044); `None` keeps the stored value.
    #[serde(default)]
    pub replace_rebased: Option<bool>,
}

/// The merge style of one repo; `None` follows the dispatcher default above.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoMergeMethod {
    pub account_id: String,
    pub repo: String,
    pub merge_method: Option<MergeMethod>,
}

impl DispatcherForm {
    /// The form of `config` for AI settings that name the default agent for the workers; see
    /// [`Self::for_agent`].
    pub fn from_config(config: &Config) -> Self {
        Self::for_agent(config, AgentKind::ClaudeCode)
    }

    /// The form of `config`. A file without a worker distribution shows the one the dispatcher
    /// follows for it ([`super::config::DispatchConfig::effective_pool`] of `agent`, the AI
    /// settings' workers' agent), so the page and the dispatcher never disagree; saving writes it.
    pub fn for_agent(config: &Config, agent: AgentKind) -> Self {
        let d = &config.dispatch;
        let pool = d.effective_pool(agent);
        Self {
            agent_worker_limits: Some(config.dispatch.agent_worker_limits.clone()),
            max_workers: d.max_workers.to_string(),
            clone_root: d.clone_root.clone(),
            worktree_root: d.worktree_root.clone(),
            merge_method: d.merge_method,
            claude_code_program: Some(d.agent_programs.get(AgentKind::ClaudeCode).to_owned()),
            codex_program: Some(d.agent_programs.get(AgentKind::Codex).to_owned()),
            antigravity_program: Some(d.agent_programs.get(AgentKind::Antigravity).to_owned()),
            gemini_program: Some(d.agent_programs.get(AgentKind::Gemini).to_owned()),
            opencode_program: Some(d.agent_programs.get(AgentKind::OpenCode).to_owned()),
            pi_program: Some(d.agent_programs.get(AgentKind::Pi).to_owned()),
            acp_program: Some(d.agent_programs.get(AgentKind::Acp).to_owned()),
            acp_args: Some(d.agent_programs.acp_args.trim().to_owned()),
            acp_guarded: Some(d.agent_programs.acp_guarded.trim().to_owned()),
            trusted_authors: config.trusted_authors.join(", "),
            usage_threshold_percent: d.usage_threshold_percent.to_string(),
            worker_pool_enabled: Some(true),
            codex_percent: Some(pool.codex_percent.to_string()),
            antigravity_percent: Some(pool.antigravity_percent.to_string()),
            gemini_percent: Some(pool.gemini_percent.to_string()),
            opencode_percent: Some(pool.opencode_percent.to_string()),
            pi_percent: Some(pool.pi_percent.to_string()),
            acp_percent: Some(pool.acp_percent.to_string()),
            redistribute: Some(pool.redistribute),
            pause_unknown_usage: Some(pool.pause_unknown_usage),
            repo_merge_methods: config
                .repos
                .iter()
                .map(|r| RepoMergeMethod {
                    account_id: r.account_id.clone(),
                    repo: r.full_name.clone(),
                    merge_method: r.merge_method,
                })
                .collect(),
            projects_folders: Some(d.projects_folders.clone()),
            keep_free_gb: Some(match d.keep_free() {
                KeepFree::Automatic => String::new(),
                KeepFree::Gib(gib) => gib.to_string(),
            }),
            leftover_expiry_days: Some(d.leftover_expiry_days.to_string()),
            remote_branch_grace_hours: Some(d.remote_branch_grace_hours.to_string()),
            follow_up_approval: Some(d.follow_up_approval),
            resolver: Some(d.resolver),
            replace_rebased: Some(d.replace_rebased),
        }
    }

    /// The agent programs of the form (#963) and the ACP agent's command lines (#1821) into
    /// `programs`; a field the form leaves out keeps the stored value.
    fn apply_programs(&self, programs: &mut AgentPrograms) {
        for (kind, program) in [
            (AgentKind::ClaudeCode, &self.claude_code_program),
            (AgentKind::Codex, &self.codex_program),
            (AgentKind::Antigravity, &self.antigravity_program),
            (AgentKind::Gemini, &self.gemini_program),
            (AgentKind::OpenCode, &self.opencode_program),
            (AgentKind::Pi, &self.pi_program),
            (AgentKind::Acp, &self.acp_program),
        ] {
            if let Some(program) = program {
                programs.set(kind, program);
            }
        }
        if let Some(args) = &self.acp_args {
            args.trim().clone_into(&mut programs.acp_args);
        }
        if let Some(command) = &self.acp_guarded {
            command.trim().clone_into(&mut programs.acp_guarded);
        }
    }

    /// `config` with this form's values, or every problem of the edited fields. Text is trimmed,
    /// trusted authors are split and deduplicated (case-insensitive, first spelling wins). A
    /// problem in a setting the form does not show is reported too, so nothing invalid is saved.
    ///
    /// # Errors
    /// One [`FieldError`] per refused field.
    pub fn apply(&self, config: &Config) -> Result<Config, Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut next = config.clone();
        let d = &mut next.dispatch;
        if let Some(limits) = &self.agent_worker_limits {
            d.agent_worker_limits.clone_from(limits);
        }
        match number(&self.max_workers, u32::MAX.into()) {
            Ok(v) => d.max_workers = u32::try_from(v).unwrap_or(u32::MAX),
            Err(problem) => errors.push(error(DispatchField::MaxWorkers, problem)),
        }
        match number(&self.usage_threshold_percent, 100) {
            Ok(v) => d.usage_threshold_percent = u8::try_from(v).unwrap_or(u8::MAX),
            Err(problem) => errors.push(error(DispatchField::UsageThresholdPercent, problem)),
        }
        if let Some(enabled) = self.worker_pool_enabled {
            if enabled {
                let mut pool = d.worker_pool.unwrap_or_default();
                let mut share = |value: &Option<String>, field: DispatchField| {
                    let value = value.as_deref()?;
                    match number(value, 100) {
                        Ok(v) => Some(u8::try_from(v).unwrap_or(100)),
                        Err(Problem::Range { .. }) => {
                            errors.push(error(field, Problem::Range { min: 0, max: 100 }));
                            None
                        }
                        Err(problem) => {
                            errors.push(error(field, problem));
                            None
                        }
                    }
                };
                if let Some(v) = share(&self.codex_percent, DispatchField::CodexPercent) {
                    pool.codex_percent = v;
                }
                for (kind, value, field) in [
                    (
                        AgentKind::Antigravity,
                        &self.antigravity_percent,
                        DispatchField::AntigravityPercent,
                    ),
                    (
                        AgentKind::Gemini,
                        &self.gemini_percent,
                        DispatchField::GeminiPercent,
                    ),
                    (
                        AgentKind::OpenCode,
                        &self.opencode_percent,
                        DispatchField::OpenCodePercent,
                    ),
                    (AgentKind::Pi, &self.pi_percent, DispatchField::PiPercent),
                    (AgentKind::Acp, &self.acp_percent, DispatchField::AcpPercent),
                ] {
                    if let Some(v) = share(value, field) {
                        pool.set_percent(kind, v);
                    }
                }
                if let Some(value) = self.redistribute {
                    pool.redistribute = value;
                }
                if let Some(value) = self.pause_unknown_usage {
                    pool.pause_unknown_usage = value;
                }
                d.worker_pool = Some(pool);
            } else {
                d.worker_pool = None;
            }
        }
        let mut bounded = |value: &Option<String>, field: DispatchField, max: u64| {
            let value = value.as_deref()?;
            match number(value, u64::MAX) {
                Ok(v) if v <= max => Some(v),
                Ok(_) => {
                    errors.push(error(field, Problem::Range { min: 0, max }));
                    None
                }
                Err(problem) => {
                    errors.push(error(field, problem));
                    None
                }
            }
        };
        let keep_free = match self.keep_free_gb.as_deref().map(str::trim) {
            None => None,
            Some("") => Some(KeepFree::Automatic),
            Some(text) => bounded(
                &Some(text.to_owned()),
                DispatchField::KeepFreeGb,
                MAX_KEEP_FREE_GB,
            )
            .map(KeepFree::Gib),
        };
        let expiry = bounded(
            &self.leftover_expiry_days,
            DispatchField::LeftoverExpiryDays,
            365,
        );
        let grace = bounded(
            &self.remote_branch_grace_hours,
            DispatchField::RemoteBranchGraceHours,
            24 * 90,
        );
        // Only a change is written: the form shows a file from before #1809 by what its former
        // settings amount to, and saving another field must not drop their floor.
        if let Some(keep) = keep_free.filter(|k| *k != d.keep_free()) {
            d.set_keep_free(keep);
        }
        if let Some(v) = expiry.and_then(|v| u32::try_from(v).ok()) {
            d.leftover_expiry_days = v;
        }
        if let Some(v) = grace.and_then(|v| u32::try_from(v).ok()) {
            d.remote_branch_grace_hours = v;
        }
        self.clone_root.trim().clone_into(&mut d.clone_root);
        self.worktree_root.trim().clone_into(&mut d.worktree_root);
        self.apply_programs(&mut d.agent_programs);
        d.merge_method = self.merge_method;
        if let Some(approve) = self.follow_up_approval {
            d.follow_up_approval = approve;
        }
        if let Some(on) = self.resolver {
            d.resolver = on;
        }
        if let Some(on) = self.replace_rebased {
            d.replace_rebased = on;
        }
        if let Some(folders) = &self.projects_folders {
            d.projects_folders = folders_list(folders);
        }
        for r in &self.repo_merge_methods {
            next.set_merge_method(&r.account_id, &r.repo, r.merge_method);
        }
        match trusted_authors(&self.trusted_authors) {
            Ok(logins) => next.trusted_authors = logins,
            Err(problem) => errors.push(error(DispatchField::TrustedAuthors, problem)),
        }
        for found in next.field_errors() {
            if !errors.iter().any(|e| e.field == found.field) {
                errors.push(found);
            }
        }
        if errors.is_empty() {
            Ok(next)
        } else {
            Err(errors)
        }
    }
}

const fn error(field: DispatchField, problem: Problem) -> FieldError {
    FieldError { field, problem }
}

/// A whole number up to `max`: an out-of-range value is a range problem for small limits (the
/// percentage) and a number problem for the type limit.
fn number(text: &str, max: u64) -> Result<u64, Problem> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Problem::Empty);
    }
    if !text.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Problem::Number);
    }
    match text.parse::<u64>() {
        Ok(v) if v <= max => Ok(v),
        _ if max == 100 => Err(Problem::Range { min: 1, max }),
        _ => Err(Problem::Number),
    }
}

/// Trimmed folders without blanks and repeats, in the given order.
fn folders_list(folders: &[String]) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for folder in folders.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        if !list.iter().any(|f| f == folder) {
            list.push(folder.to_owned());
        }
    }
    list
}

fn trusted_authors(text: &str) -> Result<Vec<String>, Problem> {
    let mut logins: Vec<String> = Vec::new();
    for login in text.split(|c: char| c == ',' || c.is_whitespace()) {
        if login.is_empty() {
            continue;
        }
        if let Some(problem) = login_problem(login) {
            return Err(problem);
        }
        if !logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
            logins.push(login.to_owned());
        }
    }
    Ok(logins)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> DispatcherForm {
        DispatcherForm::from_config(&Config::default())
    }

    fn problems(form: &DispatcherForm) -> Vec<(DispatchField, Problem)> {
        form.apply(&Config::default())
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.field, e.problem))
            .collect()
    }

    #[test]
    fn round_trip_keeps_the_config() {
        let mut config = Config {
            trusted_authors: vec!["alice".into(), "bob".into()],
            ..Config::default()
        };
        config.dispatch.merge_method = MergeMethod::FastForward;
        let form = DispatcherForm::from_config(&config);
        assert_eq!(form.trusted_authors, "alice, bob");
        let back = form.apply(&config).unwrap();
        // The only change: the worker distribution the file stood for is now written down.
        let mut written = config.dispatch.clone();
        written.worker_pool = Some(written.effective_pool(AgentKind::ClaudeCode));
        assert_eq!(back.dispatch, written);
        assert_eq!(back.trusted_authors, config.trusted_authors);
        assert_eq!(form.apply(&back).unwrap().dispatch, back.dispatch);
    }

    /// The default for all repositories: off, edited through the form, kept when absent.
    #[test]
    fn follow_up_approval_default_is_off_and_edited_through_the_form() {
        let config = Config::default();
        let mut form = DispatcherForm::from_config(&config);
        assert_eq!(form.follow_up_approval, Some(false));
        form.follow_up_approval = Some(true);
        let on = form.apply(&config).unwrap();
        assert!(on.dispatch.follow_up_approval);
        assert!(on.follow_up_approval("a", "o/r"));
        form.follow_up_approval = None;
        assert!(
            form.apply(&on).unwrap().dispatch.follow_up_approval,
            "absent keeps it"
        );
    }

    #[test]
    fn hygiene_settings_are_edited_checked_and_kept_when_absent() {
        let config = Config::default();
        let mut form = DispatcherForm::from_config(&config);
        assert_eq!(
            form.keep_free_gb.as_deref(),
            Some(""),
            "automatic by default"
        );
        form.keep_free_gb = Some(" 40 ".into());
        form.leftover_expiry_days = Some("14".into());
        form.remote_branch_grace_hours = Some("48".into());
        let next = form.apply(&config).unwrap();
        assert_eq!(next.dispatch.keep_free_gb, Some(40));
        assert_eq!(next.dispatch.keep_free(), KeepFree::Gib(40));
        assert_eq!(next.dispatch.leftover_expiry_days, 14);
        assert_eq!(next.dispatch.remote_branch_grace_hours, 48);
        form.keep_free_gb = Some(String::new());
        assert_eq!(form.apply(&next).unwrap().dispatch.keep_free_gb, None);

        form.keep_free_gb = Some("viel".into());
        form.leftover_expiry_days = Some("366".into());
        form.remote_branch_grace_hours = Some("2161".into());
        let fields: Vec<_> = form
            .apply(&config)
            .unwrap_err()
            .into_iter()
            .map(|e| e.field)
            .collect();
        assert_eq!(
            fields,
            vec![
                DispatchField::KeepFreeGb,
                DispatchField::LeftoverExpiryDays,
                DispatchField::RemoteBranchGraceHours,
            ]
        );

        let mut legacy = DispatcherForm::from_config(&next);
        legacy.keep_free_gb = None;
        legacy.leftover_expiry_days = None;
        legacy.remote_branch_grace_hours = None;
        assert_eq!(legacy.apply(&next).unwrap().dispatch, next.dispatch);
    }

    /// A config whose `dispatch` object holds `fields`, written `key = value` and separated
    /// by new lines (a file from before #1809).
    fn file(fields: &str) -> Config {
        let json: Vec<String> = fields
            .lines()
            .filter_map(|l| l.split_once(" = "))
            .map(|(k, v)| format!("\"{k}\": {v}"))
            .collect();
        serde_json::from_str(&format!("{{\"dispatch\": {{{}}}}}", json.join(", "))).unwrap()
    }

    #[test]
    fn former_disk_settings_migrate_and_never_protect_less() {
        use crate::hygiene::disk::Guard;
        const GB: u64 = 1024 * 1024 * 1024;
        let sizes = [16, 64, 128, 256, 512, 1000, 4000].map(|g| g * GB);
        // Each former file: what the form shows and the guard it now gets.
        let cases: [(&str, KeepFree); 8] = [
            // Missing: the former defaults, now automatic.
            ("", KeepFree::Automatic),
            (
                "min_free_disk_mb = 10240\nmin_free_disk_percent = 5",
                KeepFree::Automatic,
            ),
            // Both off stays off.
            (
                "min_free_disk_mb = 0\nmin_free_disk_percent = 0",
                KeepFree::Gib(0),
            ),
            // A size alone stays that size, rounded up to whole GB in the form.
            (
                "min_free_disk_mb = 20480\nmin_free_disk_percent = 0",
                KeepFree::Gib(20),
            ),
            (
                "min_free_disk_mb = 1500\nmin_free_disk_percent = 0",
                KeepFree::Gib(2),
            ),
            // A share alone, or an odd mix: automatic with the old level as a floor.
            (
                "min_free_disk_mb = 0\nmin_free_disk_percent = 20",
                KeepFree::Automatic,
            ),
            ("min_free_disk_percent = 1", KeepFree::Automatic),
            (
                "min_free_disk_mb = 51200\nmin_free_disk_percent = 30",
                KeepFree::Automatic,
            ),
        ];
        for (lines, shown) in cases {
            let config = file(lines);
            let d = &config.dispatch;
            assert_eq!(d.keep_free(), shown, "{lines}");
            let old = Guard::new(d.min_free_disk_mb, d.min_free_disk_percent);
            let new = d.disk_guard();
            for total in sizes {
                assert!(
                    new.threshold(total) >= old.threshold(total),
                    "{lines} on {total}: less protected"
                );
                if shown == KeepFree::Automatic {
                    assert!(new.threshold(total) >= Guard::AUTOMATIC.threshold(total));
                }
            }
            // The form shows it so; saving it unchanged (another field) keeps the floor.
            let saved = DispatcherForm::from_config(&config)
                .apply(&config)
                .unwrap()
                .dispatch;
            assert_eq!(saved.disk_guard(), new, "{lines}");
            assert_eq!(
                (
                    saved.min_free_disk_mb,
                    saved.min_free_disk_percent,
                    saved.keep_free_gb
                ),
                (d.min_free_disk_mb, d.min_free_disk_percent, d.keep_free_gb),
                "{lines}"
            );
        }
        // Exact values: a share alone keeps its share on a big drive.
        let share = file("min_free_disk_mb = 0\nmin_free_disk_percent = 20").dispatch;
        assert_eq!(share.disk_guard().threshold(1000 * GB), 200 * GB);
        assert_eq!(share.disk_guard().threshold(50 * GB), 10 * GB);
        assert_eq!(file("").dispatch.disk_guard().threshold(1000 * GB), 15 * GB);
        assert_eq!(
            file("min_free_disk_mb = 0\nmin_free_disk_percent = 0")
                .dispatch
                .disk_guard(),
            Guard::OFF
        );
        assert_eq!(
            file("min_free_disk_mb = 1500\nmin_free_disk_percent = 0")
                .dispatch
                .disk_guard()
                .threshold(1000 * GB),
            1500 * 1024 * 1024,
            "a size alone stays exact to the MiB"
        );
        // The new value wins over former ones and drops them on saving.
        let mut config = file("min_free_disk_mb = 0\nmin_free_disk_percent = 20");
        let mut form = DispatcherForm::from_config(&config);
        form.keep_free_gb = Some("30".into());
        config = form.apply(&config).unwrap();
        assert_eq!(config.dispatch.disk_guard(), Guard::fixed_gib(30));
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""keep_free_gb":30"#), "{text}");
        assert!(!text.contains("min_free_disk"), "{text}");
        // Explicit zero in the new setting: off; automatic again: no key in the file.
        assert_eq!(file("keep_free_gb = 0").dispatch.disk_guard(), Guard::OFF);
        form.keep_free_gb = Some(String::new());
        let auto = form.apply(&config).unwrap();
        assert!(
            !serde_json::to_string(&auto)
                .unwrap()
                .contains("keep_free_gb")
        );
        assert_eq!(auto.dispatch.disk_guard(), Guard::AUTOMATIC);
        // Out of range in the file is reported.
        assert!(
            file("keep_free_gb = 100001")
                .field_errors()
                .iter()
                .any(|e| e.field == DispatchField::KeepFreeGb)
        );
    }

    #[test]
    fn pool_settings_round_trip_validation_and_legacy_clients() {
        let mut config = Config::default();
        let mut form = DispatcherForm::from_config(&config);
        form.worker_pool_enabled = Some(true);
        for percent in [0, 40, 100] {
            form.codex_percent = Some(percent.to_string());
            config = form.apply(&config).unwrap();
            assert_eq!(config.dispatch.worker_pool.unwrap().codex_percent, percent);
            assert_eq!(
                DispatcherForm::from_config(&config)
                    .apply(&config)
                    .unwrap()
                    .dispatch,
                config.dispatch
            );
        }
        form.codex_percent = Some("101".into());
        assert!(form.apply(&config).unwrap_err().contains(&error(
            DispatchField::CodexPercent,
            Problem::Range { min: 0, max: 100 }
        )));
        form.worker_pool_enabled = None;
        assert_eq!(
            form.apply(&config).unwrap().dispatch.worker_pool,
            config.dispatch.worker_pool
        );
        form.worker_pool_enabled = Some(false);
        assert!(form.apply(&config).unwrap().dispatch.worker_pool.is_none());
    }

    /// A file from before the worker distribution became the one setting shows the distribution
    /// the dispatcher follows for it (all on the AI settings' agent, Codex only on known usage),
    /// and the next save writes exactly that.
    #[test]
    fn the_old_single_choice_shows_and_saves_as_the_equivalent_distribution() {
        use crate::orchestration::dispatch::pool::WorkerPool;
        let config = Config::default();
        assert_eq!(config.dispatch.worker_pool, None);
        for agent in AgentKind::ALL {
            let form = DispatcherForm::for_agent(&config, agent);
            let single = WorkerPool::single(agent);
            assert_eq!(form.worker_pool_enabled, Some(true));
            assert_eq!(form.codex_percent, Some(single.codex_percent.to_string()));
            assert_eq!(form.gemini_percent, Some(single.gemini_percent.to_string()));
            assert_eq!(form.redistribute, Some(true));
            assert_eq!(
                form.pause_unknown_usage,
                Some(agent == AgentKind::Codex),
                "{agent:?}"
            );
            let saved = form.apply(&config).unwrap();
            assert_eq!(saved.dispatch.worker_pool, Some(single));
            assert_eq!(saved.dispatch.effective_pool(AgentKind::ClaudeCode), single);
        }
        // A stored distribution wins over the AI settings' agent.
        let mut set = config.clone();
        set.dispatch.worker_pool = Some(WorkerPool {
            codex_percent: 20,
            gemini_percent: 30,
            ..WorkerPool::default()
        });
        let form = DispatcherForm::for_agent(&set, AgentKind::Codex);
        assert_eq!(
            (
                form.codex_percent.as_deref(),
                form.gemini_percent.as_deref()
            ),
            (Some("20"), Some("30"))
        );
    }

    /// Every agent takes its share (#963); Claude Code gets the rest, so two shares above 100
    /// are refused at Gemini CLI's field with the room that is left.
    #[test]
    fn gemini_takes_a_share_and_the_shares_fit_into_100() {
        let config = Config::default();
        let mut form = DispatcherForm::from_config(&config);
        assert_eq!(form.gemini_percent.as_deref(), Some("0"));
        form.worker_pool_enabled = Some(true);
        form.codex_percent = Some("30".into());
        form.gemini_percent = Some("20".into());
        let pool = form.apply(&config).unwrap().dispatch.worker_pool.unwrap();
        assert_eq!((pool.codex_percent, pool.gemini_percent), (30, 20));
        form.gemini_percent = Some("71".into());
        assert_eq!(
            form.apply(&config).unwrap_err(),
            vec![error(
                DispatchField::GeminiPercent,
                Problem::Range { min: 0, max: 70 }
            )]
        );
        // A client from before #963 sends no Gemini share: the stored one stays.
        form.gemini_percent = Some("20".into());
        let set = form.apply(&config).unwrap();
        form.gemini_percent = None;
        assert_eq!(
            form.apply(&set)
                .unwrap()
                .dispatch
                .worker_pool
                .unwrap()
                .gemini_percent,
            20
        );
    }

    /// The program path per agent (#963): set, cleared, and kept by a client that sends none.
    #[test]
    fn agent_programs_are_set_per_agent_and_kept_when_absent() {
        let config = Config::default();
        let mut form = DispatcherForm::from_config(&config);
        assert_eq!(form.claude_code_program.as_deref(), Some(""));
        form.codex_program = Some(" /opt/codex/bin/codex ".into());
        let set = form.apply(&config).unwrap();
        assert_eq!(set.dispatch.agent_programs.codex, "/opt/codex/bin/codex");
        assert_eq!(set.dispatch.configured_program(AgentKind::ClaudeCode), None);
        let mut legacy = DispatcherForm::from_config(&set);
        legacy.codex_program = None;
        assert_eq!(legacy.apply(&set).unwrap().dispatch, set.dispatch);
        legacy.codex_program = Some(String::new());
        assert!(
            legacy
                .apply(&set)
                .unwrap()
                .dispatch
                .agent_programs
                .is_empty()
        );
    }

    #[test]
    fn projects_folders_are_kept_unless_edited() {
        let mut config = Config::default();
        config.dispatch.projects_folders = vec!["~/code".into()];
        let mut form = DispatcherForm::from_config(&config);
        form.projects_folders = None;
        assert_eq!(
            form.apply(&config).unwrap().dispatch.projects_folders,
            ["~/code"]
        );
        form.projects_folders = Some(vec![" ~/src ".into(), String::new(), "~/src".into()]);
        assert_eq!(
            form.apply(&config).unwrap().dispatch.projects_folders,
            ["~/src"]
        );
        form.projects_folders = Some(Vec::new());
        assert!(
            form.apply(&config)
                .unwrap()
                .dispatch
                .projects_folders
                .is_empty()
        );
    }

    #[test]
    fn repo_merge_styles_override_and_reset() {
        let mut config = Config::default();
        config.set_merge_method("a", "o/r", Some(MergeMethod::Squash));
        let mut f = DispatcherForm::from_config(&config);
        assert_eq!(f.repo_merge_methods.len(), 1);
        assert_eq!(
            f.repo_merge_methods[0].merge_method,
            Some(MergeMethod::Squash)
        );
        let set = f.apply(&config).unwrap();
        assert_eq!(set.merge_style_for("a", "o/r").0, MergeMethod::Squash);
        f.repo_merge_methods[0].merge_method = None;
        let reset = f.apply(&set).unwrap();
        assert_eq!(
            reset.merge_style_for("a", "o/r"),
            (reset.dispatch.merge_method, false)
        );
        // An unknown repo with no method creates no rule.
        f.repo_merge_methods.push(RepoMergeMethod {
            account_id: "a".into(),
            repo: "o/other".into(),
            merge_method: None,
        });
        assert_eq!(f.apply(&reset).unwrap().repos.len(), 1);
    }

    #[test]
    fn applies_trimmed_values_and_dedupes_authors() {
        let mut f = form();
        f.max_workers = " 3 ".into();
        f.usage_threshold_percent = "75".into();
        f.clone_root = " ~/src ".into();
        f.trusted_authors = "Alice,\n bob  alice, ,carol".into();
        f.merge_method = MergeMethod::Rebase;
        let c = f.apply(&Config::default()).unwrap();
        assert_eq!(c.dispatch.max_workers, 3);
        assert_eq!(c.dispatch.usage_threshold_percent, 75);
        assert_eq!(c.dispatch.clone_root, "~/src");
        assert_eq!(c.dispatch.merge_method, MergeMethod::Rebase);
        assert_eq!(c.trusted_authors, ["Alice", "bob", "carol"]);
    }

    #[test]
    fn field_problems_table() {
        use DispatchField as F;
        type Case = (fn(&mut DispatcherForm), Vec<(F, Problem)>);
        let cases: Vec<Case> = vec![
            (
                |f| f.max_workers = "0".into(),
                vec![(F::MaxWorkers, Problem::AtLeast { min: 1 })],
            ),
            (
                |f| f.max_workers = "-1".into(),
                vec![(F::MaxWorkers, Problem::Number)],
            ),
            (
                |f| f.max_workers = "2.5".into(),
                vec![(F::MaxWorkers, Problem::Number)],
            ),
            (
                |f| f.max_workers = "99999999999".into(),
                vec![(F::MaxWorkers, Problem::Number)],
            ),
            (
                |f| f.max_workers = " ".into(),
                vec![(F::MaxWorkers, Problem::Empty)],
            ),
            (
                |f| f.usage_threshold_percent = "0".into(),
                vec![(
                    F::UsageThresholdPercent,
                    Problem::Range { min: 1, max: 100 },
                )],
            ),
            (
                |f| f.usage_threshold_percent = "101".into(),
                vec![(
                    F::UsageThresholdPercent,
                    Problem::Range { min: 1, max: 100 },
                )],
            ),
            (
                |f| f.clone_root = "  ".into(),
                vec![(F::CloneRoot, Problem::Empty)],
            ),
            (
                |f| f.worktree_root = "a\u{0}b".into(),
                vec![(F::WorktreeRoot, Problem::Control)],
            ),
            (
                |f| f.codex_program = Some("co\u{7}dex".into()),
                vec![(F::CodexProgram, Problem::Control)],
            ),
            (
                |f| f.trusted_authors = "ok, -evil".into(),
                vec![(
                    F::TrustedAuthors,
                    Problem::Login {
                        login: "-evil".into(),
                    },
                )],
            ),
            (
                |f| {
                    f.max_workers = "x".into();
                    f.clone_root = String::new();
                },
                vec![
                    (F::MaxWorkers, Problem::Number),
                    (F::CloneRoot, Problem::Empty),
                ],
            ),
            (|f| f.usage_threshold_percent = "100".into(), vec![]),
        ];
        for (edit, expected) in cases {
            let mut f = form();
            edit(&mut f);
            assert_eq!(problems(&f), expected, "{f:?}");
        }
    }

    #[test]
    fn hidden_invalid_settings_are_reported_not_saved() {
        let mut config = Config::default();
        config.dispatch.cores_per_worker = 0;
        let errors = form().apply(&config).unwrap_err();
        assert_eq!(errors[0].field, DispatchField::CoresPerWorker);
    }

    #[test]
    fn daemon_rejects_bad_logins_and_folders_on_load() {
        let mut config = Config {
            trusted_authors: vec!["a b".into()],
            ..Config::default()
        };
        assert!(config.validate().is_err());
        config.trusted_authors.clear();
        config.dispatch.clone_root = " ".into();
        assert_eq!(
            config.validate().unwrap_err(),
            "dispatch.clone_root must not be empty"
        );
    }

    #[test]
    fn problems_serialize_for_the_app() {
        let e = error(
            DispatchField::UsageThresholdPercent,
            Problem::Range { min: 1, max: 100 },
        );
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"field": "usage_threshold_percent", "problem": {"kind": "range", "min": 1, "max": 100}})
        );
        let methods = serde_json::to_value(MERGE_METHODS).unwrap();
        assert_eq!(
            methods,
            serde_json::json!(["fast-forward", "squash", "merge", "rebase"])
        );
    }
}
