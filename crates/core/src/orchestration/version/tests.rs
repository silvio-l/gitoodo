use super::*;
use time::macros::date;

const TODAY: Date = date!(2026 - 11 - 19);

fn closed(title: &str) -> Milestone {
    Milestone {
        id: 1,
        title: title.into(),
        open: false,
        ..Milestone::default()
    }
}

fn open(title: &str) -> Milestone {
    Milestone {
        open: true,
        ..closed(title)
    }
}

fn issue(
    number: u64,
    labels: &[&str],
    issue_type: Option<&str>,
    config: &VersionConfig,
) -> ReleaseIssue {
    let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
    let found = issue_raise(config, &labels, issue_type);
    ReleaseIssue {
        number,
        title: format!("Issue {number}"),
        labels,
        issue_type: issue_type.map(str::to_owned),
        open: true,
        raise: found.unwrap_or(config.default_part),
        matched: found.is_some(),
    }
}

fn scheme(scheme: Scheme) -> VersionConfig {
    VersionConfig {
        scheme,
        ..VersionConfig::default()
    }
}

fn calendar(pattern: &str) -> VersionConfig {
    scheme(Scheme::Calendar {
        pattern: pattern.into(),
    })
}

fn pattern(pattern: &str) -> VersionConfig {
    scheme(Scheme::Pattern {
        pattern: pattern.into(),
    })
}

/// The suggestion for a release with issues of these labels, after these milestones and tags.
fn suggest_for(
    config: &VersionConfig,
    labels: &[&[&str]],
    milestones: &[Milestone],
    tags: &[&str],
) -> Result<Suggestion, VersionFailure> {
    let issues = labels
        .iter()
        .enumerate()
        .map(|(i, l)| issue(u64::try_from(i).unwrap() + 10, l, None, config))
        .collect();
    let tags: Vec<String> = tags.iter().map(|t| (*t).to_owned()).collect();
    match plan(config, issues, milestones, Some(&tags), TODAY)? {
        Planned::Ready(s) => Ok(s),
        Planned::Script { .. } => panic!("no script here"),
    }
}

fn next(
    config: &VersionConfig,
    labels: &[&[&str]],
    milestones: &[Milestone],
    tags: &[&str],
) -> String {
    suggest_for(config, labels, milestones, tags)
        .unwrap()
        .version
}

// ---------------------------------------------------------------------------------------------
// Schemes
// ---------------------------------------------------------------------------------------------

#[test]
fn semver_raises_the_highest_part_and_keeps_the_prefix() {
    let c = VersionConfig::default();
    let last = [closed("v1.4.2")];
    assert_eq!(next(&c, &[&["bug"]], &last, &[]), "v1.4.3");
    assert_eq!(next(&c, &[&["bug"], &["feature"]], &last, &[]), "v1.5.0");
    assert_eq!(
        next(&c, &[&["bug"], &["feature"], &["breaking"]], &last, &[]),
        "v2.0.0"
    );
    // No prefix stays without one; a word stays; a short version reads as x.y.0.
    assert_eq!(next(&c, &[&["feature"]], &[closed("1.4.2")], &[]), "1.5.0");
    assert_eq!(
        next(&c, &[&["bug"]], &[closed("Release 2.1")], &[]),
        "Release 2.1.1"
    );
    assert_eq!(next(&c, &[&["feature"]], &[closed("v3")], &[]), "v3.1.0");
    // A fourth number is a fix of that release: it orders, the next counts up from 1.2.3.
    assert_eq!(next(&c, &[&["bug"]], &[closed("1.2.3.4")], &[]), "1.2.4");
    assert_eq!(
        next(
            &c,
            &[&["feature"]],
            &[closed("1.2.3"), closed("1.2.3.4")],
            &[]
        ),
        "1.3.0"
    );
    assert_eq!(
        next(&c, &[&["bug"]], &[closed("1.2.3.4"), closed("1.2.4")], &[]),
        "1.2.5"
    );
    // Five numbers are no version of this scheme; nothing before: plain numbers, no `v`.
    assert_eq!(next(&c, &[&["bug"]], &[closed("1.2.3.4.5")], &[]), "0.1.0");
}

#[test]
fn the_reason_names_the_issues() {
    let c = VersionConfig::default();
    let s = suggest_for(
        &c,
        &[&["bug"], &["feature"], &[], &["enhancement"]],
        &[closed("v1.4.2")],
        &[],
    )
    .unwrap();
    assert_eq!(s.raise, Part::Minor);
    assert_eq!(s.because, vec![11, 13]);
    assert_eq!(s.summary, "minor because of #11, #13");
    assert_eq!(s.issues, 4);
    assert_eq!(s.scheme, "semver");
    assert_eq!(
        s.last,
        Some(LastVersion {
            version: "v1.4.2".into(),
            origin: Origin::Milestone
        })
    );
    assert!(s.tags_read);
    assert_eq!(
        render(&s),
        "v1.5.0 (minor because of #11, #13; last v1.4.2 from a closed milestone)"
    );
    // Without any rule matching, the default part and no issue named.
    let s = suggest_for(&c, &[&[], &["docs"]], &[closed("v1.4.2")], &[]).unwrap();
    assert_eq!(
        (s.version.as_str(), s.summary.as_str()),
        ("v1.4.3", "patch, no issue asks for more")
    );
    assert!(s.because.is_empty());
    // An empty release still moves on.
    let s = suggest_for(&c, &[], &[closed("v1.4.2")], &[]).unwrap();
    assert_eq!(s.version, "v1.4.3");
    // A long list is cut.
    let many: Vec<&[&str]> = (0..12).map(|_| &["bug"][..]).collect();
    let s = suggest_for(&c, &many, &[closed("v1.0.0")], &[]).unwrap();
    assert!(s.summary.ends_with("#19 and 2 more"), "{}", s.summary);
}

