//! Core logic of Gitoodo (app and orchestrator): forge adapters, settings store, sync and secrets.
//! Kept free of Tauri so it can be tested on any host.

pub mod activity;
pub mod addressee;
pub mod agent;
pub mod agent_desktop;
pub mod agent_session;
pub mod agent_spend;
pub mod alerts;
pub mod answer;
pub mod answer_lock;
pub mod antigravity_usage;
pub mod approvals;
pub mod asks;
pub mod authorship;
pub mod autoclean;
pub mod automations;
pub mod branch_replace;
pub mod bug_report;
mod bug_report_texts;
pub mod build_id;
pub mod care_order;
pub mod carry;
pub mod chat;
pub mod checkout_files;
pub mod checkouts;
pub mod ci_runner;
pub mod ci_template;
pub mod claude_oauth;
pub mod cli_install;
pub mod codex_usage;
pub mod codex_web;
pub mod control;
pub mod desktop_access;
pub mod desktop_explain;
pub mod desktop_explain_texts;
pub mod desktop_move;
pub mod desktop_rollout;
pub mod desktop_session;
pub mod desktop_tidy;
pub mod desktop_turn;
pub mod desktop_wait;
pub mod device_names;
pub mod dialog_question;
mod dialog_question_texts;
pub mod digits;
pub mod discovery;
pub mod dispatcher_client;
pub mod dispatcher_rpc;
pub mod done;
pub mod emergency_stop;
pub mod failed_checks;
pub mod feedback;
pub mod flaky;
pub mod forge;
pub mod forge_language;
pub mod forge_log;
pub mod forward;
pub mod full_disk_access;
pub mod gemini_quota;
pub mod gitlab_ci;
pub mod gui_session;
pub mod host_checks;
pub mod host_program;
pub mod host_wait;
pub mod human_task;
pub mod hygiene;
pub mod idea_interview;
pub mod identity_migration;
pub mod inputs;
pub mod isolation;
pub mod keep_awake;
pub mod keychain_guard;
pub mod knowledge;
pub mod label_cleanup;
pub mod labels;
pub mod lan_relay;
pub mod last_address;
pub mod lenient;
pub mod links;
pub mod local_network_loss;
pub mod log_audit;
pub mod logging;
pub mod login_items;
pub mod machine_tools;
pub mod memory;
pub mod merge_block;
pub mod metrics;
pub mod mobile;
pub mod model;
pub mod note;
pub mod orchestration;
pub mod orchestrator_chat;
pub mod own_session;
pub mod paths;
pub mod pr_care;
mod pr_care_texts;
pub mod pr_review;
pub mod project_folder;
pub mod promises;
pub mod prompts;
pub mod question;
pub mod question_render;
pub mod question_retract;
pub mod queue;
pub mod rating;
pub mod readiness;
pub mod rejoin;
pub mod reminder;
pub mod remote_build;
pub mod remote_machine;
pub mod remote_version;
pub mod reply;
pub mod repo_branches;
pub mod repo_browse;
pub mod repo_clone;
pub mod repo_context;
pub mod repo_profile;
pub mod repo_remove;
pub mod repo_rename;
pub mod repo_rename_local;
pub mod repo_setup;
pub mod repo_snapshot;
pub mod repository_instructions;
pub mod resolver;
pub mod resolver_close;
pub mod resource_wait;
pub mod review_feedback;
mod review_texts;
pub mod satellite_client;
pub mod satellite_copy;
pub mod satellite_files;
pub mod satellite_host;
pub mod satellite_update;
pub mod secrets;
pub mod self_update;
pub mod service_control;
pub mod service_credentials;
pub mod service_install;
pub mod service_launcher;
pub mod service_rpc;
pub mod session_git;
pub mod ssh_failure;
pub mod stale;
pub mod stall;
pub mod stall_solve;
pub mod state_migration;
pub mod status;
pub mod step_status;
pub mod store;
pub mod store_install;
pub mod sync;
pub mod system_slots;
pub mod task_files;
pub mod task_title;
pub mod test_run;
pub mod token_git;
pub mod triage;
pub mod trusted_activity;
pub mod turn_signs;
pub mod update;
pub mod usage;
pub mod usage_warnings;
pub mod wake_devices;
pub mod wake_on_lan;
pub mod watchdog;
pub mod work_key;
pub mod worker_host_client;
pub mod worker_pr;
pub mod worker_setup;

/// Version of the core crate, shown in the settings "About" section.
#[must_use]
pub const fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_manifest() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}

pub mod skill_package;

#[cfg(test)]
mod property_tests;
