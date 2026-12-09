use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

fn entry(name: &str, dir: bool, link: bool) -> RepoEntry {
    RepoEntry {
        name: name.to_owned(),
        dir,
        link,
    }
}

/// Extracts the `script: - |` block of `job_name` from a rendered `.gitlab-ci.yml`.
fn extract_job_script(yaml: &str, job_name: &str) -> String {
    let header_plain = format!("{job_name}:");
    let header_quoted = format!("\"{job_name}\":");
    let lines: Vec<&str> = yaml.lines().collect();
    let start = lines
        .iter()
        .position(|line| *line == header_plain || *line == header_quoted)
        .unwrap_or_else(|| panic!("job `{job_name}` not found in rendered YAML"));

    let mut idx = start + 1;
    while idx < lines.len() {
        let line = lines[idx];
        if !line.is_empty() && !line.starts_with(' ') && !line.starts_with('#') {
            panic!("job `{job_name}` has no `script: - |` block");
        }
        if line == "  script:" && idx + 1 < lines.len() && lines[idx + 1].trim() == "- |" {
            idx += 2;
            let mut block = String::new();
            while idx < lines.len() {
                let body = lines[idx];
                if body.is_empty() {
                    block.push('\n');
                } else if let Some(stripped) = body.strip_prefix("      ") {
                    block.push_str(stripped);
                    block.push('\n');
                } else {
                    break;
                }
                idx += 1;
            }
            assert!(!block.trim().is_empty(), "empty script in `{job_name}`");
            return block;
        }
        idx += 1;
    }
    panic!("script block missing in `{job_name}`");
}

fn find_posix_sh() -> PathBuf {
    if cfg!(windows) {
        let git_sh = PathBuf::from(r"C:\Program Files\Git\bin\sh.exe");
        if git_sh.is_file() {
            return git_sh;
        }
    }
    PathBuf::from("sh")
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn init_git_repo(dir: &Path) {
    run_git(dir, &["init", "-q", "-b", "main"]);
    run_git(dir, &["config", "commit.gpgsign", "false"]);
}

fn find_windows_msvc_linker() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let lower = dir.to_string_lossy().to_ascii_lowercase();
        if lower.contains(r"\git\") {
            continue;
        }
        let candidate = dir.join("link.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_sh_script(dir: &Path, script: &str, envs: &[(&str, &str)]) -> (bool, String, String) {
    let script_path = dir.join(".ci-test-step.sh");
    std::fs::write(&script_path, script).expect("write step script");
    let mut cmd = Command::new(find_posix_sh());
    cmd.arg(".ci-test-step.sh")
        .current_dir(dir)
        .env("CI_PROJECT_DIR", dir)
        .env("MSYS2_PATH_TYPE", "inherit")
        // The job builds the sample project into its own `target/`, as on a CI runner; a target
        // folder of the outer `cargo test` would take the build out of the project.
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR");
    if let Some(linker) = find_windows_msvc_linker() {
        cmd.env("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER", linker);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd.output().expect("sh executes step script");
    let _ = std::fs::remove_file(&script_path);
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Parses the generated `.gitlab-ci.plan.yml` into `(job_name -> when_rule)` and `variables`.
fn parse_generated_plan(plan_yaml: &str) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut jobs = BTreeMap::new();
    let mut vars = BTreeMap::new();
    let mut section = "";
    let mut current_job: Option<String> = None;

    for line in plan_yaml.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') {
            let key = line.trim_end_matches(':').trim_matches('"').to_owned();
            match key.as_str() {
                "include" => {
                    section = "include";
                    current_job = None;
                }
                "variables" => {
                    section = "variables";
                    current_job = None;
                }
                _ => {
                    section = "job";
                    current_job = Some(key);
                }
            }
        } else if section == "variables" {
            if let Some((k, v)) = line.trim().split_once(':') {
                vars.insert(k.trim().to_owned(), v.trim().trim_matches('"').to_owned());
            }
        } else if section == "job"
            && let Some(job) = &current_job
            && let Some(when_val) = line.trim().strip_prefix("- when:")
        {
            jobs.insert(job.clone(), when_val.trim().to_owned());
        }
    }
    (jobs, vars)
}