#[test]
fn before_one_a_breaking_change_raises_the_minor_part() {
    let c = VersionConfig::default();
    let s = suggest_for(&c, &[&["breaking"], &["bug"]], &[closed("v0.4.2")], &[]).unwrap();
    assert_eq!(s.version, "v0.5.0");
    assert_eq!(s.raise, Part::Major);
    assert_eq!(
        s.basis,
        Basis::Raised {
            part: Part::Major,
            applied: Part::Minor,
            issues: vec![10],
            below_one: true
        }
    );
    assert!(s.summary.contains("before 1.0"), "{}", s.summary);
    // Minor and patch stay as they are below 1.0; 1.0 is never suggested by itself.
    assert_eq!(
        next(&c, &[&["feature"]], &[closed("v0.4.2")], &[]),
        "v0.5.0"
    );
    assert_eq!(next(&c, &[&["bug"]], &[closed("v0.4.2")], &[]), "v0.4.3");
    assert_eq!(
        next(&c, &[&["breaking"]], &[closed("v0.9.9")], &[]),
        "v0.10.0"
    );
    // From 1.0 on a breaking change raises the major part.
    assert_eq!(
        next(&c, &[&["breaking"]], &[closed("v1.0.0")], &[]),
        "v2.0.0"
    );
}

#[test]
fn calendar_versions_follow_today() {
    let after = [closed("2026.10.3")];
    assert_eq!(
        next(&calendar("YYYY.MM.N"), &[&["breaking"]], &after, &[]),
        "2026.11.0"
    );
    assert_eq!(
        next(&calendar("YYYY.MM.N"), &[], &[closed("2026.11.0")], &[]),
        "2026.11.1"
    );
    assert_eq!(
        next(
            &calendar("YYYY.MM.N"),
            &[],
            &[closed("2026.11.4"), closed("2026.11.12")],
            &[]
        ),
        "2026.11.13"
    );
    assert_eq!(
        next(&calendar("YYYY.MM"), &[], &[closed("2026.10")], &[]),
        "2026.11"
    );
    assert_eq!(
        next(&calendar("YY.M.N"), &[], &[closed("26.11.0")], &[]),
        "26.11.1"
    );
    assert_eq!(
        next(&calendar("vYYYY.MM.DD"), &[], &[closed("v2026.11.18")], &[]),
        "v2026.11.19"
    );
    assert_eq!(
        next(&calendar("YYYY.N"), &[], &[closed("2026.7")], &[]),
        "2026.8"
    );
    assert_eq!(
        next(&calendar("YYYY.N"), &[], &[closed("2025.7")], &[]),
        "2026.0"
    );
    let s = suggest_for(&calendar("YYYY.MM.N"), &[], &[closed("2026.11.0")], &[]).unwrap();
    assert_eq!(
        (s.basis, s.summary.as_str()),
        (Basis::Calendar { same_period: true }, "next in this period")
    );
    // Twice in a period without a counter, or a last version in the future: an error, no guess.
    let twice = suggest_for(&calendar("YYYY.MM"), &[], &[closed("2026.11")], &[]).unwrap_err();
    assert!(
        matches!(&twice, VersionFailure::Conflict { message } if message.contains("counter")),
        "{twice:?}"
    );
    let future = suggest_for(&calendar("YYYY.MM.N"), &[], &[closed("2026.12.0")], &[]).unwrap_err();
    assert!(matches!(future, VersionFailure::Conflict { .. }));
    // Versions of another form do not count: SemVer milestones are no calendar releases.
    assert_eq!(
        next(&calendar("YYYY.MM.N"), &[], &[closed("v1.4.2")], &[]),
        "2026.11.0"
    );
    assert_eq!(
        next(&calendar("YYYY.MM.N"), &[], &[closed("2026.13.0")], &[]),
        "2026.11.0"
    );
}

#[test]
fn build_numbers_count_up() {
    let c = scheme(Scheme::Build);
    assert_eq!(next(&c, &[&["breaking"]], &[closed("41")], &[]), "42");
    assert_eq!(
        next(&c, &[], &[closed("build 41"), closed("build 9")], &[]),
        "build 42"
    );
    assert_eq!(next(&c, &[], &[closed("v1.2.0")], &[]), "1");
    let s = suggest_for(&c, &[], &[closed("41")], &[]).unwrap();
    assert_eq!(
        (s.basis, s.summary.as_str()),
        (Basis::Counted, "next build number")
    );
}

