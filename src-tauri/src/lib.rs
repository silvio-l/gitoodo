//! Tauri shell: registers plugins, tray and the typed commands; all logic lives in
//! `gitoodo_core`.

mod accounts;
mod activity;
mod agent;
mod agent_session;
mod answer;
mod app_badge;
mod app_dirs;
mod app_menu;
mod asks;
mod assistive;
mod automation;
mod autostart;
mod build_identity;
mod care_order;
mod chat;
mod checks;
mod clones;
mod commands;
mod copies;
mod desktop;
mod discovery;
mod dispatcher;
mod error;
mod feedback;
mod file_dialog;
mod frame;
#[cfg(target_os = "macos")]
mod frame_macos;
mod help_menu;
mod host_carry;
mod host_ci_runner;
mod host_files;
mod hosts;
mod human_control;
mod hygiene;
mod identity_files;
mod keychain;
mod remote;
pub use remote::askpass;
mod agent_spend;
mod findings;
mod forward;
mod interview_research;
mod labels;
mod launch_state;
mod limit_warnings;
mod login_start;
mod merge_blocks;
mod metrics;
mod mobile;
mod needs_actions;
mod notify;
#[cfg(target_os = "macos")]
mod notify_macos;
// Only macOS and MSIX report a click on a notification; elsewhere the click path is unused.
mod approvals;
mod inquiry;
mod memory;
#[cfg_attr(
    not(any(target_os = "macos", windows)),
    expect(dead_code, reason = "Linux notifications report no click")
)]
mod notify_target;
#[cfg(windows)]
mod notify_windows;
mod orchestrator;
mod orchestrator_chat;
mod orphans;
mod own_session;
#[cfg(windows)]
mod packaged;
mod permissions;
mod pickers;
mod pr_care;
mod process_language;
mod promises;
mod prompt_automations;
mod prompts;
mod quit;
mod rating;
mod readiness;
mod release_plan;
mod release_rules;
mod release_run;
mod release_session;
mod release_templates;
mod reminder;
mod reply;
mod repo_branches;
mod repo_browse;
mod repo_context;
mod repo_files;
mod repo_prepare;
mod repo_remove;
mod repo_renames;
mod repo_setup;
mod rights;
mod screenshot;
mod service_access;
mod setup;
mod skill;
mod skill_catalog;
mod skill_package;
mod stall_session;
mod start_view;
mod startup_failure;
mod steering;
mod support;
mod sync;
mod sync_state;
mod task_drop;
mod terminal_session;
#[cfg(feature = "test-access")]
mod test_access;
#[cfg(feature = "test-access")]
mod test_showcase;
#[cfg(feature = "test-access")]
mod test_showcase_dispatcher;
mod texts;
mod thread_cache;
mod token_permissions;
mod transfer;
mod tray;
#[cfg(any(target_os = "macos", test))]
mod tray_layers;
#[cfg(target_os = "macos")]
mod tray_macos;
mod trusted_activity;
#[cfg(not(feature = "store"))]
mod update;
mod usage;
mod version;
mod wake_devices;
mod window_mode;
mod window_size;
mod worker_account;
mod worker_create;
mod worker_logins;

pub use tray::show_counts;

use gitoodo_core::identity_migration::MigrationNotes;
use tauri::{Emitter as _, Manager as _, WindowEvent};
use tauri_plugin_global_shortcut::ShortcutState;

/// Event with a serialized [`error::CmdError`] for problems found while applying settings at
/// startup (for example a shortcut that another app already owns).
pub(crate) const EVENT_STARTUP_ERROR: &str = "startup-error";