#[test]
fn detects_rust_node_and_python_from_entries_ignoring_dirs_and_links() {
    assert_eq!(detect_stack_from_entries(&[]), None);
    assert_eq!(
        detect_stack_from_entries(&[
            entry("Cargo.toml", true, false),
            entry("package.json", false, true),
            entry("README.md", false, false),
        ]),
        None,
        "directories and symlinks with manifest names must not match"
    );

    assert_eq!(
        detect_stack_from_entries(&[entry("Cargo.toml", false, false)]),
        Some(GitLabStack::Rust)
    );
    assert_eq!(
        detect_stack_from_entries(&[entry("package.json", false, false)]),
        Some(GitLabStack::Node)
    );

    for py_manifest in [
        "pyproject.toml",
        "requirements.txt",
        "requirements-dev.txt",
        "requirements_test.txt",
        "setup.py",
        "setup.cfg",
        "Pipfile",
        "Pipfile.lock",
        "uv.lock",
        "poetry.lock",
    ] {
        assert_eq!(
            detect_stack_from_entries(&[entry(py_manifest, false, false)]),
            Some(GitLabStack::Python),
            "expected Python detection for `{py_manifest}`"
        );
    }

    assert_eq!(
        detect_stack_from_entries(&[
            entry("requirements.txt.bak", false, false),
            entry("requirementsfoo.txt", false, false),
            entry("requirements-.txt", false, false),
        ]),
        None
    );

    let multi = vec![
        entry("pyproject.toml", false, false),
        entry("package.json", false, false),
        entry("Cargo.toml", false, false),
    ];
    assert_eq!(
        detect_stacks_from_entries(&multi),
        vec![GitLabStack::Rust, GitLabStack::Node, GitLabStack::Python]
    );
    assert_eq!(detect_stack_from_entries(&multi), Some(GitLabStack::Rust));
}

#[test]
fn detects_stacks_in_local_directories_and_renders() {
    let temp = tempfile::tempdir().expect("tempdir");
    let missing = temp.path().join("does-not-exist");
    assert!(detect_stacks_in_dir(&missing).is_empty());
    assert!(render_for_dir(&missing, &GitLabCiConfig::default()).is_none());

    // A directory named Cargo.toml is ignored; a real requirements-dev.txt file matches Python.
    std::fs::create_dir(temp.path().join("Cargo.toml")).expect("dir named Cargo.toml");
    std::fs::write(temp.path().join("requirements-dev.txt"), "pytest\n").expect("req");
    assert_eq!(detect_stack_in_dir(temp.path()), Some(GitLabStack::Python));

    let (stack, rendered) =
        render_for_dir(temp.path(), &GitLabCiConfig::default()).expect("rendered");
    assert_eq!(stack, GitLabStack::Python);
    assert!(rendered.contains("image: python:3.12-bookworm"));
}