#[test]
fn free_patterns() {
    let v = pattern("v{major}.{minor}.{patch}");
    assert_eq!(
        next(&v, &[&["feature"]], &[closed("v2.3.4")], &[]),
        "v2.4.0"
    );
    // The pattern is strict: another prefix is another form.
    assert_eq!(next(&v, &[&["feature"]], &[closed("2.3.4")], &[]), "v0.1.0");
    let release = pattern("release-{major}.{minor}");
    assert_eq!(
        next(&release, &[&["bug"]], &[closed("release-2.3")], &[]),
        "release-2.4"
    );
    let s = suggest_for(&release, &[&["bug"]], &[closed("release-2.3")], &[]).unwrap();
    assert_eq!(
        s.summary,
        "minor because of #10 (the pattern has no patch part)"
    );
    assert_eq!(
        next(&release, &[&["breaking"]], &[closed("release-2.3")], &[]),
        "release-3.0"
    );
    assert_eq!(
        next(&release, &[&["breaking"]], &[closed("release-0.3")], &[]),
        "release-0.4"
    );
    let major = pattern("v{major}");
    assert_eq!(next(&major, &[&["bug"]], &[closed("v7")], &[]), "v8");
    let build = pattern("build-{n}");
    assert_eq!(
        next(&build, &[&["breaking"]], &[closed("build-41")], &[]),
        "build-42"
    );
    // Text compares without regard to case.
    assert_eq!(next(&v, &[&["bug"]], &[closed("V2.3.4")], &[]), "v2.3.5");
}

#[test]
fn first_versions_without_a_release() {
    let none: [Milestone; 0] = [];
    let cases = [
        (VersionConfig::default(), "0.1.0"),
        (scheme(Scheme::Build), "1"),
        (pattern("v{major}.{minor}.{patch}"), "v0.1.0"),
        (pattern("release-{major}.{minor}"), "release-0.1"),
        (pattern("v{major}"), "v1"),
        (pattern("build-{n}"), "build-1"),
        (calendar("YYYY.MM.N"), "2026.11.0"),
        (calendar("YYYY.MM"), "2026.11"),
        (calendar("YY.MM.DD"), "26.11.19"),
    ];
    for (config, want) in cases {
        let s = suggest_for(&config, &[&["breaking"]], &none, &[]).unwrap();
        assert_eq!(s.version, want, "{:?}", config.scheme);
        assert_eq!(s.basis, Basis::First);
        assert_eq!(s.summary, "first release");
        assert_eq!(s.last, None);
        assert!(is_release_title(&s.version), "{want}");
    }
}

// ---------------------------------------------------------------------------------------------
// Last released version
// ---------------------------------------------------------------------------------------------

#[test]
fn the_higher_of_milestones_and_tags_wins() {
    let c = VersionConfig::default();
    // A tag made without a milestone counts.
    let s = suggest_for(&c, &[&["bug"]], &[closed("v1.4.0")], &["v1.5.0", "v1.3.0"]).unwrap();
    assert_eq!(
        (s.version.as_str(), s.last.unwrap().origin),
        ("v1.5.1", Origin::Tag)
    );
    // A milestone closed without a tag counts.
    let s = suggest_for(&c, &[&["bug"]], &[closed("v1.6.0")], &["v1.5.0"]).unwrap();
    assert_eq!(s.last.unwrap().origin, Origin::Milestone);
    // The same version in both: the milestone's spelling is kept.
    let s = suggest_for(&c, &[&["bug"]], &[closed("1.5.0")], &["v1.5.0"]).unwrap();
    assert_eq!(s.version, "1.5.1");
    assert_eq!(
        s.last,
        Some(LastVersion {
            version: "1.5.0".into(),
            origin: Origin::Both
        })
    );
    // Open milestones are planned, not released; sprints are no releases.
    assert_eq!(
        next(
            &c,
            &[&["bug"]],
            &[open("v2.0.0"), closed("Sprint 12"), closed("v1.0.0")],
            &[]
        ),
        "v1.0.1"
    );
    // Numbers compare as numbers.
    assert_eq!(
        next(&c, &[&["bug"]], &[], &["v1.9.0", "v1.10.0", "v1.2.0"]),
        "v1.10.1"
    );
    // Unreadable tags: the milestones only, and the suggestion says so.
    let config = VersionConfig::default();
    let issues = vec![issue(1, &["bug"], None, &config)];
    let Planned::Ready(s) = plan(&config, issues, &[closed("v1.0.0")], None, TODAY).unwrap() else {
        panic!("no script here");
    };
    assert!(!s.tags_read);
    assert!(render(&s).contains("tags could not be read"));
}

#[test]
fn pre_releases_are_never_the_last_version() {
    let c = VersionConfig::default();
    let tags = ["v2.0.0-rc.1", "v2.0.0-beta", "v1.4.0", "v1.4.1+build.7"];
    let s = suggest_for(&c, &[&["feature"]], &[closed("v1.5.0-rc.2")], &tags).unwrap();
    assert_eq!(s.version, "v1.5.0");
    assert_eq!(s.last.unwrap().version, "v1.4.1+build.7");
    // Only pre-releases: as if there was none.
    assert_eq!(next(&c, &[&["feature"]], &[], &["v1.0.0-rc.1"]), "0.1.0");
    assert_eq!(
        next(
            &scheme(Scheme::Build),
            &[],
            &[],
            &["build 42-hotfix", "build 41"]
        ),
        "build 42"
    );
}