/// Main window events: frame upkeep after resizing, closing back to the tray, popover blur.
fn on_window_event<R: tauri::Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    if window.label() == tray::MAIN_WINDOW && matches!(event, WindowEvent::Resized(_)) {
        frame::resized(window);
    }
    // A drop names the files that the new-task dialog may read (#1838).
    if window.label() == tray::MAIN_WINDOW
        && let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event
    {
        task_drop::remember(paths);
    }
    // Closing the window never quits: the app keeps running in the tray (`window_mode::close`).
    if window.label() == tray::MAIN_WINDOW
        && let WindowEvent::CloseRequested { api, .. } = event
    {
        api.prevent_close();
        usage::onboarding_paused(window.app_handle());
        window_mode::close(window.app_handle());
    }
    // Popover behaviour: leaving the window dismisses it (the detached window stays).
    if window.label() == tray::MAIN_WINDOW
        && matches!(event, WindowEvent::Focused(false))
        && !file_dialog::is_open()
        && let Some(main) = window.app_handle().get_webview_window(tray::MAIN_WINDOW)
    {
        // Keeps a size the user dragged before hiding.
        tray::hide_main(window.app_handle(), &main);
    }
}

/// The global shortcut plugin; a press toggles the panel.
fn shortcut_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                commands::on_shortcut(app);
            }
        })
        .build()
}

/// Plugins whose set depends on the platform and build type.
fn with_plugins<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    // Must be the first plugin so a second launch never gets further. Not in the Mac App Store
    // build: its socket lives in /tmp, which the sandbox denies; Launch Services keeps a bundled
    // app single there and sends a reopen event instead (handled in `on_run_event`).
    // A test instance with its own folders runs beside the others of its identifier (#1191).
    #[cfg(not(all(feature = "store", target_os = "macos")))]
    let builder = if app_dirs::isolated() {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
    };
    let builder = builder
        .manage(orchestrator_chat::ChatSlot::default())
        .manage(orchestrator_chat::ProposalSlot::default())
        .manage(agent::AgentSlot::default())
        .manage(clones::Clones::default())
        .manage(gitoodo_core::forge::candidates::CandidateCache::default())
        .manage(gitoodo_core::done::DoneCache::default())
        .manage(gitoodo_core::trusted_activity::ActivityCache::default())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_opener::init());
    // macOS posts through UNUserNotificationCenter itself (#131, `notify_macos`).
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(tauri_plugin_notification::init());
    // Store builds start at sign-in through the system's own mechanism (`autostart`).
    #[cfg(not(all(feature = "store", any(target_os = "macos", windows))))]
    let builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![login_start::AUTOSTART_ARG]),
    ));
    builder.plugin(tauri_plugin_dialog::init())
}

/// The stores the commands read, loaded from the app's config dir.
fn manage_stores(
    app: &tauri::App,
    dir: std::path::PathBuf,
    offset: time::UtcOffset,
) -> Result<(), Box<dyn std::error::Error>> {
    app.manage(chat::ChatState::load(dir.clone())?);
    app.manage(reminder::ReminderStore::load(dir.clone(), offset)?);
    app.manage(asks::AskCapStore::load(dir.clone())?);
    app.manage(rating::RatingStore::load(dir.clone())?);
    app.manage(support::SupportStore::load(dir.clone())?);
    app.manage(usage::UsageState::load(&dir));
    app.manage(feedback::FeedbackState::load(&dir));
    app.manage(mobile::MobileState::load(dir.clone())?);
    app.manage(sync::SyncHub::load(dir)?);
    app.manage(texts::TextsState::default());
    app.manage(token_permissions::Permissions::default());
    // Release steps that ran when the app stopped fail as interrupted, before anything runs.
    release_run::recover();
    app.manage(release_run::Confirmations::default());
    Ok(())
}

/// A regular app shows up in the accessibility API; the tray-only policy does not.
#[cfg(target_os = "macos")]
fn activation_policy() -> tauri::ActivationPolicy {
    if automation::enabled() {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    }
}

/// The one-time move from the former identifier (#595); nothing in the store build (its sandbox
/// container belongs to the identifier) and the test-access build (own identifier, shared
/// services). See `gitoodo_core::identity_migration`.
///
/// Then the state folder leaves `~/Library/Caches` (#2572, every build, the store build inside its
/// container): before anything reads it. See `gitoodo_core::state_migration`.
fn migrate_identity() -> MigrationNotes {
    let mut out = if cfg!(any(feature = "store", feature = "test-access")) {
        MigrationNotes::default()
    } else {
        gitoodo_core::identity_migration::migrate_app_here()
    };
    out.notes
        .extend(gitoodo_core::state_migration::migrate_here());
    out
}