#[test]
fn rendered_templates_cover_runners_caches_bundling_and_safe_yaml_escaping() {
    assert_eq!(GITLAB_CI_PATH, ".gitlab-ci.yml");

    for stack in GitLabStack::ALL {
        let yaml = render_default_gitlab_ci(stack);
        assert!(
            !yaml.contains("{{"),
            "unexpanded placeholder left in {} template",
            stack.slug()
        );
        assert!(yaml.contains(&format!("image: {}", stack.default_image())));
        assert!(yaml.contains("image: buildpack-deps:bookworm-scm"));
        assert!(
            !yaml.contains("\n  tags:\n"),
            "default config must use untagged shared GitLab runners"
        );
        assert!(yaml.contains("on_new_commit: interruptible"));
        assert!(yaml.contains("interruptible: true"));
        assert!(yaml.contains("$CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH"));
        assert!(yaml.contains("GITOODO_TARGET_BRANCH: \"$CI_DEFAULT_BRANCH\""));
        assert!(yaml.contains("\"gate\":"));
        assert!(yaml.contains("strategy: depend"));
        assert!(yaml.contains(stack.gate_job_label()));
        assert!(yaml.contains(stack.full_job_label()));
    }

    let rust_yaml = render_default_gitlab_ci(GitLabStack::Rust);
    assert!(rust_yaml.contains("CARGO_HOME: \"$CI_PROJECT_DIR/.cargo-home\""));
    assert!(rust_yaml.contains("prefix: rust-deps"));
    assert!(rust_yaml.contains("rust-target-$CI_JOB_NAME_SLUG-$CI_COMMIT_REF_SLUG"));

    let node_yaml = render_default_gitlab_ci(GitLabStack::Node);
    assert!(node_yaml.contains("prefix: node-deps"));
    assert!(node_yaml.contains("node-build-$CI_JOB_NAME_SLUG-$CI_COMMIT_REF_SLUG"));

    let py_yaml = render_default_gitlab_ci(GitLabStack::Python);
    assert!(py_yaml.contains("prefix: python-deps"));
    assert!(py_yaml.contains("python-build-$CI_JOB_NAME_SLUG-$CI_COMMIT_REF_SLUG"));

    // Exotic branch names, reserved gate job names, hidden names and runner tags stay YAML-safe.
    let tricky = GitLabCiConfig::new()
        .with_target_branch("release/\"2026\"\\$next\n")
        .with_gate_job("stages")
        .with_runner_tags(["linux", "docker\"shared", "", "linux"]);
    assert_eq!(tricky.effective_gate_job(), "gate");
    assert_eq!(
        GitLabCiConfig::new()
            .with_gate_job(".hidden")
            .effective_gate_job(),
        "gate"
    );
    let custom = render_gitlab_ci(GitLabStack::Rust, &tricky);
    assert!(custom.contains("GITOODO_TARGET_BRANCH: \"release/\\\"2026\\\"\\\\$next\""));
    assert!(custom.contains("\n  tags:\n    - \"linux\"\n    - \"docker\\\"shared\""));
    assert!(custom.contains("\"gate\":"));
}