// ---------------------------------------------------------------------------------------------
// Mapping and presets
// ---------------------------------------------------------------------------------------------

#[test]
fn every_preset_maps_its_words() {
    let c = VersionConfig::default();
    let raise = |labels: &[&str], kind: Option<&str>| {
        let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
        issue_raise(&c, &labels, kind)
    };
    for (label, part) in [
        ("breaking", Part::Major),
        ("breaking-change", Part::Major),
        ("Feature", Part::Minor),
        ("enhancement", Part::Minor),
        ("bug", Part::Patch),
        ("fix", Part::Patch),
        ("bugfix", Part::Patch),
        ("security", Part::Patch),
    ] {
        assert_eq!(raise(&[label], None), Some(part), "{label}");
        for prefix in ["type:", "type::", "type/", "typ:", "kind/", "kind:"] {
            let prefixed = format!("{prefix}{label}");
            assert_eq!(raise(&[&prefixed], None), Some(part), "{prefixed}");
        }
    }
    for (kind, part) in [
        ("Bug", Part::Patch),
        ("Feature", Part::Minor),
        ("Enhancement", Part::Minor),
        ("incident", Part::Patch),
        ("Breaking change", Part::Major),
    ] {
        assert_eq!(raise(&[], Some(kind)), Some(part), "{kind}");
    }
    for unmatched in [
        "docs",
        "priority:p0",
        "release:next",
        "type:docs",
        "feature-flag",
        "kind/feature/x",
    ] {
        assert_eq!(raise(&[unmatched], None), None, "{unmatched}");
    }
    // GitLab's plain issue and task, GitHub's Task: no raise of their own.
    for kind in ["issue", "task", "Task", "test_case"] {
        assert_eq!(raise(&[], Some(kind)), None, "{kind}");
    }
    // A type name is no label and the other way round.
    assert_eq!(raise(&["incident"], None), None);
    // The highest of all labels and the type.
    assert_eq!(
        raise(&["bug", "type:breaking"], Some("Feature")),
        Some(Part::Major)
    );
    assert_eq!(raise(&["bug"], Some("Feature")), Some(Part::Minor));
    // Preset rules are listed for the settings.
    assert_eq!(Preset::Plain.rules().len(), 8);
    assert_eq!(Preset::Prefixed.rules().len(), 48);
    assert!(
        Preset::IssueTypes
            .rules()
            .iter()
            .all(|r| r.source == Source::Type)
    );
}

#[test]
fn own_rules_replace_the_preset_of_their_name() {
    let mut c = VersionConfig {
        raises: vec![
            Raise {
                source: Source::Label,
                name: "Enhancement".into(),
                part: Part::Patch,
            },
            Raise {
                source: Source::Label,
                name: "api-change".into(),
                part: Part::Major,
            },
            Raise {
                source: Source::Type,
                name: "Task".into(),
                part: Part::Minor,
            },
        ],
        ..VersionConfig::default()
    };
    let raise = |labels: &[&str], kind: Option<&str>| {
        let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
        issue_raise(&c, &labels, kind)
    };
    assert_eq!(raise(&["enhancement"], None), Some(Part::Patch));
    assert_eq!(raise(&["api-change"], None), Some(Part::Major));
    assert_eq!(raise(&["feature"], None), Some(Part::Minor));
    assert_eq!(raise(&[], Some("task")), Some(Part::Minor));
    // Without presets only the own rules count.
    c.presets.clear();
    let raise = |c: &VersionConfig, label: &str| issue_raise(c, &[label.to_owned()], None);
    assert_eq!(raise(&c, "feature"), None);
    assert_eq!(raise(&c, "api-change"), Some(Part::Major));
    // Only one preset.
    c.presets = vec![Preset::Prefixed];
    assert_eq!(raise(&c, "feature"), None);
    assert_eq!(raise(&c, "kind/feature"), Some(Part::Minor));
}

#[test]
fn native_types_raise_on_github_and_gitlab_but_forgejo_uses_labels() {
    let c = VersionConfig::default();
    // GitHub organisation type, GitLab incident, a Forgejo issue with only labels.
    let issues = vec![
        issue(1, &[], Some("Feature"), &c),
        issue(2, &[], Some("incident"), &c),
        issue(3, &["kind/bug"], None, &c),
    ];
    let (part, because) = highest_raise(&c, &issues);
    assert_eq!((part, because), (Part::Minor, vec![1]));
    // Native types off: labels only.
    let labels_only = VersionConfig {
        presets: vec![Preset::Plain, Preset::Prefixed],
        ..VersionConfig::default()
    };
    let issues = vec![
        issue(1, &[], Some("Feature"), &labels_only),
        issue(3, &["kind/bug"], None, &labels_only),
    ];
    assert_eq!(highest_raise(&labels_only, &issues), (Part::Patch, vec![3]));
}