/// Start-up: logging, window, state and stores, tray, first sync.
fn setup(
    app: &mut tauri::App,
    offset: time::UtcOffset,
    migrated: &MigrationNotes,
) -> Result<(), Box<dyn std::error::Error>> {
    // While the launch is handled: a start at sign-in may keep the window hidden.
    let at_login = login_start::detect();
    #[cfg(target_os = "macos")]
    app.set_activation_policy(activation_policy());
    // Logging first, so start-up problems are recorded; a missing log dir is not fatal.
    build_identity::init_logging(app.handle());
    for note in &migrated.notes {
        tracing::info!(event = "identity_migration", note = %note, "folders moved");
    }
    // Only once the notes are in the log file: a start stopped before shows them again (#1249).
    if !migrated.notes.is_empty() {
        gitoodo_core::logging::flush();
        migrated.mark_shown();
    }
    let dir = app_dirs::config_dir(app.handle())?;
    labels::CONFIG_WRITE.set_dir(dir.clone());
    // Before the window: it is created in the remembered size (fitted when it opens).
    let window_size = window_size::WindowSizeStore::load(dir.clone());
    let initial = window_size.stored();
    app.manage(window_size);
    let state = commands::AppState::load(dir.clone())?;
    // Devices the person wants running with Gitoodo (Wake-on-LAN), as early as possible.
    wake_devices::wake_at_start(dir.clone());
    // The regular window, or the panel docked to the tray icon when the user chose it.
    let docked = state.snapshot().docked;
    app.manage(window_mode::WindowModeState::load(dir.clone(), docked));
    // The window exists before the theme is applied, so its first paint already fits.
    frame::create_main(app.handle(), initial, !docked)?;
    #[cfg(feature = "test-access")]
    test_access::reset_home(&dir);
    // Before anything reads `orchestration.json`: this machine's name is written once (#750) and
    // the former worker program becomes Claude Code's own path (#963).
    hosts::migrate_local_name(&dir);
    // A worker distribution saved before it became the one setting names its lead agent in the
    // AI settings too.
    if let Ok(config) = labels::orchestration(&state)
        && let Err(err) = labels::sync_worker_lead(&state, &config)
    {
        tracing::warn!(event = "settings.worker_lead_failed", error = %err, "worker agent not synced");
    }
    // Before the services start: an app start never begins work by itself (emergency stop).
    human_control::apply_on_start(&dir);
    gitoodo_core::logging::apply_level_setting(state.snapshot().log_level);
    let errors = commands::apply_startup(app.handle(), &state);
    let s = state.snapshot();
    app.manage(state);
    #[cfg(feature = "test-access")]
    let accounts = test_access::accounts();
    #[cfg(not(feature = "test-access"))]
    let accounts = accounts::Accounts::production();
    #[cfg(feature = "test-access")]
    test_access::seed(&accounts, &app.state::<commands::AppState>());
    let secrets = accounts.secrets();
    app.manage(accounts);
    // Tokens stored before #594 move to the shared access group (or, without the service helper,
    // get the service access) once, without a keychain step.
    worker_logins::forget_setup_tokens(secrets.clone());
    service_access::spawn_grant(secrets, s.accounts.iter().map(|a| a.id.clone()).collect());
    manage_stores(app, dir, offset)?;
    tray::create(app.handle())?;
    app.manage(notify_target::PendingTarget::default());
    notify::handle_clicks(app.handle());
    human_control::spawn_alert_notifier(app.handle());
    app.manage(limit_warnings::LimitWarnings::default());
    limit_warnings::spawn(app.handle());
    feedback::start_retry_loop(app.handle());
    app.state::<sync::SyncHub>().start_all(app.handle());
    // The phone access listens again when a phone is paired (#1687); otherwise no port opens.
    mobile::start(app.handle());
    // Every start, so also the first one after an app update.
    token_permissions::check_all(app.handle());
    // Outdated service binaries are replaced, then the services follow the orchestrator switch
    // and the tray watches them (#529, #737).
    quit::spawn_launch(app.handle());
    usage::spawn(app.handle());
    // Skills and Agent Desktop stay current here and on the worker computers (#995).
    desktop::start_updates(app.handle());
    // The direct macOS build installs new releases itself (#1569).
    #[cfg(not(feature = "store"))]
    update::start_auto(app.handle());
    // Machines set up before their system was stored get it in the background.
    hosts::spawn_platform_fill(app.handle());
    // Scratch files a crashed run left in Gitoodo's temp root (#771), off the start-up path.
    std::thread::spawn(|| drop(gitoodo_core::hygiene::temp::sweep()));
    // Leftover worktrees of the person's own sessions (#991): clean ones go, others are listed.
    own_session::spawn_startup_pass(app.handle());
    let hidden = window_mode::start_hidden(
        docked,
        automation::enabled(),
        at_login,
        s.autostart && s.autostart_hidden,
    );
    finish_start(app.handle(), errors, hidden);
    Ok(())
}