#[test]
fn path_filter_distinguishes_pure_docs_from_code_renames_and_conflicts() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path();
    init_git_repo(repo);

    let yaml = render_default_gitlab_ci(GitLabStack::Python);
    let changes_script = extract_job_script(&yaml, "Changes (path filter)");
    let docs_script = extract_job_script(&yaml, ".docs-only");
    let base_envs = [
        ("GITOODO_TARGET_BRANCH", "main"),
        ("GITOODO_STACK_LABEL", "Python"),
        ("GITOODO_GATE_LABEL", GitLabStack::Python.gate_job_label()),
        ("GITOODO_FULL_LABEL", GitLabStack::Python.full_job_label()),
    ];

    std::fs::create_dir_all(repo.join("src")).expect("src");
    std::fs::write(repo.join("pyproject.toml"), "[project]\nname = \"demo\"\n").expect("manifest");
    std::fs::write(repo.join("src/app.py"), "VALUE = 1\n").expect("app.py");
    std::fs::write(repo.join("README.md"), "# Demo\n").expect("readme");
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-q", "-m", "initial"]);
    let c0 = run_git(repo, &["rev-parse", "HEAD"]);

    // Pure docs MR in root and nested folders, including valid Setext `=======` heading.
    std::fs::create_dir_all(repo.join("packages/sub")).expect("sub");
    std::fs::create_dir_all(repo.join("manual")).expect("docs");
    std::fs::write(
        repo.join("manual/guide.md"),
        "Main Title\n=======\n\nPure documentation update.\n",
    )
    .expect("guide");
    std::fs::write(repo.join("packages/sub/README.md"), "Subpackage docs\n").expect("sub readme");
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-q", "-m", "docs change"]);
    let c_docs = run_git(repo, &["rev-parse", "HEAD"]);

    let mut mr_envs = base_envs.to_vec();
    mr_envs.extend([
        ("CI_PIPELINE_SOURCE", "merge_request_event"),
        ("CI_MERGE_REQUEST_DIFF_BASE_SHA", c0.as_str()),
        ("CI_COMMIT_SHA", c_docs.as_str()),
    ]);
    let (ok, _, stderr) = run_sh_script(repo, &changes_script, &mr_envs);
    assert!(ok, "changes failed: {stderr}");
    let plan = std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).expect("plan");
    let (jobs, _) = parse_generated_plan(&plan);
    assert_eq!(
        jobs.get("Docs only (build & full tests skipped)")
            .map(String::as_str),
        Some("on_success")
    );
    assert_eq!(
        jobs.get("Python gate - skipped (docs only)")
            .map(String::as_str),
        Some("manual")
    );
    assert_eq!(
        jobs.get("Python full - skipped (docs only)")
            .map(String::as_str),
        Some("manual")
    );

    // Docs check accepts Setext `=======` headings, but rejects real unresolved conflict markers.
    let (docs_ok, _, docs_err) = run_sh_script(repo, &docs_script, &[]);
    assert!(docs_ok, "Setext heading falsely rejected: {docs_err}");
    std::fs::write(
        repo.join("manual/guide.md"),
        "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\n",
    )
    .expect("conflict");
    assert!(
        !run_sh_script(repo, &docs_script, &[]).0,
        "unresolved conflict markers must fail docs check"
    );
    run_git(repo, &["checkout", "--", "manual/guide.md"]);

    // Executable script under manual/ AND moving source code into manual/ must trigger code gate.
    std::fs::write(repo.join("manual/gen.py"), "print('exec')\n").expect("docs script");
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-q", "-m", "script in docs"]);
    let c_doc_script = run_git(repo, &["rev-parse", "HEAD"]);
    let mut script_envs = base_envs.to_vec();
    script_envs.extend([
        ("CI_PIPELINE_SOURCE", "merge_request_event"),
        ("CI_MERGE_REQUEST_DIFF_BASE_SHA", c_docs.as_str()),
        ("CI_COMMIT_SHA", c_doc_script.as_str()),
    ]);
    assert!(run_sh_script(repo, &changes_script, &script_envs).0);
    let (script_jobs, _) =
        parse_generated_plan(&std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).unwrap());
    assert_eq!(
        script_jobs
            .get(GitLabStack::Python.gate_job_label())
            .map(String::as_str),
        Some("on_success"),
        "executable code inside manual/ must run the code gate"
    );

    run_git(repo, &["mv", "src/app.py", "manual/app.md"]);
    run_git(repo, &["commit", "-q", "-m", "move code into docs"]);
    let c_renamed = run_git(repo, &["rev-parse", "HEAD"]);
    let mut rename_envs = base_envs.to_vec();
    rename_envs.extend([
        ("CI_PIPELINE_SOURCE", "merge_request_event"),
        ("CI_MERGE_REQUEST_DIFF_BASE_SHA", c_doc_script.as_str()),
        ("CI_COMMIT_SHA", c_renamed.as_str()),
    ]);
    assert!(run_sh_script(repo, &changes_script, &rename_envs).0);
    let (rename_jobs, _) =
        parse_generated_plan(&std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).unwrap());
    assert_eq!(
        rename_jobs
            .get(GitLabStack::Python.gate_job_label())
            .map(String::as_str),
        Some("on_success"),
        "moving source code into manual/ must run the code gate"
    );
}