#[test]
fn the_default_part_raises_unmatched_issues() {
    let c = VersionConfig {
        default_part: Part::Minor,
        ..VersionConfig::default()
    };
    let s = suggest_for(&c, &[&["docs"], &["bug"]], &[closed("v1.4.2")], &[]).unwrap();
    assert_eq!(s.version, "v1.5.0");
    assert!(s.because.is_empty());
    assert_eq!(s.summary, "minor, no issue asks for more");
}

#[test]
fn a_new_release_comes_after_the_open_ones() {
    let c = VersionConfig {
        default_part: Part::Patch,
        ..VersionConfig::default()
    };
    // No open release: the new one is the next and gets the normal suggestion.
    assert_eq!(
        after_open_releases(&[closed("v1.3.0"), open("Sprint 5")]),
        None
    );
    // Open releases count as released; the highest is the base, a sprint stays open.
    let mut later = open("v1.5.0");
    later.id = 2;
    let mut sprint = open("Sprint 5");
    sprint.id = 3;
    let seen = after_open_releases(&[closed("v1.3.0"), open("v1.4.0"), later, sprint]).unwrap();
    assert!(
        seen.iter()
            .filter(|m| m.title.starts_with('v'))
            .all(|m| !m.open)
    );
    assert!(seen.iter().any(|m| m.title == "Sprint 5" && m.open));
    assert_eq!(next(&c, &[], &seen, &[]), "v1.5.1");
}

#[test]
fn a_new_calendar_release_follows_a_planned_one_in_a_later_period() {
    let c = calendar("YYYY.MM.N");
    // Planned for December while it is November: the new one counts on in December.
    let seen = after_open_releases(&[closed("2026.10.0"), open("2026.12.0")]).unwrap();
    let day = new_release_day(&c, &seen, &[], TODAY);
    assert_eq!(day, date!(2026 - 12 - 01));
    let s = match plan(&c, Vec::new(), &seen, Some(&[]), day).unwrap() {
        Planned::Ready(s) => s,
        Planned::Script { .. } => unreachable!(),
    };
    assert_eq!(s.version, "2026.12.1");
    // A planned release in this period or earlier keeps today; other schemes always do.
    let seen = after_open_releases(&[open("2026.11.0")]).unwrap();
    assert_eq!(new_release_day(&c, &seen, &[], TODAY), TODAY);
    let seen = after_open_releases(&[open("26.12.0")]).unwrap();
    assert_eq!(
        new_release_day(&calendar("YY.MM.N"), &seen, &[], TODAY),
        date!(2026 - 12 - 01)
    );
    let seen = after_open_releases(&[open("v9.0.0")]).unwrap();
    assert_eq!(
        new_release_day(&VersionConfig::default(), &seen, &[], TODAY),
        TODAY
    );
}

// ---------------------------------------------------------------------------------------------
// Validation and storage
// ---------------------------------------------------------------------------------------------

#[test]
fn invalid_configs_are_refused_with_the_place() {
    let codes = |config: &VersionConfig| -> Vec<(String, String)> {
        validate(config)
            .into_iter()
            .map(|p| (p.field, p.code))
            .collect()
    };
    for (pat, code) in [
        ("MM.N", "no_year"),
        ("YYYY.DD", "no_month"),
        ("YYYY.N.MM", "counter_last"),
        ("YYYYMM", "fields_together"),
        ("YYYY.MM.MM", "duplicate_field"),
        ("YYYY.MM winter", "not_a_version"),
        ("YYYY-MM-DD", "not_a_version"),
        ("YYYY.MM.1", "digits_in_text"),
    ] {
        assert_eq!(
            codes(&calendar(pat)),
            vec![("scheme.pattern".to_owned(), code.to_owned())],
            "{pat}"
        );
    }
    for (pat, code) in [
        ("", "no_field"),
        ("v{major}.{minor}.{build}", "unknown_field"),
        ("v{major", "unknown_field"),
        ("v}major", "unknown_field"),
        ("{minor}.{major}", "field_order"),
        ("{major}.{patch}", "field_order"),
        ("{major}.{n}", "mixed_fields"),
        ("{major}{minor}", "fields_together"),
        ("{major}.{major}", "duplicate_field"),
        ("Sprint {n}", "not_a_version"),
        ("b{n}", "not_a_version"),
        ("v{major}.{minor} final", "not_a_version"),
    ] {
        assert_eq!(
            codes(&pattern(pat)),
            vec![("scheme.pattern".to_owned(), code.to_owned())],
            "{pat}"
        );
    }
    for good in [
        "v{major}.{minor}.{patch}",
        "{major}.{minor}",
        "build-{n}",
        "release_{major}.{minor}",
        "{major}.{minor}.{patch}-stable",
    ] {
        assert!(validate(&pattern(good)).is_empty(), "{good}");
    }
    for good in ["YYYY.MM", "YYYY.MM.N", "YY.M.N", "vYYYY.MM.DD", "YYYY.N"] {
        assert!(validate(&calendar(good)).is_empty(), "{good}");
    }
    let script = scheme(Scheme::Script {
        command: "  ".into(),
    });
    assert_eq!(
        codes(&script),
        vec![("scheme.command".to_owned(), "empty".to_owned())]
    );
    let long = scheme(Scheme::Script {
        command: "x".repeat(MAX_CONFIG_CHARS + 1),
    });
    assert_eq!(
        codes(&long),
        vec![("scheme.command".to_owned(), "too_long".to_owned())]
    );
    let rule = |name: &str| Raise {
        source: Source::Label,
        name: name.into(),
        part: Part::Minor,
    };
    let rules = VersionConfig {
        raises: vec![rule("feature"), rule(" "), rule("Feature"), rule("a\nb")],
        presets: vec![Preset::Plain, Preset::Plain],
        ..VersionConfig::default()
    };
    assert_eq!(
        codes(&rules),
        vec![
            ("raises[1].name".to_owned(), "empty".to_owned()),
            ("raises[2].name".to_owned(), "duplicate".to_owned()),
            ("raises[3].name".to_owned(), "invalid".to_owned()),
            ("presets".to_owned(), "duplicate".to_owned()),
        ]
    );
    // A label and a type of the same name are two rules.
    let both = VersionConfig {
        raises: vec![
            rule("Bug"),
            Raise {
                source: Source::Type,
                name: "Bug".into(),
                part: Part::Patch,
            },
        ],
        ..VersionConfig::default()
    };
    assert!(validate(&both).is_empty());
    // An invalid config never yields a suggestion.
    let failure = suggest_for(&calendar("MM"), &[], &[], &[]).unwrap_err();
    assert!(matches!(failure, VersionFailure::Config { .. }));
}