/// Every command the frontend may invoke.
#[expect(
    clippy::too_many_lines,
    reason = "a flat list with one line per command; splitting it would only hide commands"
)]
fn command_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        commands::core_version,
        commands::get_startup_errors,
        build_identity::build_identity,
        build_identity::ad_hoc_build,
        build_identity::feedback_diagnostics,
        commands::suggested_shortcut,
        commands::get_settings,
        commands::get_worker_model_rules,
        commands::set_worker_model_rules,
        commands::default_settings,
        commands::save_settings,
        commands::set_autostart,
        commands::set_shortcut,
        commands::suspend_shortcut,
        commands::resume_shortcut,
        commands::open_url,
        commands::restart_app,
        commands::log_frontend_error,
        commands::log_link_shared,
        start_view::load_start_view,
        start_view::save_start_view,
        start_view::log_start_timings,
        usage::usage_consent,
        limit_warnings::limit_open_pending,
        usage::set_usage_consent,
        usage::track_usage,
        usage::usage_language,
        commands::open_log,
        commands::reveal_log,
        notify::notification_permission,
        notify::notification_status,
        notify::notify_attention,
        notify_target::take_notification_target,
        sync::sync_now,
        sync::refresh_repo_lists,
        sync::get_counts,
        sync::set_needs_you,
        sync::get_unseen,
        sync::mark_seen,
        sync::snooze_question,
        sync::unsnooze_question,
        sync::get_snapshots,
        sync::get_repo_progress,
        orchestrator::orchestrator_read_model,
        findings::apply_finding,
        metrics::overview_metrics,
        metrics::loop_metrics,
        metrics::activity_metrics,
        orchestrator::release_status,
        release_plan::release_membership,
        release_plan::release_cut,
        release_plan::release_create,
        release_plan::release_assign,
        release_plan::release_focus_admit,
        release_plan::set_release_focus,
        release_plan::set_release_focus_overflow,
        release_plan::release_remove_preview,
        release_plan::release_remove,
        release_plan::release_edit_view,
        release_plan::release_edit,
        version::version_config,
        version::version_config_validate,
        version::set_version_config,
        version::version_tag_prefix_suggestion,
        version::version_suggest,
        release_rules::release_rules,
        release_rules::release_rules_validate,
        release_rules::release_rule_templates,
        release_rules::set_release_rules,
        release_rules::release_suggestions,
        release_rules::release_suggestion_approve,
        release_rules::release_suggestion_dismiss,
        release_templates::release_templates,
        release_run::release_steps,
        release_run::release_steps_validate,
        release_run::set_release_steps,
        release_run::release_complete_preview,
        release_run::release_complete,
        release_run::release_runs,
        release_run::release_run_confirmation,
        release_run::release_run_retry,
        release_run::release_run_skip,
        release_run::release_run_resolve,
        release_run::release_run_check,
        release_run::release_run_discard,
        orchestrator_chat::orchestrator_chat_start,
        orchestrator_chat::orchestrator_chat_send,
        orchestrator_chat::orchestrator_chat_stop,
        orchestrator_chat::orchestrator_chat_proposal,
        orchestrator_chat::orchestrator_chat_proposal_apply,
        orchestrator_chat::orchestrator_chat_proposal_discard,
        agent::agent_status,
        agent::agent_list,
        agent::agent_models,
        agent::agent_chat_start,
        agent::agent_chat_send,
        agent::agent_chat_stop,
        agent::agent_parse_draft,
        dispatcher::dispatcher_workers,
        human_control::control_get,
        human_control::control_set_paused,
        human_control::control_set_merge_gate,
        human_control::activity_forge_writes,
        human_control::control_alerts,
        hygiene::hygiene_status,
        hygiene::hygiene_request,
        hygiene::storage_overview,
        hygiene::autoclean_act,
        hygiene::autoclean_safe_worktrees,
        hygiene::autoclean_set_safe_worktrees,
        hygiene::autoclean_repo_build_when_short,
        hygiene::autoclean_set_repo_build_when_short,
        hygiene::autoclean_reveal,
        dispatcher::dispatcher_status,
        dispatcher::queue_wait_metrics,
        dispatcher::dispatcher_recheck,
        dispatcher::dispatcher_recheck_tools,
        worker_logins::host_login_transfer_set,
        worker_logins::host_login_transfer_now,
        activity::service_activity,
        activity::service_history,
        setup::setup_status,
        setup::setup_install_service,
        setup::setup_service_action,
        setup::claude_login,
        setup::agent_login,
        setup::open_login_items,
        setup::setup_map_labels,
        setup::setup_create_labels,
        setup::setup_start_dispatcher,
        setup::setup_clone_repo,
        copies::copies_scan,
        copies::copies_suggest,
        copies::copies_space,
        copies::copies_repo_sizes,
        copies::copies_apply,
        copies::copies_move,
        clones::clones_start,
        clones::clones_status,
        clones::clones_cancel,
        setup::setup_set_local_path,
        setup::setup_local_copy,
        setup::setup_agents_md_status,
        setup::setup_write_agents_md,
        agent_session::agent_session_open,
        agent_session::agent_session_agents,
        agent_session::agent_session_default_template,
        own_session::agent_session_options,
        own_session::own_session_list,
        own_session::own_session_live,
        own_session::own_session_start,
        own_session::own_session_close,
        own_session::own_session_reconnect,
        own_session::own_session_cleanup,
        stall_session::stall_session_start,
        terminal_session::own_terminal_start,
        terminal_session::issue_terminal_start,
        release_session::release_session_start,
        release_session::release_session_task,
        release_session::set_release_session_task,
        readiness::repo_readiness,
        readiness::repo_readiness_fix,
        merge_blocks::merge_blocks,
        agent_spend::agent_spend,
        merge_blocks::merge_block_fix,
        merge_blocks::merge_block_retry,
        merge_blocks::merge_block_promise_rerun,
        merge_blocks::merge_block_promise_waive,
        repo_files::repo_files,
        repo_browse::repo_browse_root,
        repo_browse::repo_browse_list,
        repo_browse::repo_browse_read,
        repo_browse::repo_browse_save,
        repo_browse::repo_browse_create,
        repo_browse::repo_browse_delete,
        rights::token_rights_required,
        rights::repo_rights_check,
        worker_account::worker_accounts,
        worker_account::set_worker_account,
        worker_account::dismiss_worker_hint,
        worker_account::worker_stored_git_login,
        worker_account::check_worker_account,
        worker_create::worker_create_plan,
        worker_create::worker_create_review,
        worker_create::worker_create_run,
        worker_create::grant_worker_access,
        repo_prepare::prepare_repo,
        repo_setup::repo_setup_plan,
        repo_setup::repo_setup_apply,
        repo_setup::project_folder_check,
        repo_setup::project_folder_suggest,
        dispatcher::dispatcher_attach,
        dispatcher::dispatcher_input,
        dispatcher::dispatcher_paste_file,
        dispatcher::dispatcher_paste_paths,
        dispatcher::dispatcher_resize,
        dispatcher::dispatcher_detach,
        dispatcher::dispatcher_interactive,
        sync::get_sync_state,
        answer::answer_question,
        answer::get_answer_marks,
        mobile::get_mobile_status,
        mobile::set_mobile_status,
        mobile::start_mobile_pairing,
        mobile::cancel_mobile_pairing,
        mobile::remove_mobile_device,
        mobile::set_mobile_push,
        mobile::set_mobile_push_relay,
        mobile::set_mobile_remote,
        answer::post_comment,
        answer::close_issue,
        answer::set_task_item,
        answer::finish_task,
        answer::reopen_issue,
        answer::issue_comments,
        answer::issue_thread,
        answer::closed_items,
        answer::done_issues,
        labels::issue_labels,
        labels::set_issue_status,
        labels::change_issue_labels,
        labels::set_issue_priority,
        labels::set_issues_priority,
        labels::change_issues_labels,
        labels::priority_labels,
        needs_actions::resolve_need,
        labels::create_issue,
        labels::create_task,
        reply::reply_target,
        reply::reply_context,
        reply::reply_draft,
        reply::reply_post,
        reply::reply_mail_sent,
        reply::reply_open_mail,
        reply::reply_reminders,
        reply::reply_dismiss,
        inquiry::inquiry_read,
        inquiry::inquiry_draft,
        inquiry::inquiry_post,
        inquiry::inquiry_translate,
        labels::sort_bug_report,
        labels::idea_interview_round,
        labels::idea_interview_cancel,
        labels::planned_milestone,
        labels::activation_preview,
        labels::migrate_labels,
        labels::label_cleanup_access,
        labels::leftover_label_usage,
        labels::delete_leftover_labels,
        labels::repo_states,
        labels::set_repo_state,
        labels::adoption_preview,
        labels::adopt_repo,
        labels::repo_rules,
        labels::set_repo_rule,
        labels::repo_options,
        labels::set_repo_options,
        labels::set_repo_routes,
        labels::set_repo_worker_permissions,
        labels::set_repo_worker_follow_ups,
        labels::set_repo_triage,
        labels::set_repo_triage_backlog,
        labels::set_repo_triage_rules,
        labels::triage_status,
        labels::set_repo_follow_up_approval,
        labels::set_repo_worker_sub_agents,
        labels::set_repo_worker_mcp_servers,
        labels::set_repo_worktree_files,
        labels::repo_worktree_files_missing,
        labels::set_repo_checkout_files,
        labels::repo_checkout_files_survey,
        labels::repo_worktree_files_suggested,
        labels::set_repo_forge_language,
        labels::forge_locale,
        labels::repo_weights,
        labels::set_repo_weight,
        labels::set_repo_merge_method,
        forward::forward_candidates,
        forward::forward_question,
        pickers::forge_candidates,
        trusted_activity::quiet_trusted_authors,
        labels::repo_policy,
        labels::set_repo_policy,
        care_order::pull_care,
        care_order::set_pull_care,
        pr_care::house_rules,
        pr_care::house_rules_preview,
        pr_care::propose_house_rules,
        promises::repo_promises,
        repo_branches::repo_branches,
        repo_branches::set_repo_branches,
        approvals::approval_policy,
        approvals::approval_policy_preview,
        approvals::approval_observation,
        approvals::propose_approval_policy,
        labels::repo_pr_review,
        labels::set_repo_pr_review,
        labels::repo_pr_review_usage,
        labels::repo_pr_review_rerun,
        steering::park_worker,
        steering::stop_worker,
        steering::restart_worker,
        steering::instruct_worker,
        steering::hold_worker,
        steering::unhold_worker,
        steering::cancel_worker,
        steering::boost_issue,
        steering::unboost_issue,
        steering::approve_issue,
        orphans::reset_orphans,
        repo_remove::repo_remove_preview,
        repo_remove::remove_repos,
        repo_remove::undo_repo_removal,
        repo_remove::check_repo_delete,
        repo_remove::delete_repos_on_forge,
        repo_remove::remove_local_files,
        steering::pause_repo,
        steering::resume_repo,
        labels::dispatcher_settings,
        labels::save_dispatcher_settings,
        labels::trust_author,
        labels::untrust_author,
        prompt_automations::automations,
        memory::memory,
        memory::memory_inbox,
        wake_devices::wake_devices,
        wake_devices::wake_devices_save,
        wake_devices::wake_devices_scan,
        wake_devices::wake_device,
        repo_context::set_repo_context_optimization,
        repo_context::repo_context,
        repo_context::repository_instructions,
        repo_context::request_repo_context,
        repo_context::accept_context_proposal,
        repo_context::discard_context_proposal,
        repo_context::accept_context_merge,
        repo_context::discard_context_merge,
        prompts::prompt_library,
        prompts::prompt_save,
        prompts::prompt_delete,
        prompts::prompt_used,
        prompts::prompt_add_all,
        prompts::prompt_import_pick,
        prompts::prompt_export_save,
        hosts::hosts_list,
        hosts::hosts_wake,
        hosts::host_probe,
        hosts::host_add,
        hosts::host_install,
        hosts::host_desktop_permissions,
        hosts::host_version,
        discovery::discovery_known,
        discovery::discovery_search,
        discovery::discovery_cancel,
        hosts::host_remove,
        host_carry::host_carry_list,
        host_carry::host_carry_set,
        host_carry::host_carry_leaving,
        host_files::host_files_list,
        host_files::host_files_set,
        host_files::host_files_suggest,
        dispatcher::host_files_dismiss,
        hosts::local_host_rename,
        hosts::local_host_alias_add,
        hosts::local_host_alias_remove,
        hosts::host_max_workers_set,
        hosts::host_target_set,
        hosts::host_rename,
        hosts::host_alias_labels,
        hosts::host_alias_relabel,
        hosts::host_desktop_use_set,
        hosts::host_role_set,
        host_ci_runner::host_ci_runner_plan,
        host_ci_runner::host_ci_runner_install,
        host_ci_runner::host_ci_runner_status,
        host_ci_runner::host_ci_runner_remove,
        hosts::host_agents_set,
        hosts::host_agents_check,
        hosts::host_labels_scan,
        hosts::host_label_remove,
        remote::remote_scan,
        remote::remote_key_test,
        remote::remote_connect,
        accounts::resolve_base_url,
        accounts::check_token,
        accounts::add_account,
        accounts::list_accounts,
        accounts::ask_to_list,
        accounts::set_ask_to,
        accounts::remove_account,
        accounts::replace_token,
        token_permissions::get_permissions,
        token_permissions::recheck_permissions,
        accounts::list_repos,
        chat::get_chat_status,
        chat::set_chat_webhook,
        chat::clear_chat_webhook,
        chat::send_chat_test,
        texts::set_ui_texts,
        help_menu::set_help_menu,
        transfer::export_settings,
        transfer::preview_settings_import,
        transfer::import_settings,
        transfer::settings_backup_time,
        transfer::restore_settings_backup,
        transfer::accounts_needing_token,
        accounts::unlock_keychain,
        accounts::doctor_forges,
        service_access::classifier_poll_now,
        service_access::classifier_pass,
        service_access::classifier_poll_times,
        service_access::service_token_access,
        service_access::service_token_grant,
        file_dialog::choose_settings_export_file,
        file_dialog::choose_settings_import_file,
        file_dialog::choose_claude_dir,
        file_dialog::choose_folder,
        permissions::build_variant,
        #[cfg(not(feature = "store"))]
        update::check_for_updates,
        #[cfg(not(feature = "store"))]
        update::self_update_state,
        #[cfg(not(feature = "store"))]
        update::install_update,
        permissions::local_network_hint,
        permissions::open_system_settings,
        permissions::full_disk_access_status,
        desktop::desktop_status,
        desktop::desktop_install,
        desktop::desktop_access_check,
        desktop::desktop_permission_request,
        desktop::desktop_access_overview,
        desktop::skills_overview,
        desktop::skills_refresh,
        skill_catalog::skill_catalog,
        skill_catalog::install_skill_package,
        file_dialog::choose_skill_target,
        skill::skill_status,
        skill::install_skill,
        skill::agents_md_section,
        skill::skill_folder_known,
        skill::skill_install_command,
        skill::remove_skill,
        rating::rating_decline,
        rating::rating_status,
        rating::set_ui_calm,
        rating::open_store_review,
        asks::claim_support_ask,
        asks::claim_review,
        feedback::feedback_submit,
        feedback::feedback_status,
        feedback::feedback_attach_image,
        feedback::feedback_attach_file,
        task_drop::dropped_files,
        task_drop::dropped_file_read,
        feedback::feedback_pending_attachments,
        screenshot::screenshot_supported,
        screenshot::screenshot_capture,
        support::get_support_state,
        support::save_support_state,
        window_size::reset_window_size,
        assistive::assistive_tech_active,
        window_mode::detach_window,
        window_mode::onboarding_window,
        window_mode::finish_onboarding_window,
        window_mode::attach_window,
        window_mode::get_window_mode,
        quit::quit_app,
        quit::quit_saved,
        quit::quit_hold,
        quit::quit_stay,
        quit::service_processes,
        launch_state::launch_state,
        process_language::system_languages,
    ]
}

