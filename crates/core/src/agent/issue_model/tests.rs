use super::*;

fn labels(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).into()).collect()
}
fn choose(kind: AgentKind, rules: &Rules, tags: &[&str]) -> Choice {
    select(
        kind,
        super::super::recommended(kind, AgentStep::Orchestrator),
        Some(rules),
        &labels(tags),
        &crate::triage::plan::models(kind),
    )
}

#[test]
fn inherited_settings_follow_the_makers_advice_per_size() {
    use crate::triage::output::Size;
    for enabled in [false, true] {
        let mut ai = crate::store::settings::AiConfig::default();
        ai.triage.small_task_model = enabled;
        for kind in AgentKind::ALL {
            for worker in crate::triage::plan::models(kind) {
                ai.models.workers = serde_json::from_value(serde_json::json!({
                    "claude_code": worker, "codex": worker, "gemini": worker, "antigravity": worker
                }))
                .unwrap();
                let worker =
                    super::super::worker::model_for(kind, &ai.models, AgentStep::Orchestrator)
                        .unwrap();
                let table = ai.worker_model_rules();
                let offered = crate::triage::plan::models(kind);
                let advised = |size| {
                    enabled
                        .then(|| {
                            crate::triage::plan::sized_worker_model(kind, &worker, size, &offered)
                        })
                        .flatten()
                        .unwrap_or_else(|| worker.clone())
                };
                for (tags, expected) in [
                    (vec![], worker.clone()),
                    (vec!["size:s"], advised(Size::S)),
                    (vec!["size:m"], advised(Size::M)),
                    (vec!["size:l"], worker.clone()),
                ] {
                    let picked = select(
                        kind,
                        Some(&worker),
                        table.get(kind),
                        &labels(&tags),
                        &offered,
                    );
                    assert_eq!(
                        picked.model.as_deref(),
                        Some(expected.as_str()),
                        "{kind:?}, {worker}, {tags:?}"
                    );
                }
            }
        }
    }
    // The everyday case: Opus as the worker model.
    let ai = crate::store::settings::AiConfig::default();
    let claude = ai.worker_model_rules().claude_code;
    assert_eq!(
        (
            claude.size_s.as_str(),
            claude.size_m.as_str(),
            claude.size_l.as_str()
        ),
        ("sonnet", "sonnet", "")
    );
}

#[test]
fn size_and_kind_use_the_strongest_match() {
    let rules = Rules {
        size_s: "sonnet".into(),
        size_l: "opus".into(),
        ui: "opus".into(),
        ..Rules::default()
    };
    for (tags, expected) in [
        (&["size:s"][..], "sonnet"),
        (&["size:l"][..], "opus"),
        (&["size:s", "area:ui"][..], "opus"),
        (&["size:s", "ui"][..], "opus"),
        (&["size:s", "area/UI"][..], "opus"),
    ] {
        let choice = choose(AgentKind::ClaudeCode, &rules, tags);
        assert_eq!(choice.model.as_deref(), Some(expected));
        assert!(matches!(choice.rule, Rule::Table { .. }));
    }
    let a = choose(AgentKind::ClaudeCode, &rules, &["area:ui", "size:s"]);
    let b = choose(AgentKind::ClaudeCode, &rules, &["size:s", "area:ui"]);
    assert_eq!(a, b);
}

#[test]
fn docs_use_existing_type_recognition_without_an_area_docs_label() {
    let rules = Rules {
        docs: "haiku".into(),
        ..Rules::default()
    };
    for tag in [
        "docs",
        "documentation",
        "type:docs",
        "typ:doku",
        "kind/docs",
    ] {
        assert_eq!(
            choose(AgentKind::ClaudeCode, &rules, &[tag])
                .model
                .as_deref(),
            Some("haiku")
        );
    }
    assert_eq!(
        choose(AgentKind::ClaudeCode, &rules, &["area:docs"]).rule,
        Rule::Default
    );
}