#[test]
fn configs_are_stored_per_repository() {
    // Without a field everything is the default: SemVer with every preset.
    let empty: VersionConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, VersionConfig::default());
    assert_eq!(empty.presets, Preset::ALL.to_vec());
    let json = r#"{"scheme":{"kind":"calendar","pattern":"YYYY.MM.N"},
        "raises":[{"source":"type","name":"Task","part":"minor"}],
        "presets":["plain"],"default_part":"minor"}"#;
    let config: VersionConfig = serde_json::from_str(json).unwrap();
    assert_eq!(
        config.scheme,
        Scheme::Calendar {
            pattern: "YYYY.MM.N".into()
        }
    );
    let back: VersionConfig =
        serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
    assert_eq!(back, config);
    assert!(
        serde_json::from_str::<VersionConfig>(r#"{"scheme":{"kind":"semver"},"extra":1}"#).is_err()
    );
    // In the app's config, per repository; a repo without one gets the default, nothing is
    // written for it.
    let mut all = super::super::config::Config::default();
    assert_eq!(all.version_config("a", "o/r"), VersionConfig::default());
    all.set_version_config("a", "o/r", None).unwrap();
    assert!(all.repos.is_empty());
    all.set_version_config("a", "o/r", Some(config.clone()))
        .unwrap();
    assert_eq!(all.version_config("a", "o/r"), config);
    assert_eq!(all.version_config("a", "o/other"), VersionConfig::default());
    let refused = all.set_version_config("a", "o/r", Some(calendar("MM")));
    assert!(refused.is_err());
    assert_eq!(all.version_config("a", "o/r"), config);
    let saved = serde_json::to_value(&all.repos[0]).unwrap();
    assert_eq!(saved["version"]["scheme"]["pattern"], "YYYY.MM.N");
    all.set_version_config("a", "o/r", None).unwrap();
    assert!(
        serde_json::to_value(&all.repos[0])
            .unwrap()
            .get("version")
            .is_none()
    );
}

// ---------------------------------------------------------------------------------------------
// The repository's script
// ---------------------------------------------------------------------------------------------

#[test]
fn script_output_must_be_one_version_line() {
    assert_eq!(script_version(b"v1.5.0\n").unwrap(), "v1.5.0");
    assert_eq!(script_version(b"2026.11.0\r\n").unwrap(), "2026.11.0");
    assert_eq!(script_version(b"  1.2.3  ").unwrap(), "1.2.3");
    for bad in [
        &b""[..],
        b"\n",
        b"   \n",
        b"v1.5.0\nv1.6.0\n",
        b"building...\nv1.5.0\n",
        b"next one",
        b"v1.5 final",
        b"\xff\xfe",
    ] {
        assert!(script_version(bad).is_err(), "{bad:?}");
    }
    let long = format!("1.{}", "1".repeat(MAX_VERSION_CHARS));
    assert!(script_version(long.as_bytes()).is_err());
}

#[test]
fn a_script_only_runs_in_a_plain_clone_outside_the_worktrees() {
    let dir = tempfile::tempdir().unwrap();
    let worktrees = dir.path().join("worktrees");
    let clone = dir.path().join("clone");
    std::fs::create_dir_all(clone.join(".git")).unwrap();
    assert_eq!(checkout_problem(&clone, &worktrees), None);
    assert!(
        checkout_problem(&dir.path().join("missing"), &worktrees)
            .unwrap()
            .contains("does not exist")
    );
    // A linked worktree has a `.git` file.
    let linked = dir.path().join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join(".git"), "gitdir: ../clone/.git/worktrees/x").unwrap();
    assert!(
        checkout_problem(&linked, &worktrees)
            .unwrap()
            .contains("worktree")
    );
    // Even a full clone inside the workers' worktree folder is refused.
    let inside = worktrees.join("o").join("r");
    std::fs::create_dir_all(inside.join(".git")).unwrap();
    assert!(
        checkout_problem(&inside, &worktrees)
            .unwrap()
            .contains("workers' worktrees")
    );
}