/// Builds and runs the app.
///
/// # Errors
/// Returns the Tauri error when the runtime cannot start.
pub fn run() -> tauri::Result<()> {
    // The test build's folders follow its test profile, before any of them is resolved (#1191).
    #[cfg(feature = "test-access")]
    gitoodo_core::paths::honour_test_profile();
    // Read while the process is still single-threaded; the platform call is unsound otherwise.
    let offset = reminder::local_offset();
    // Before Tauri resolves a folder or the webview opens its data: the one-time move from the
    // former identifier (#595). The log starts in `setup`, so the notes are written there.
    let migrated = migrate_identity();
    // Before AppKit and the webview read the preferred languages: the open panel's own buttons
    // follow the app language (#1121).
    process_language::apply_at_start();
    // Worker machines must run the CLI this app installs there, not the app binary: its hash is
    // the build they are compared with (measured on the first handshake).
    gitoodo_core::build_id::compare_with_file(orchestrator::cli().ok());
    // The Codex model list last read from the CLI, so every start's model choice follows it.
    gitoodo_core::agent::catalog::warm();
    with_plugins(tauri::Builder::default())
        .plugin(shortcut_plugin())
        .on_window_event(on_window_event)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            help_menu::on_menu_event(app, id);
            app_menu::on_menu_event(app, id);
        })
        .setup(move |app| {
            // A failed start-up says why in a native dialog instead of quitting silently.
            setup(app, offset, &migrated)
                .inspect_err(|err| startup_failure::report(app.handle(), err.as_ref()))
        })
        .invoke_handler(command_handler())
        .build(tauri::generate_context!())?
        .run(on_run_event);
    Ok(())
}