#[test]
fn path_filter_bundles_consecutive_merges_and_runs_full_on_manual_start() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path();
    init_git_repo(repo);

    let yaml = render_default_gitlab_ci(GitLabStack::Rust);
    let changes_script = extract_job_script(&yaml, "Changes (path filter)");
    let docs_script = extract_job_script(&yaml, ".docs-only");
    let base_envs = [
        ("GITOODO_TARGET_BRANCH", "main"),
        ("GITOODO_STACK_LABEL", "Rust"),
        ("GITOODO_GATE_LABEL", GitLabStack::Rust.gate_job_label()),
        ("GITOODO_FULL_LABEL", GitLabStack::Rust.full_job_label()),
    ];

    std::fs::create_dir_all(repo.join("src")).expect("src");
    std::fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .expect("Cargo.toml");
    std::fs::write(repo.join("src/lib.rs"), "pub fn v() -> u8 { 1 }\n").expect("lib.rs");
    std::fs::write(repo.join("README.md"), "# Demo\n").expect("readme");
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-q", "-m", "baseline"]);
    let c0 = run_git(repo, &["rev-parse", "HEAD"]);
    std::fs::create_dir_all(repo.join(".ci-state")).expect("ci-state");
    std::fs::write(repo.join(".ci-state/last-verified-sha"), format!("{c0}\n")).expect("baseline");

    // 1. Pure docs merge after a verified baseline skips build & tests and advances baseline.
    std::fs::write(repo.join("README.md"), "# Demo v2\n").expect("docs");
    run_git(repo, &["add", "README.md"]);
    run_git(repo, &["commit", "-q", "-m", "docs merge"]);
    let c1 = run_git(repo, &["rev-parse", "HEAD"]);
    let mut docs_push = base_envs.to_vec();
    docs_push.extend([
        ("CI_PIPELINE_SOURCE", "push"),
        ("CI_COMMIT_BRANCH", "main"),
        ("CI_COMMIT_SHA", c1.as_str()),
    ]);
    assert!(run_sh_script(repo, &changes_script, &docs_push).0);
    let (docs_jobs, docs_vars) =
        parse_generated_plan(&std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).unwrap());
    assert_eq!(
        docs_jobs
            .get("Docs only (build & full tests skipped)")
            .map(String::as_str),
        Some("on_success")
    );
    assert!(
        run_sh_script(
            repo,
            &docs_script,
            &[("VERIFY_PUSH_SHA", docs_vars["VERIFY_PUSH_SHA"].as_str())]
        )
        .0
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".ci-state/last-verified-sha"))
            .unwrap()
            .trim(),
        c1
    );

    // 2. Manual pipeline run on a pure docs commit still schedules both gate and full jobs without
    //    touching VERIFY_PUSH_SHA.
    let mut web_envs = base_envs.to_vec();
    web_envs.extend([
        ("CI_PIPELINE_SOURCE", "web"),
        ("CI_COMMIT_BRANCH", "main"),
        ("CI_COMMIT_SHA", c1.as_str()),
    ]);
    assert!(run_sh_script(repo, &changes_script, &web_envs).0);
    let (web_jobs, web_vars) =
        parse_generated_plan(&std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).unwrap());
    assert_eq!(
        web_jobs
            .get(GitLabStack::Rust.gate_job_label())
            .map(String::as_str),
        Some("on_success")
    );
    assert_eq!(
        web_jobs
            .get(GitLabStack::Rust.full_job_label())
            .map(String::as_str),
        Some("on_success")
    );
    assert_eq!(
        web_vars.get("VERIFY_PUSH_SHA").map(String::as_str),
        Some("")
    );

    // 3. Consecutive merges: code merge c2 has its push pipeline auto-canceled (baseline stays c1),
    //    followed immediately by docs-only merge c3. Push pipeline on c3 must bundle c2 + c3.
    std::fs::write(repo.join("src/lib.rs"), "pub fn v() -> u8 { 2 }\n").expect("code");
    run_git(repo, &["add", "src/lib.rs"]);
    run_git(
        repo,
        &[
            "commit",
            "-q",
            "-m",
            "code merge whose run gets auto-canceled",
        ],
    );
    std::fs::write(repo.join("README.md"), "# Demo v3\n").expect("docs");
    run_git(repo, &["add", "README.md"]);
    run_git(
        repo,
        &[
            "commit",
            "-q",
            "-m",
            "docs merge right after canceled code merge",
        ],
    );
    let c3 = run_git(repo, &["rev-parse", "HEAD"]);

    let mut bundled_push = base_envs.to_vec();
    bundled_push.extend([
        ("CI_PIPELINE_SOURCE", "push"),
        ("CI_COMMIT_BRANCH", "main"),
        ("CI_COMMIT_SHA", c3.as_str()),
    ]);
    assert!(run_sh_script(repo, &changes_script, &bundled_push).0);
    let (bundled_jobs, bundled_vars) =
        parse_generated_plan(&std::fs::read_to_string(repo.join(".gitlab-ci.plan.yml")).unwrap());
    assert_eq!(
        bundled_jobs
            .get(GitLabStack::Rust.gate_job_label())
            .map(String::as_str),
        Some("on_success"),
        "unverified code from canceled earlier merge must run gate"
    );
    assert_eq!(
        bundled_jobs
            .get(GitLabStack::Rust.full_job_label())
            .map(String::as_str),
        Some("on_success"),
        "unverified code from canceled earlier merge must run full post-merge checks"
    );
    assert_eq!(
        bundled_vars.get("VERIFY_PUSH_SHA").map(String::as_str),
        Some(c3.as_str())
    );
}