#[cfg(unix)]
mod script {
    use super::*;

    fn limits() -> Limits {
        Limits {
            timeout: Duration::from_secs(10),
            output_bytes: 4096,
        }
    }

    /// Every inherited name offers a token: only the allow-listed ones may pass.
    fn leaky(name: &str) -> Option<OsString> {
        if name == "PATH" {
            return std::env::var_os(name);
        }
        Some(OsString::from(format!("secret-token-of-{name}")))
    }

    async fn run(command: &str, limits: Limits) -> Result<(String, String), VersionFailure> {
        let dir = tempfile::tempdir().unwrap();
        let config = VersionConfig::default();
        let issues = vec![
            issue(12, &["feature"], None, &config),
            issue(15, &["bug"], Some("Bug"), &config),
        ];
        let last = LastVersion {
            version: "v1.4.2".into(),
            origin: Origin::Tag,
        };
        let input = ScriptInput {
            repo: "o/r",
            last: Some(&last),
            raise: Part::Minor,
            issues: &issues,
        };
        run_script_with(command, dir.path(), &input, limits, leaky).await
    }

    #[tokio::test]
    async fn a_script_prints_the_version_from_its_inputs() {
        let (version, log) = run(
            r#"test "$GITOODO_LAST_VERSION" = v1.4.2 && test "$GITOODO_VERSION_RAISE" = minor && test "$GITOODO_REPO" = o/r && grep -q '"number": 15' "$GITOODO_RELEASE_ISSUES" && grep -q '"raise": "minor"' "$GITOODO_RELEASE_ISSUES" && echo checked >&2 && echo v1.5.0"#,
            limits(),
        )
        .await
        .unwrap();
        assert_eq!(version, "v1.5.0");
        assert_eq!(log.trim(), "checked");
    }

    #[tokio::test]
    async fn no_token_reaches_the_script() {
        let (_, log) = run(
            "env >&2; test -z \"$GITHUB_TOKEN$GITLAB_TOKEN$GITOODO_TOKEN$GITEA_TOKEN\" && echo 1.0.0",
            limits(),
        )
        .await
        .unwrap();
        for name in [
            "GITHUB_TOKEN",
            "GITLAB_TOKEN",
            "GITOODO_TOKEN",
            "GITEA_TOKEN",
            "FORGEJO_TOKEN",
        ] {
            assert!(!log.contains(name), "{name} in {log}");
        }
        // Allow-listed variables pass, nothing else of this process does.
        assert!(log.contains("HOME=secret-token-of-HOME"), "{log}");
        let names: Vec<&str> = log.lines().filter_map(|l| l.split('=').next()).collect();
        for name in names {
            assert!(
                crate::automations::prompt::SHELL_ENV_ALLOWLIST.contains(&name)
                    || name.starts_with("GITOODO_")
                    || ["PWD", "SHLVL", "_", "OLDPWD"].contains(&name),
                "{name} reached the script"
            );
        }
    }

    #[tokio::test]
    async fn a_failing_script_is_shown_and_never_a_version() {
        let failure = run("echo v9.9.9; echo 'no tag found' >&2; exit 3", limits())
            .await
            .unwrap_err();
        let VersionFailure::Script {
            message,
            stdout,
            stderr,
        } = failure
        else {
            panic!("{failure:?}");
        };
        assert_eq!(message, "the script exited with 3");
        assert_eq!(stdout.trim(), "v9.9.9");
        assert_eq!(stderr.trim(), "no tag found");
    }