#[test]
fn overrides_win_and_unavailable_values_fall_back_with_their_source() {
    let rules = Rules {
        size_s: "sonnet".into(),
        ui: "retired".into(),
        ..Rules::default()
    };
    let choice = choose(
        AgentKind::ClaudeCode,
        &rules,
        &["size:s", "area:ui", "model:haiku"],
    );
    assert_eq!(choice.model.as_deref(), Some("haiku"));
    assert!(matches!(choice.rule, Rule::Label { .. }));
    for tags in [
        &["size:s", "area:ui"][..],
        &["size:s", "model:missing"][..],
        &["model:"][..],
    ] {
        let choice = choose(AgentKind::ClaudeCode, &rules, tags);
        assert_eq!(choice.model.as_deref(), Some("opus"));
        assert_eq!(
            choice.fallback.unwrap().reason,
            "unknown_or_unavailable_model"
        );
    }
}

#[test]
fn empty_rows_and_absent_properties_use_the_worker_model() {
    for tags in [&[][..], &["size:m"][..], &["area:ui"][..]] {
        let choice = choose(AgentKind::ClaudeCode, &Rules::default(), tags);
        assert_eq!(choice.rule, Rule::Default);
        assert_eq!(choice.model.as_deref(), Some("opus"));
    }
}

#[test]
fn codex_tiers_win_over_list_order_and_support_short_names() {
    let offered = labels(&["gpt-6.2-sol", "gpt-6.2-astra", "gpt-6.1-terra"]);
    let rules = Rules {
        size_s: "sol".into(),
        ui: "astra".into(),
        ..Rules::default()
    };
    let choice = select(
        AgentKind::Codex,
        Some("gpt-6.1-terra"),
        Some(&rules),
        &labels(&["size:s", "area:ui"]),
        &offered,
    );
    assert_eq!(choice.model.as_deref(), Some("gpt-6.2-astra"));
    let exact = select(
        AgentKind::Codex,
        None,
        Some(&rules),
        &labels(&["model:gpt-6.1-terra"]),
        &offered,
    );
    assert_eq!(exact.model.as_deref(), Some("gpt-6.1-terra"));
    let retired = select(
        AgentKind::Codex,
        Some("gpt-6.2-astra"),
        Some(&rules),
        &labels(&["model:gpt-6-sol"]),
        &offered,
    );
    assert!(retired.fallback.is_some());
}

#[test]
fn gemini_and_antigravity_use_their_own_models() {
    let rules = Rules {
        size_s: "flash-lite".into(),
        ui: "flash".into(),
        ..Rules::default()
    };
    assert_eq!(
        choose(AgentKind::Gemini, &rules, &["size:s", "area:ui"])
            .model
            .as_deref(),
        Some("flash")
    );
    let rules = Rules {
        size_s: super::super::model::ANTIGRAVITY_FAST.into(),
        ui: super::super::model::ANTIGRAVITY_STRONG.into(),
        ..Rules::default()
    };
    assert_eq!(
        choose(AgentKind::Antigravity, &rules, &["size:s", "area:ui"])
            .model
            .as_deref(),
        Some(super::super::model::ANTIGRAVITY_STRONG)
    );
    assert!(
        choose(AgentKind::Antigravity, &rules, &["model:opus"])
            .model
            .unwrap()
            .starts_with("claude-opus-")
    );
}