#[test]
fn node_example_project_runs_gate_and_full_and_guards_edge_cases() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path();
    init_git_repo(repo);

    let yaml = render_default_gitlab_ci(GitLabStack::Node);
    let gate_script = extract_job_script(&yaml, ".stack-gate");
    let full_script = extract_job_script(&yaml, ".stack-full");

    // Malformed package.json must fail the gate rather than silently succeeding.
    std::fs::write(repo.join("package.json"), "{ invalid json ").expect("bad pkg");
    assert!(
        !run_sh_script(repo, &gate_script, &[]).0,
        "invalid package.json must fail Node.js gate"
    );

    // 1. E2E-only `test` script must not run E2E in pre-merge gate, while `test:full` runs in full
    //    even without `test:unit` (and without running the E2E `test` command a second time).
    std::fs::write(
        repo.join("package.json"),
        r#"{
  "name": "node-e2e-demo",
  "version": "1.0.0",
  "scripts": {
    "lint": "node -e \"require('node:fs').writeFileSync('.lint.ran', '1')\"",
    "test": "playwright test",
    "test:full": "node -e \"require('node:fs').writeFileSync('.full.ran', '1')\"",
    "build": "node -e \"require('node:fs').mkdirSync('dist',{recursive:true});require('node:fs').writeFileSync('dist/app.js','ok')\""
  }
}"#,
    )
    .expect("e2e pkg");
    let (gate_ok, _, gate_err) = run_sh_script(repo, &gate_script, &[]);
    assert!(
        gate_ok,
        "gate failed when deferring E2E test script: {gate_err}"
    );
    assert!(repo.join(".lint.ran").is_file());
    assert!(!repo.join(".full.ran").exists());
    assert!(!repo.join("dist/app.js").exists());

    let (full_ok, _, full_err) =
        run_sh_script(repo, &full_script, &[("VERIFY_PUSH_SHA", "deadbeef")]);
    assert!(full_ok, "full failed: {full_err}");
    assert!(repo.join("dist/app.js").is_file(), "build must run in full");
    assert!(
        repo.join(".full.ran").is_file(),
        "test:full must run even without test:unit"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".ci-state/last-verified-sha"))
            .unwrap()
            .trim(),
        "deadbeef"
    );

    // 2. Standard `test:unit` + `test:integration`: gate runs only `test:unit`, full runs both.
    std::fs::write(
        repo.join("package.json"),
        r#"{
  "name": "node-split-demo",
  "version": "1.0.0",
  "scripts": {
    "test:unit": "node -e \"require('node:fs').writeFileSync('.unit.ran', '1')\"",
    "test:integration": "node -e \"require('node:fs').writeFileSync('.int.ran', '1')\""
  }
}"#,
    )
    .expect("split pkg");
    assert!(run_sh_script(repo, &gate_script, &[]).0);
    assert!(repo.join(".unit.ran").is_file());
    assert!(!repo.join(".int.ran").exists());

    let _ = std::fs::remove_file(repo.join(".unit.ran"));
    assert!(run_sh_script(repo, &full_script, &[]).0);
    assert!(repo.join(".unit.ran").is_file());
    assert!(repo.join(".int.ran").is_file());
}