    #[tokio::test]
    async fn garbage_output_is_an_error() {
        for (command, wanted) in [
            ("echo 'Next version is 1.5.0'", "not a version"),
            ("echo building; echo 1.5.0", "more than one line"),
            ("true", "no version"),
            ("echo 'oops' >&2", "no version"),
        ] {
            let failure = run(command, limits()).await.unwrap_err();
            let VersionFailure::Script { message, .. } = &failure else {
                panic!("{failure:?}");
            };
            assert!(message.contains(wanted), "{command}: {message}");
        }
        let failure = run("yes 1.0.0", limits()).await.unwrap_err();
        assert!(
            matches!(&failure, VersionFailure::Script { message, .. } if message.contains("wrote more than")),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn a_script_that_hangs_is_stopped() {
        let short = Limits {
            timeout: Duration::from_millis(300),
            output_bytes: 4096,
        };
        let started = std::time::Instant::now();
        let failure = run("sleep 30; echo 1.0.0", short).await.unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(
            matches!(&failure, VersionFailure::Script { message, .. } if message.contains("longer than")),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn the_issues_file_is_removed_afterwards() {
        let (_, path) = run("echo \"$GITOODO_RELEASE_ISSUES\" >&2; echo 1.0.0", limits())
            .await
            .unwrap();
        assert!(path.contains("gitoodo-release-issues-"), "{path}");
        assert!(!Path::new(path.trim()).exists(), "{path}");
    }
}

#[test]
fn a_fourth_number_fits_semver_a_fifth_or_another_form_does_not() {
    let semver = Scheme::Semver;
    for title in ["1.5.5", "v1.5.5.1", "1.6", "1.5.5.1-rc.1"] {
        assert!(fits_scheme(&semver, title), "{title}");
    }
    assert!(!fits_scheme(&semver, "1.5.5.1.2"));
    let calendar = Scheme::Calendar {
        pattern: "YYYY.MM".into(),
    };
    assert!(!fits_scheme(&calendar, "1.5.5"));
}

// --- tag prefix (#2086) -------------------------------------------------------------------------

#[test]
fn the_tag_name_puts_the_prefix_before_the_version_once() {
    assert_eq!(tag_name("", "1.5.6"), "1.5.6");
    assert_eq!(tag_name("", "v1.5.6"), "v1.5.6");
    assert_eq!(tag_name("v", "1.5.6"), "v1.5.6");
    assert_eq!(tag_name("v", "v1.5.6"), "v1.5.6");
    assert_eq!(tag_name("app-", "2026.11"), "app-2026.11");
    assert_eq!(without_tag_prefix("v", "v1.5.6"), "1.5.6");
    assert_eq!(without_tag_prefix("v", "1.5.6"), "1.5.6");
    // Only a version is left without the prefix: `version` is no `v` before `ersion`.
    assert_eq!(without_tag_prefix("v", "version"), "version");
    assert_eq!(without_tag_prefix("", "v1.5.6"), "v1.5.6");
}

#[test]
fn tags_are_read_with_and_without_the_prefix() {
    let mut c = VersionConfig {
        tag_prefix: "v".into(),
        ..VersionConfig::default()
    };
    let s = suggest_for(&c, &[&["bug"]], &[], &["v1.5.2", "1.4.0"]).unwrap();
    assert_eq!(s.version, "1.5.3");
    assert_eq!(s.last.unwrap().version, "1.5.2");
    let s = suggest_for(&c, &[&["bug"]], &[], &["1.5.4", "v1.5.2"]).unwrap();
    assert_eq!(s.version, "1.5.5");
    // An own prefix the version logic does not know by itself.
    c.tag_prefix = "app-".into();
    let s = suggest_for(&c, &[&["bug"]], &[], &["app-2.0.1"]).unwrap();
    assert_eq!(s.version, "2.0.2");
    // Without a prefix the spelling of the tag stays as before.
    let s = suggest_for(&VersionConfig::default(), &[&["bug"]], &[], &["v1.5.2"]).unwrap();
    assert_eq!(s.version, "v1.5.3");
}

#[test]
fn a_tag_prefix_that_cannot_start_a_tag_is_refused() {
    for bad in ["v ", "-v", "a..b", "v1", &"x".repeat(41)] {
        let c = VersionConfig {
            tag_prefix: bad.into(),
            ..VersionConfig::default()
        };
        let problems = validate(&c);
        assert_eq!(problems.len(), 1, "{bad:?}: {problems:?}");
        assert_eq!(problems[0].field, "tag_prefix");
    }
    for good in ["", "v", "release-", "app/v"] {
        let c = VersionConfig {
            tag_prefix: good.into(),
            ..VersionConfig::default()
        };
        assert!(validate(&c).is_empty(), "{good:?}");
    }
}

#[test]
fn the_tag_prefix_is_stored_only_when_set() {
    let plain = serde_json::to_value(VersionConfig::default()).unwrap();
    assert!(plain.get("tag_prefix").is_none());
    let read: VersionConfig =
        serde_json::from_str(r#"{"scheme":{"kind":"semver"},"tag_prefix":"v"}"#).unwrap();
    assert_eq!(read.tag_prefix, "v");
}

#[test]
fn the_prefix_most_tags_have_is_suggested() {
    let s = |tags: &[&str]| suggest_tag_prefix(tags.iter().copied());
    assert_eq!(
        s(&["v1.5.0", "v1.5.1", "1.4.0", "nightly"]).as_deref(),
        Some("v")
    );
    assert_eq!(
        s(&["release-1.0", "release-1.1"]).as_deref(),
        Some("release-")
    );
    // One tag is not enough, plain tags in the majority win, no tags no suggestion.
    assert_eq!(s(&["v1.5.0", "1.4.0"]), None);
    assert_eq!(s(&["v1.5.0", "v1.5.1", "1.4.0", "1.3.0", "1.2.0"]), None);
    assert_eq!(s(&[]), None);
    assert_eq!(s(&["latest", "stable"]), None);
}

proptest::proptest! {
    #![proptest_config(crate::property_tests::config())]

    /// The latest semantic release is the numeric maximum of its major, minor and patch components.
    #[test]
    fn property_tests_latest_release(versions in proptest::collection::vec((0u16..100,0u16..100,0u16..100), 1..24)) {
        let tag = |(major, minor, patch)| format!("{major}.{minor}.{patch}");
        let expected = tag(*versions.iter().max().unwrap());
        let tags = versions.into_iter().map(tag).collect::<Vec<_>>();
        let (last, _) = last_released(&VersionConfig::default(), &[], &tags).unwrap();
        proptest::prop_assert_eq!(last.version,expected);
    }
}