/// Last start-up step: opens the window unless the start keeps it hidden (`hidden`) and reports
/// the start-up errors.
fn finish_start(app: &tauri::AppHandle, errors: Vec<error::CmdError>, hidden: bool) {
    window_mode::open_at_start(app, hidden);
    // Kept first: the window may load after the events, then it asks for them (#1218).
    app.manage(commands::StartupErrors::default());
    app.state::<commands::StartupErrors>().keep(&errors);
    for err in errors {
        app.emit(EVENT_STARTUP_ERROR, err).ok();
    }
}

/// A second launch of the bundled app (Finder, Spotlight, Login Items) shows the main window.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    #[cfg(target_os = "macos")]
    if let tauri::RunEvent::Reopen { .. } = event {
        tray::show_main(app);
    }
    // Any way of quitting (Cmd+Q, system shutdown) keeps the size and frame the user dragged.
    if matches!(
        event,
        tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
    ) {
        window_mode::save_before_quit(app);
        if let Some(usage) = app.try_state::<usage::UsageState>() {
            usage.persist();
        }
    }
    // No stale number on the Dock, task bar or launcher icon once the app is gone (#2092); not
    // on `ExitRequested`, which a running service may still turn down.
    if matches!(event, tauri::RunEvent::Exit) {
        app_badge::clear(app);
    }
}