#[test]
fn python_example_project_runs_unit_gate_and_full_suite_without_init_py() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path();
    init_git_repo(repo);

    let yaml = render_default_gitlab_ci(GitLabStack::Python);
    let gate_script = extract_job_script(&yaml, ".stack-gate");
    let full_script = extract_job_script(&yaml, ".stack-full");

    std::fs::create_dir_all(repo.join("src/calc")).expect("src/calc");
    std::fs::create_dir_all(repo.join("tests/unit")).expect("tests/unit");
    std::fs::create_dir_all(repo.join("tests/integration")).expect("tests/integration");
    std::fs::write(
        repo.join("pyproject.toml"),
        "[project]\nname = \"calc\"\nversion = \"0.1.0\"\n",
    )
    .expect("pyproject");
    std::fs::write(
        repo.join("src/calc/__init__.py"),
        "def double(x: int) -> int:\n    return x * 2\n",
    )
    .expect("calc");
    std::fs::write(
        repo.join("tests/unit/test_unit.py"),
        "import pathlib, unittest\nfrom calc import double\nclass UnitTest(unittest.TestCase):\n    def test_double(self):\n        pathlib.Path('.py-unit.ran').write_text('1')\n        self.assertEqual(double(4), 8)\n",
    )
    .expect("unit test");
    std::fs::write(
        repo.join("tests/integration/test_integration.py"),
        "import pathlib, unittest\nfrom calc import double\nclass IntTest(unittest.TestCase):\n    def test_flow(self):\n        pathlib.Path('.py-int.ran').write_text('1')\n        self.assertEqual(double(10), 20)\n",
    )
    .expect("integration test");

    let (gate_ok, gate_out, gate_err) = run_sh_script(repo, &gate_script, &[]);
    assert!(gate_ok, "Python gate failed:\n{gate_out}\n{gate_err}");
    assert!(
        repo.join(".py-unit.ran").is_file(),
        "unit test must run in gate"
    );
    assert!(
        !repo.join(".py-int.ran").exists(),
        "integration test must not run in pre-merge gate"
    );
    assert!(
        repo.join(".ci-venv").is_dir(),
        "venv cached inside project dir"
    );

    let _ = std::fs::remove_file(repo.join(".py-unit.ran"));
    let (full_ok, full_out, full_err) =
        run_sh_script(repo, &full_script, &[("VERIFY_PUSH_SHA", "abcdef12")]);
    assert!(full_ok, "Python full failed:\n{full_out}\n{full_err}");
    assert!(
        repo.join(".py-unit.ran").is_file(),
        "unit test must run in full"
    );
    assert!(
        repo.join(".py-int.ran").is_file(),
        "integration test must run in full"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".ci-state/last-verified-sha"))
            .unwrap()
            .trim(),
        "abcdef12"
    );
}

#[test]
fn rust_example_project_runs_fast_gate_and_post_merge_full_release_suite() {
    let temp = tempfile::tempdir().expect("tempdir");
    let repo = temp.path();
    init_git_repo(repo);

    let yaml = render_default_gitlab_ci(GitLabStack::Rust);
    let gate_script = extract_job_script(&yaml, ".stack-gate");
    let full_script = extract_job_script(&yaml, ".stack-full");

    std::fs::create_dir_all(repo.join("src")).expect("src");
    std::fs::create_dir_all(repo.join("tests")).expect("tests");
    std::fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"sample_crate\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("Cargo.toml");
    std::fs::write(
        repo.join("src/lib.rs"),
        "/// Adds two integers.\n///\n/// ```\n/// assert_eq!(sample_crate::add(2, 3), 5);\n/// ```\n#[must_use]\npub const fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn unit_adds() {\n        std::fs::write(\".rust-unit.ran\", \"1\").expect(\"marker\");\n        assert_eq!(super::add(2, 2), 4);\n    }\n}\n",
    )
    .expect("lib.rs");
    std::fs::write(
        repo.join("tests/integration.rs"),
        "#[test]\nfn integration_adds() {\n    std::fs::write(\".rust-int.ran\", \"1\").expect(\"marker\");\n    assert_eq!(sample_crate::add(10, 5), 15);\n}\n",
    )
    .expect("integration.rs");

    let (gate_ok, gate_out, gate_err) = run_sh_script(repo, &gate_script, &[]);
    assert!(gate_ok, "Rust gate failed:\n{gate_out}\n{gate_err}");
    assert!(
        repo.join(".rust-unit.ran").is_file(),
        "unit test must run in gate"
    );
    assert!(
        !repo.join(".rust-int.ran").exists(),
        "expensive integration test binary must not run in pre-merge gate"
    );
    assert!(
        !repo.join("target/release").exists(),
        "release build must not run in pre-merge gate"
    );

    let (full_ok, full_out, full_err) =
        run_sh_script(repo, &full_script, &[("VERIFY_PUSH_SHA", "cafebabe")]);
    assert!(full_ok, "Rust full failed:\n{full_out}\n{full_err}");
    assert!(
        repo.join(".rust-int.ran").is_file(),
        "integration test binary must run in post-merge full job"
    );
    assert!(
        repo.join("target/release").is_dir(),
        "release build must run in post-merge full job"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".ci-state/last-verified-sha"))
            .unwrap()
            .trim(),
        "cafebabe"
    );
}