#[test]
fn settings_and_session_choice_round_trip() {
    let old: crate::store::settings::AiConfig =
        serde_json::from_str(r#"{"triage":{"small_task_model":false}}"#).unwrap();
    assert_eq!(old.worker_model_rules(), Table::default());
    let ai = crate::store::settings::AiConfig {
        worker_model_rules: Some(Table::default()),
        ..Default::default()
    };
    let restored: crate::store::settings::AiConfig =
        serde_json::from_str(&serde_json::to_string(&ai).unwrap()).unwrap();
    assert_eq!(restored.worker_model_rules(), Table::default());
    let mut choice = choose(AgentKind::ClaudeCode, &Rules::default(), &["model:haiku"]);
    let mut env = vec![("OTHER".into(), "keep".into())];
    choice.write_env(&mut env);
    choice.fall_back(Some("opus".into()), "refused");
    choice.write_env(&mut env);
    assert_eq!(Choice::from_env(&env), Some(choice));
    assert_eq!(env.len(), 2);
}

#[test]
fn exact_ids_of_alias_providers_are_checked_at_launch_or_against_an_actual_list() {
    for (kind, id) in [
        (AgentKind::ClaudeCode, "claude-sonnet-5-5"),
        (AgentKind::Gemini, "gemini-3-pro"),
    ] {
        let choice = choose(kind, &Rules::default(), &[&format!("model:{id}")]);
        assert_eq!(choice.model.as_deref(), Some(id));
        let retired = select(
            kind,
            Some("worker"),
            Some(&Rules::default()),
            &labels(&[&format!("model:{id}")]),
            &labels(&["other-99"]),
        );
        assert_eq!(retired.model.as_deref(), Some("worker"));
        assert!(retired.fallback.is_some());
    }
    assert!(
        choose(
            AgentKind::ClaudeCode,
            &Rules::default(),
            &["model:claude-opus-nonsense"]
        )
        .fallback
        .is_some()
    );
}

#[test]
fn antigravity_effort_is_ordered_within_its_model_family() {
    let rules = Rules {
        size_s: "gemini-4-neon-high".into(),
        ui: "gemini-4-neon-xhigh".into(),
        ..Rules::default()
    };
    assert_eq!(
        choose(AgentKind::Antigravity, &rules, &["size:s", "area:ui"])
            .model
            .as_deref(),
        Some("gemini-4-neon-xhigh")
    );
}

#[test]
fn exact_gemini_ids_keep_flash_lite_below_flash() {
    let offered = labels(&["gemini-3-flash-lite", "gemini-3-flash", "gemini-3-pro"]);
    let rules = Rules {
        size_s: offered[0].clone(),
        ui: offered[1].clone(),
        ..Rules::default()
    };
    let choice = select(
        AgentKind::Gemini,
        Some("pro"),
        Some(&rules),
        &labels(&["size:s", "area:ui"]),
        &offered,
    );
    assert_eq!(choice.model.as_deref(), Some("gemini-3-flash"));
}

#[test]
fn saved_table_survives_the_settings_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = crate::store::settings::Settings::default();
    let mut table = settings.ai.worker_model_rules();
    table.claude_code.size_l = "opus".into();
    table.claude_code.docs = "haiku".into();
    settings.ai.worker_model_rules = Some(table.clone());
    crate::store::save_settings(dir.path(), &settings).unwrap();
    let read = crate::store::load_settings(dir.path()).unwrap().settings;
    assert_eq!(read.ai.worker_model_rules(), table);
}

#[test]
fn flash_alias_falls_back_when_only_flash_lite_is_offered_alongside_pro() {
    let choice = select(
        AgentKind::Gemini,
        Some("gemini-3-pro"),
        Some(&Rules::default()),
        &labels(&["model:flash"]),
        &labels(&["gemini-3-flash-lite", "gemini-3-pro"]),
    );
    assert_eq!(choice.model.as_deref(), Some("gemini-3-pro"));
    assert_eq!(
        choice.fallback.unwrap().reason,
        "unknown_or_unavailable_model"
    );
}

#[test]
fn claude_minor_version_breaks_ties_between_matching_rows() {
    for (size, ui) in [("5-6", "5-10"), ("5-10", "5-6")] {
        let rules = Rules {
            size_s: format!("claude-sonnet-{size}"),
            ui: format!("claude-sonnet-{ui}"),
            ..Rules::default()
        };
        let choice = choose(AgentKind::ClaudeCode, &rules, &["size:s", "area:ui"]);
        assert_eq!(choice.model.as_deref(), Some("claude-sonnet-5-10"));
    }
}
