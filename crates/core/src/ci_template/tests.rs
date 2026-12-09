use super::*;

/// `yaml` (one document) as JSON text, mapping order kept: the workflow checks below read it
/// with Python's standard library, so no YAML module has to be installed (YAML 1.2: `on` stays
/// a key, not `true`). Those checks run on Unix only.
#[cfg(unix)]
fn yaml_to_json(yaml: &str) -> String {
    use yaml_rust2::Yaml;
    fn write(node: &Yaml, out: &mut String) {
        match node {
            Yaml::Hash(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    let key = match key {
                        Yaml::String(s) | Yaml::Real(s) => s.clone(),
                        Yaml::Integer(n) => n.to_string(),
                        Yaml::Boolean(b) => b.to_string(),
                        other => panic!("unexpected YAML key {other:?}"),
                    };
                    out.push_str(&serde_json::to_string(&key).unwrap());
                    out.push(':');
                    write(value, out);
                }
                out.push('}');
            }
            Yaml::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            Yaml::String(s) => out.push_str(&serde_json::to_string(s).unwrap()),
            Yaml::Integer(n) => out.push_str(&n.to_string()),
            Yaml::Real(r) => out.push_str(r),
            Yaml::Boolean(b) => out.push_str(if *b { "true" } else { "false" }),
            Yaml::Null => out.push_str("null"),
            other => panic!("unexpected YAML node {other:?}"),
        }
    }
    let docs = yaml_rust2::YamlLoader::load_from_str(yaml).expect("valid YAML");
    assert_eq!(docs.len(), 1, "one YAML document");
    let mut out = String::new();
    write(&docs[0], &mut out);
    out
}

#[test]
fn forgejo_and_gitea_render_native_workflows() {
    let options = CiTemplateOptions::default()
        .with_base_branch("dev")
        .with_gate_check("pre-merge 'gate'")
        .with_runner("ubuntu-24.04");
    for (render, path) in [
        (
            render_forgejo_actions as fn(_, _) -> _,
            ".forgejo/workflows/ci.yml",
        ),
        (
            render_gitea_actions as fn(_, _) -> _,
            ".gitea/workflows/ci.yml",
        ),
    ] {
        for stack in CiStack::ALL {
            let workflow: RenderedCiTemplate = render(stack, &options);
            assert_eq!(workflow.path, path);
            assert_eq!(workflow.stack, stack);
            assert_eq!(workflow.gate_check, "pre-merge 'gate'");
            let yaml = workflow.content;
            assert!(yaml.contains("name: 'pre-merge ''gate'''"));
            assert!(yaml.contains("branches: ['dev']"));
            assert!(yaml.contains("runs-on: 'ubuntu-24.04'"));
            assert!(yaml.contains("container: ghcr.io/catthehacker/ubuntu:act-22.04"));
            assert!(yaml.contains("cancel-in-progress: true"));
            assert!(yaml.contains("/commits/{sha}/status"));
            assert!(!yaml.contains("X-GitHub-Api-Version"));
            assert!(yaml.contains("uses: https://github.com/actions/checkout@v4"));
            let cache = if path == FORGEJO_WORKFLOW_PATH {
                "https://data.forgejo.org/actions/cache@v4"
            } else {
                "https://github.com/actions/cache@v4"
            };
            assert_eq!(
                yaml.matches(cache).count(),
                if stack == CiStack::Rust { 2 } else { 4 }
            );
            assert!(!yaml.replace("${{", "").contains("{{"));
        }
    }
}

fn entry(name: &str, dir: bool) -> RepoEntry {
    RepoEntry {
        name: name.to_owned(),
        dir,
        link: false,
    }
}

#[test]
fn detects_rust_node_and_python_stacks_and_ignores_directories() {
    assert_eq!(
        detect_stack(&["README.md", "Cargo.toml"]),
        Some(CiStack::Rust)
    );
    assert_eq!(
        detect_stack(&["README.md", "package.json"]),
        Some(CiStack::Node)
    );
    for manifest in [
        "pyproject.toml",
        "requirements.txt",
        "requirements-dev.txt",
        "setup.py",
        "setup.cfg",
        "Pipfile",
        "uv.lock",
        "poetry.lock",
    ] {
        assert_eq!(
            detect_stack(&["README.md", manifest]),
            Some(CiStack::Python),
            "manifest {manifest} must detect Python"
        );
    }
    assert_eq!(detect_stack(&["README.md", "docs"]), None);

    assert_eq!(
        detect_stacks(&["pyproject.toml", "package.json", "Cargo.toml"]),
        vec![CiStack::Rust, CiStack::Node, CiStack::Python]
    );

    let entries = vec![
        entry("Cargo.toml", true),
        entry("package.json", true),
        entry("pyproject.toml", false),
    ];
    assert_eq!(detect_stack_from_entries(&entries), Some(CiStack::Python));

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Cargo.toml")).unwrap();
    assert_eq!(detect_stack_in_dir(dir.path()), None);
    assert_eq!(
        github_actions_for_dir(dir.path(), &CiTemplateOptions::default()),
        None
    );

    std::fs::write(dir.path().join("package.json"), "{}").unwrap();
    let rendered = github_actions_for_dir(dir.path(), &CiTemplateOptions::default()).unwrap();
    assert_eq!(rendered.stack, CiStack::Node);
    assert_eq!(rendered.path, GITHUB_WORKFLOW_PATH);
    assert_eq!(rendered.gate_check, "gate");
}

#[test]
fn options_sanitize_special_yaml_characters_and_fall_back_on_blank() {
    let opts = CiTemplateOptions::github_default()
        .with_base_branch("  ")
        .with_gate_check("")
        .with_runner("   ");
    assert!(opts.base_branch.is_empty());
    assert_eq!(opts.gate_check, "gate");
    assert_eq!(opts.runner, "ubuntu-latest");

    for stack in CiStack::ALL {
        for render in [
            render_github_actions as fn(CiStack, &CiTemplateOptions) -> RenderedCiTemplate,
            render_forgejo_actions,
            render_gitea_actions,
        ] {
            let automatic = render(stack, &opts).content;
            assert!(!automatic.contains("branches:"));
            assert!(automatic.contains("github.base_ref || github.ref_name"));
            assert!(
                automatic.contains("TARGET_BRANCH: ${{ github.event.repository.default_branch }}")
            );
        }
    }

    let custom = CiTemplateOptions::github_default()
        .with_base_branch("release/1.0")
        .with_gate_check("CI: pre-merge 'gate'")
        .with_runner("ubuntu-24.04");
    for stack in CiStack::ALL {
        let rendered = render_github_actions(stack, &custom);
        assert!(rendered.content.contains("branches: ['release/1.0']"));
        assert!(rendered.content.contains("name: 'CI: pre-merge ''gate'''"));
        assert!(rendered.content.contains("runs-on: 'ubuntu-24.04'"));
        let stripped = rendered.content.replace("${{", "");
        assert!(
            !stripped.contains("{{"),
            "{stack:?} still has unreplaced template placeholder"
        );
        for placeholder in [
            "{{branch}}",
            "{{check}}",
            "{{runner}}",
            "{{changes_script}}",
        ] {
            assert!(
                !rendered.content.contains(placeholder),
                "{stack:?} still contains {placeholder}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn rendered_github_workflows_are_valid_yaml_shellchecked_and_lab_free() {
    let check_py = r#"
import json, shutil, subprocess, sys

stack = sys.argv[1]
doc = json.load(sys.stdin)
assert doc["name"] == "CI", doc["name"]
triggers = doc.get("on") or doc.get(True)
assert triggers["pull_request"]["branches"] == ["release/1.0"], triggers
assert triggers["push"]["branches"] == ["release/1.0"], triggers
assert "workflow_dispatch" in triggers, triggers
assert triggers["workflow_dispatch"]["inputs"]["full"]["default"] is True
assert doc["permissions"] == {"contents": "read", "actions": "read"}

conc = doc["concurrency"]
assert conc["cancel-in-progress"] is True, conc
assert "github.event.pull_request.number || github.ref" in conc["group"], conc

jobs = doc["jobs"]
gate_job, full_job = f"{stack}-gate", f"{stack}-full"
for expected in ("changes", "docs-gate", gate_job, "gate", full_job):
    assert expected in jobs, (stack, expected, list(jobs))

assert jobs["changes"]["name"] == "Changes (path filter)"
assert jobs["docs-gate"]["name"] == "Docs only (build & full tests skipped)"
assert jobs["gate"]["name"] == "CI: gate"
assert "gate" in jobs[gate_job]["name"].lower()
assert "full" in jobs[full_job]["name"].lower()

for job_id, job in jobs.items():
    assert job["runs-on"] == "ubuntu-latest", (job_id, job["runs-on"])
    assert "timeout-minutes" in job, job_id
    for step in job["steps"]:
        uses = step.get("uses", "")
        if uses.startswith("actions/checkout@"):
            assert step.get("with", {}).get("persist-credentials") is False, (job_id, step)
        if "run" in step:
            script = step["run"]
            assert "${{" not in script, f"expression interpolation inside run block of {job_id}"
            if shutil.which("shellcheck"):
                res = subprocess.run(
                    ["shellcheck", "-s", "sh", "-S", "warning", "-"],
                    input=script, text=True, capture_output=True,
                )
                assert res.returncode == 0, f"{stack}/{job_id}:\n{res.stdout}\n{res.stderr}"

for target_job in (gate_job, full_job):
    steps = jobs[target_job]["steps"]
    if stack == "rust":
        assert any(s.get("uses", "").startswith("Swatinem/rust-cache@") for s in steps)
    else:
        caches = [s for s in steps if s.get("uses", "").startswith("actions/cache@")]
        assert len(caches) >= 2, f"{stack}/{target_job} must cache dependencies and build outputs"
"#;

    for stack in CiStack::ALL {
        let opts = CiTemplateOptions::github_default()
            .with_base_branch("release/1.0")
            .with_gate_check("CI: gate");
        let rendered = render_github_actions(stack, &opts);
        for forbidden in [
            "nas-gate",
            "self-hosted",
            "forgejo:3000",
            "192.168.",
            ".local:",
            "lab-ci",
        ] {
            assert!(
                !rendered.content.contains(forbidden),
                "{stack:?} mentions private infrastructure {forbidden:?}"
            );
        }
        let mut child = std::process::Command::new("python3")
            .args(["-I", "-c", check_py, stack.as_str()])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write as _;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(yaml_to_json(&rendered.content).as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{stack:?} YAML/shellcheck validation failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Runs rendered GitHub Actions workflow YAML against a real local git repository, evaluating the
/// YAML's own job `needs`, `if:` conditions, `env:` bindings and `run:` shell scripts.
#[cfg(unix)]
mod harness {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum JobResult {
        Success,
        Failure,
        Skipped,
    }

    impl JobResult {
        pub const fn as_gh_str(&self) -> &'static str {
            match self {
                Self::Success => "success",
                Self::Failure => "failure",
                Self::Skipped => "skipped",
            }
        }
    }

    #[derive(Debug)]
    pub struct WorkflowRunReport {
        pub jobs: BTreeMap<String, (String, JobResult)>,
        pub outputs: BTreeMap<String, BTreeMap<String, String>>,
        pub step_summary: String,
        pub logs: String,
    }

    impl WorkflowRunReport {
        pub fn result(&self, job_id: &str) -> &JobResult {
            &self
                .jobs
                .get(job_id)
                .unwrap_or_else(|| panic!("unknown job {job_id} in {:?}", self.jobs))
                .1
        }

        pub fn status_name(&self, job_id: &str) -> &str {
            &self.jobs[job_id].0
        }
    }

    #[derive(Clone, Default)]
    pub struct FakeRunsServer {
        runs: Arc<Mutex<Vec<(u64, String, String)>>>,
        statuses: Arc<Mutex<BTreeMap<String, Vec<serde_json::Value>>>>,
    }

    impl FakeRunsServer {
        pub fn record_push_run(&self, id: u64, head_sha: &str, conclusion: &str) {
            self.runs
                .lock()
                .unwrap()
                .insert(0, (id, head_sha.to_owned(), conclusion.to_owned()));
        }

        pub fn record_statuses(&self, sha: &str, statuses: Vec<serde_json::Value>) {
            self.statuses
                .lock()
                .unwrap()
                .insert(sha.to_owned(), statuses);
        }

        pub fn serve(&self) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = format!("http://{}", listener.local_addr().unwrap());
            let runs = Arc::clone(&self.runs);
            let statuses = Arc::clone(&self.statuses);
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut buf = [0_u8; 4096];
                    let size = stream.read(&mut buf).unwrap_or_default();
                    let request = String::from_utf8_lossy(&buf[..size]);
                    let path = request.split_whitespace().nth(1).unwrap_or_default();
                    let items: Vec<serde_json::Value> = runs
                        .lock()
                        .unwrap()
                        .iter()
                        .map(|(id, sha, conclusion)| {
                            serde_json::json!({
                                "id": id,
                                "head_sha": sha,
                                "event": "push",
                                "status": "completed",
                                "conclusion": conclusion,
                            })
                        })
                        .collect();
                    let body = if let Some((sha, _)) = path
                        .strip_prefix("/repos/example/project/commits/")
                        .and_then(|path| path.split_once("/status?"))
                    {
                        let statuses = statuses.lock().unwrap();
                        serde_json::json!({ "statuses": statuses.get(sha) })
                    } else {
                        serde_json::json!({ "workflow_runs": items })
                    }
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            addr
        }
    }

    pub const DEFAULT_BRANCH: &str = "trunk";

    pub struct ExampleHarness {
        _tmp: tempfile::TempDir,
        pub repo_dir: PathBuf,
        pub cache_dir: PathBuf,
        pub rendered: RenderedCiTemplate,
        pub server: FakeRunsServer,
        pub api_url: String,
        next_run_id: u64,
    }

    impl ExampleHarness {
        pub fn new(initial_files: &[(&str, &str)]) -> (Self, String) {
            let tmp = tempfile::tempdir().unwrap();
            let repo_dir = tmp.path().join("repo");
            let cache_dir = tmp.path().join("cache");
            std::fs::create_dir_all(&repo_dir).unwrap();
            std::fs::create_dir_all(&cache_dir).unwrap();
            git(&repo_dir, &["init", "-q", "-b", DEFAULT_BRANCH]);
            let g0 = commit_files(&repo_dir, initial_files, "Initial project");
            let rendered =
                github_actions_for_dir(&repo_dir, &CiTemplateOptions::default()).unwrap();
            let server = FakeRunsServer::default();
            let api_url = server.serve();
            (
                Self {
                    _tmp: tmp,
                    repo_dir,
                    cache_dir,
                    rendered,
                    server,
                    api_url,
                    next_run_id: 1,
                },
                g0,
            )
        }

        fn alloc_run_id(&mut self) -> u64 {
            let id = self.next_run_id;
            self.next_run_id += 1;
            id
        }

        pub fn run_push(&mut self, head_sha: &str) -> (u64, WorkflowRunReport) {
            let run_id = self.alloc_run_id();
            let report = execute_workflow(
                &self.rendered.content,
                &self.repo_dir,
                &self.cache_dir,
                &Event {
                    name: "push",
                    head_sha,
                    branch: DEFAULT_BRANCH,
                    pr_base_sha: None,
                    input_full: None,
                    run_id,
                    api_url: &self.api_url,
                },
            );
            (run_id, report)
        }

        pub fn run_pr(&mut self, base_sha: &str, head_sha: &str) -> WorkflowRunReport {
            let run_id = self.alloc_run_id();
            execute_workflow(
                &self.rendered.content,
                &self.repo_dir,
                &self.cache_dir,
                &Event {
                    name: "pull_request",
                    head_sha,
                    branch: DEFAULT_BRANCH,
                    pr_base_sha: Some(base_sha),
                    input_full: None,
                    run_id,
                    api_url: &self.api_url,
                },
            )
        }

        pub fn run_manual(&mut self, head_sha: &str, full: &str) -> WorkflowRunReport {
            let run_id = self.alloc_run_id();
            execute_workflow(
                &self.rendered.content,
                &self.repo_dir,
                &self.cache_dir,
                &Event {
                    name: "workflow_dispatch",
                    head_sha,
                    branch: DEFAULT_BRANCH,
                    pr_base_sha: None,
                    input_full: Some(full),
                    run_id,
                    api_url: &self.api_url,
                },
            )
        }
    }

    pub struct Event<'a> {
        pub name: &'a str,
        pub head_sha: &'a str,
        pub branch: &'a str,
        pub pr_base_sha: Option<&'a str>,
        pub input_full: Option<&'a str>,
        pub run_id: u64,
        pub api_url: &'a str,
    }

    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "tester@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "tester@example.com")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    pub fn commit_files(dir: &Path, files: &[(&str, &str)], msg: &str) -> String {
        for (rel, content) in files {
            let full = dir.join(rel);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&full, content).unwrap();
        }
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", msg]);
        git(dir, &["rev-parse", "HEAD"])
    }

    fn parse_workflow_jobs(yaml_text: &str) -> Vec<serde_json::Value> {
        let parse_py = r#"
import json, sys
doc = json.load(sys.stdin)
out = []
for job_id, job in doc["jobs"].items():
    needs = job.get("needs") or []
    if isinstance(needs, str):
        needs = [needs]
    steps = [
        {
            "id": s.get("id", ""),
            "env": {k: str(v) for k, v in (s.get("env") or {}).items()},
            "run": s["run"],
        }
        for s in job.get("steps", []) if "run" in s
    ]
    out.append({
        "id": job_id,
        "name": str(job.get("name", job_id)),
        "needs": needs,
        "if": str(job.get("if", "")),
        "env": {k: str(v) for k, v in (job.get("env") or {}).items()},
        "outputs": {k: str(v) for k, v in (job.get("outputs") or {}).items()},
        "steps": steps,
    })
print(json.dumps(out))
"#;
        let mut child = Command::new("python3")
            .args(["-I", "-c", parse_py])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(yaml_to_json(yaml_text).as_bytes())
            .unwrap();
        let parsed_out = child.wait_with_output().unwrap();
        assert!(
            parsed_out.status.success(),
            "YAML parse failed: {}",
            String::from_utf8_lossy(&parsed_out.stderr)
        );
        serde_json::from_slice(&parsed_out.stdout).unwrap()
    }

    struct EvalCtx<'a> {
        event: &'a Event<'a>,
        job_results: BTreeMap<String, (String, JobResult)>,
        job_outputs: BTreeMap<String, BTreeMap<String, String>>,
    }

    pub fn execute_workflow(
        yaml_text: &str,
        repo_dir: &Path,
        cache_dir: &Path,
        event: &Event<'_>,
    ) -> WorkflowRunReport {
        let jobs = parse_workflow_jobs(yaml_text);
        let run_root = tempfile::tempdir().unwrap();
        let work_dir = run_root.path().join("work");
        let status = Command::new("git")
            .args([
                "clone",
                "-q",
                "--no-local",
                repo_dir.to_str().unwrap(),
                work_dir.to_str().unwrap(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        git(&work_dir, &["checkout", "-q", event.head_sha]);

        let summary_file = run_root.path().join("step_summary.md");
        std::fs::write(&summary_file, "").unwrap();
        let mut ctx = EvalCtx {
            event,
            job_results: BTreeMap::new(),
            job_outputs: BTreeMap::new(),
        };
        let mut all_logs = String::new();

        for job in &jobs {
            run_single_job(
                job,
                &work_dir,
                cache_dir,
                run_root.path(),
                &summary_file,
                &mut ctx,
                &mut all_logs,
            );
        }

        WorkflowRunReport {
            jobs: ctx.job_results,
            outputs: ctx.job_outputs,
            step_summary: std::fs::read_to_string(&summary_file).unwrap_or_default(),
            logs: all_logs,
        }
    }

    fn run_single_job(
        job: &serde_json::Value,
        work_dir: &Path,
        cache_dir: &Path,
        run_root: &Path,
        summary_file: &Path,
        ctx: &mut EvalCtx<'_>,
        all_logs: &mut String,
    ) {
        let job_id = job["id"].as_str().unwrap().to_owned();
        let job_name = job["name"].as_str().unwrap().to_owned();
        let needs: Vec<&str> = job["needs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let cond = job["if"].as_str().unwrap();

        if !eval_job_if(cond, &needs, ctx) {
            ctx.job_results
                .insert(job_id.clone(), (job_name, JobResult::Skipped));
            ctx.job_outputs.insert(job_id, BTreeMap::new());
            return;
        }

        restore_caches(cache_dir, work_dir);
        let job_env = eval_env_map(job["env"].as_object().unwrap(), ctx, &BTreeMap::new());
        let mut step_outputs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut failed = false;
        let path_env = runner_path();

        for step in job["steps"].as_array().unwrap() {
            let step_id = step["id"].as_str().unwrap().to_owned();
            let mut env_vars = job_env.clone();
            env_vars.extend(eval_env_map(
                step["env"].as_object().unwrap(),
                ctx,
                &step_outputs,
            ));
            let out_file = run_root.join(format!("out_{job_id}_{step_id}"));
            std::fs::write(&out_file, "").unwrap();

            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-c")
                .arg(step["run"].as_str().unwrap())
                .current_dir(work_dir)
                .env("PATH", &path_env)
                .env("GITHUB_ACTIONS", "true")
                .env("GITHUB_OUTPUT", &out_file)
                .env("GITHUB_STEP_SUMMARY", summary_file)
                .env("CARGO_TARGET_DIR", cache_dir.join("cargo-target"));
            for (k, v) in &env_vars {
                cmd.env(k, v);
            }
            let out = cmd.output().unwrap();
            all_logs.push_str(&format!(
                "--- [{job_id}] ---\n{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
            if !step_id.is_empty() {
                let raw = std::fs::read_to_string(&out_file).unwrap();
                step_outputs.insert(step_id, parse_github_output(&raw));
            }
            if !out.status.success() {
                failed = true;
                break;
            }
        }

        if !failed {
            save_caches(work_dir, cache_dir);
        }
        let mut resolved = BTreeMap::new();
        for (k, expr) in job["outputs"].as_object().unwrap() {
            resolved.insert(
                k.clone(),
                eval_expr(expr.as_str().unwrap(), ctx, &step_outputs),
            );
        }
        ctx.job_outputs.insert(job_id.clone(), resolved);
        let res = if failed {
            JobResult::Failure
        } else {
            JobResult::Success
        };
        ctx.job_results.insert(job_id, (job_name, res));
    }

    fn runner_path() -> String {
        let mut path_env = std::env::var("PATH").unwrap_or_default();
        if let Ok(home) = std::env::var("HOME") {
            let cargo_bin = PathBuf::from(home).join(".cargo/bin");
            if cargo_bin.is_dir() {
                path_env = format!("{}:{path_env}", cargo_bin.display());
            }
        }
        path_env
    }

    fn restore_caches(cache_dir: &Path, work_dir: &Path) {
        for name in [".venv", "dist"] {
            let (cached, dst) = (cache_dir.join(name), work_dir.join(name));
            if cached.exists() && !dst.exists() {
                copy_tree(&cached, &dst);
            }
        }
    }

    fn save_caches(work_dir: &Path, cache_dir: &Path) {
        for name in [".venv", "dist"] {
            let (src, dst) = (work_dir.join(name), cache_dir.join(name));
            if src.exists() {
                let _ = std::fs::remove_dir_all(&dst);
                copy_tree(&src, &dst);
            }
        }
    }

    fn copy_tree(src: &Path, dst: &Path) {
        let status = Command::new("cp")
            .args(["-a", src.to_str().unwrap(), dst.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn parse_github_output(raw: &str) -> BTreeMap<String, String> {
        raw.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    fn eval_env_map(
        obj: &serde_json::Map<String, serde_json::Value>,
        ctx: &EvalCtx<'_>,
        step_outputs: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> BTreeMap<String, String> {
        obj.iter()
            .map(|(k, v)| (k.clone(), eval_expr(v.as_str().unwrap(), ctx, step_outputs)))
            .collect()
    }

    fn eval_expr(
        raw: &str,
        ctx: &EvalCtx<'_>,
        step_outputs: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> String {
        let Some(inner) = raw
            .trim()
            .strip_prefix("${{")
            .and_then(|s| s.strip_suffix("}}"))
            .map(str::trim)
        else {
            return raw.to_owned();
        };
        match inner {
            "github.event_name" => ctx.event.name.to_owned(),
            "github.base_ref" | "(github.base_ref || github.ref_name)" => {
                ctx.event.branch.to_owned()
            }
            "github.event.repository.default_branch" => DEFAULT_BRANCH.to_owned(),
            "github.event.pull_request.head.sha || github.sha" => ctx.event.head_sha.to_owned(),
            "github.event.pull_request.base.sha" => {
                ctx.event.pr_base_sha.unwrap_or_default().to_owned()
            }
            "inputs.full" => ctx.event.input_full.unwrap_or_default().to_owned(),
            "github.api_url" => ctx.event.api_url.to_owned(),
            "github.repository" => "example/project".to_owned(),
            "github.run_id" => ctx.event.run_id.to_string(),
            "github.token" => "test-token".to_owned(),
            other => {
                if let Some(rest) = other.strip_prefix("steps.") {
                    let p: Vec<&str> = rest.split('.').collect();
                    if p.len() == 3 && p[1] == "outputs" {
                        return step_outputs
                            .get(p[0])
                            .and_then(|m| m.get(p[2]))
                            .cloned()
                            .unwrap_or_default();
                    }
                }
                if let Some(rest) = other.strip_prefix("needs.") {
                    let p: Vec<&str> = rest.split('.').collect();
                    if p.len() == 2 && p[1] == "result" {
                        return ctx
                            .job_results
                            .get(p[0])
                            .map(|(_, r)| r.as_gh_str().to_owned())
                            .unwrap_or_default();
                    }
                    if p.len() == 3 && p[1] == "outputs" {
                        return ctx
                            .job_outputs
                            .get(p[0])
                            .and_then(|m| m.get(p[2]))
                            .cloned()
                            .unwrap_or_default();
                    }
                }
                panic!("unsupported workflow expression in harness: {other}");
            }
        }
    }

    fn eval_job_if(cond: &str, needs: &[&str], ctx: &EvalCtx<'_>) -> bool {
        let uses_always = cond.contains("always()");
        if !uses_always
            && needs
                .iter()
                .any(|n| ctx.job_results.get(*n).map(|(_, r)| r) != Some(&JobResult::Success))
        {
            return false;
        }
        if cond.trim().is_empty() {
            return true;
        }
        if cond.starts_with("github.event_name == 'workflow_dispatch' || ") {
            let branch_check = cond.split_once(" || ").unwrap().1;
            return ctx.event.name == "workflow_dispatch" || eval_job_if(branch_check, needs, ctx);
        }
        cond.split("&&").map(str::trim).all(|clause| {
            if clause == "always()" {
                return true;
            }
            let (lhs, op_eq, rhs) = if let Some((l, r)) = clause.split_once("==") {
                (l.trim(), true, r.trim())
            } else if let Some((l, r)) = clause.split_once("!=") {
                (l.trim(), false, r.trim())
            } else {
                panic!("unsupported if clause: {clause}");
            };
            let lhs_val = eval_expr(&format!("${{{{ {lhs} }}}}"), ctx, &BTreeMap::new());
            let rhs_val = match rhs.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                Some(literal) => literal.to_owned(),
                None => eval_expr(&format!("${{{{ {rhs} }}}}"), ctx, &BTreeMap::new()),
            };
            if op_eq {
                lhs_val == rhs_val
            } else {
                lhs_val != rhs_val
            }
        })
    }
}

#[cfg(unix)]
#[test]
fn native_actions_use_only_verified_pushes_as_the_merge_baseline() {
    use harness::*;
    use serde_json::json;

    for forge in [ActionsForge::Forgejo, ActionsForge::Gitea] {
        let (mut h, baseline) = ExampleHarness::new(&[
            ("package.json", "{}\n"),
            (".gitoodo/gate.sh", "echo fast-check\n"),
            (".gitoodo/full.sh", "echo full-check\n"),
        ]);
        let stack = h.rendered.stack;
        h.rendered = render_actions(forge, stack, &CiTemplateOptions::default());
        let full = format!("gate / {} (push)", stack.full_job_name());
        h.server.record_statuses(
            &baseline,
            vec![json!({"context": full, "status": "success", "description": "Successful in 2s"})],
        );

        let code = commit_files(&h.repo_dir, &[("index.js", "let version = 2;\n")], "Code");
        let pr = h.run_pr(&baseline, &code);
        assert_eq!(pr.result("gate"), &JobResult::Success, "{}", pr.logs);
        assert_eq!(pr.result("node-gate"), &JobResult::Success);
        assert_eq!(pr.result("node-full"), &JobResult::Skipped);

        h.server.record_statuses(
            &code,
            vec![
                json!({"context": full, "status": "failure", "description": "Has been cancelled"}),
                json!({"context": format!("gate / {DOCS_JOB_NAME} (push)"), "status": "success", "description": "Has been skipped"}),
                json!({"context": format!("gate / {} (workflow_dispatch)", stack.full_job_name()), "status": "success", "description": "Successful in 2s"}),
            ],
        );
        let docs = commit_files(&h.repo_dir, &[("README.md", "# Readme\n")], "Docs");
        let (_, bundled) = h.run_push(&docs);
        assert_eq!(
            bundled.result("node-full"),
            &JobResult::Success,
            "{}",
            bundled.logs
        );
        assert_eq!(bundled.outputs["changes"]["scope"], "code");
        h.server.record_statuses(
            &docs,
            vec![json!({"context": full, "status": "success", "description": "Successful in 3s"})],
        );

        let next_docs = commit_files(&h.repo_dir, &[("manual/usage.md", "# Usage\n")], "Docs");
        let (_, docs_push) = h.run_push(&next_docs);
        assert_eq!(
            docs_push.result("docs-gate"),
            &JobResult::Success,
            "{}",
            docs_push.logs
        );
        assert_eq!(docs_push.result("node-gate"), &JobResult::Skipped);
        assert_eq!(docs_push.result("node-full"), &JobResult::Skipped);

        let manual = h.run_manual(&next_docs, "");
        assert_eq!(
            manual.result("node-full"),
            &JobResult::Success,
            "{}",
            manual.logs
        );
        let fast_only = h.run_manual(&next_docs, "false");
        assert_eq!(fast_only.result("node-gate"), &JobResult::Success);
        assert_eq!(fast_only.result("node-full"), &JobResult::Skipped);
    }
}

#[cfg(unix)]
#[test]
fn rust_example_project_covers_docs_code_merge_sequence_and_manual_start() {
    use harness::*;

    let (mut h, g0) = ExampleHarness::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"sample_rust\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn unit_adds() {\n        assert_eq!(add(2, 3), 5);\n    }\n}\n",
        ),
        (
            "tests/integration.rs",
            "#[test]\nfn integration_adds() {\n    assert_eq!(sample_rust::add(10, 20), 30);\n}\n",
        ),
        ("README.md", "# Sample Rust\n"),
    ]);
    assert_eq!(h.rendered.stack, CiStack::Rust);

    // 1. Baseline push on the default branch: both gate and full post-merge build/integration run.
    let (id_g0, r_g0) = h.run_push(&g0);
    assert_eq!(r_g0.result("docs-gate"), &JobResult::Skipped);
    assert_eq!(
        r_g0.result("rust-gate"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert_eq!(
        r_g0.result("rust-full"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert_eq!(r_g0.result("gate"), &JobResult::Skipped);
    assert!(
        h.cache_dir
            .join("cargo-target/release/libsample_rust.rlib")
            .exists()
    );
    h.server.record_push_run(id_g0, &g0, "success");

    // 2. Pure documentation PR (including German umlaut path) + conflict marker check.
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-docs", &g0]);
    let pr_docs = commit_files(
        &h.repo_dir,
        &[
            ("README.md", "# Sample Rust\n\nUpdated docs.\n"),
            ("manual/Übersicht.md", "Architektur-Überblick.\n"),
        ],
        "Update documentation",
    );
    let r_docs_pr = h.run_pr(&g0, &pr_docs);
    assert_eq!(
        r_docs_pr.result("docs-gate"),
        &JobResult::Success,
        "{}",
        r_docs_pr.logs
    );
    assert_eq!(r_docs_pr.outputs["changes"]["scope"].as_str(), "docs-only");
    assert_eq!(
        r_docs_pr.status_name("docs-gate"),
        "Docs only (build & full tests skipped)"
    );
    assert_eq!(r_docs_pr.result("rust-gate"), &JobResult::Skipped);
    assert_eq!(r_docs_pr.result("rust-full"), &JobResult::Skipped);
    assert_eq!(r_docs_pr.result("gate"), &JobResult::Success);
    assert!(
        r_docs_pr
            .step_summary
            .contains("skipped (docs-only change)")
    );

    git(&h.repo_dir, &["mv", "src/lib.rs", "manual/module.md"]);
    let renamed = commit_files(&h.repo_dir, &[], "Move library into documentation");
    let r_renamed = h.run_pr(&pr_docs, &renamed);
    assert_eq!(r_renamed.result("rust-gate"), &JobResult::Failure);
    git(
        &h.repo_dir,
        &["checkout", "-q", "-b", "pr-conflict", &pr_docs],
    );

    let pr_conflict = commit_files(
        &h.repo_dir,
        &[(
            "README.md",
            "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> main\n",
        )],
        "Broken doc conflict",
    );
    let r_conflict = h.run_pr(&g0, &pr_conflict);
    assert_eq!(r_conflict.result("docs-gate"), &JobResult::Failure);
    assert_eq!(r_conflict.result("gate"), &JobResult::Failure);

    // 3. Code change PR: runs cheap rust-gate, skips expensive rust-full.
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-code", &g0]);
    let pr_code = commit_files(
        &h.repo_dir,
        &[(
            "src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn triple(x: i32) -> i32 {\n    x * 3\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn unit_adds_and_triples() {\n        assert_eq!(add(2, 3), 5);\n        assert_eq!(triple(4), 12);\n    }\n}\n",
        )],
        "Add triple()",
    );
    let r_code_pr = h.run_pr(&g0, &pr_code);
    assert_eq!(r_code_pr.result("docs-gate"), &JobResult::Skipped);
    assert_eq!(
        r_code_pr.result("rust-gate"),
        &JobResult::Success,
        "{}",
        r_code_pr.logs
    );
    assert_eq!(r_code_pr.result("rust-full"), &JobResult::Skipped);
    assert_eq!(r_code_pr.result("gate"), &JobResult::Success);
    assert!(!r_code_pr.logs.contains("cargo build --workspace --release"));

    // 4. Consecutive merges M1 (cancelled code merge) + M2 (docs merge) -> bundled full run on M2;
    //    then M3 (docs merge) -> skips build and tests; then manual dispatch runs full suite.
    git(&h.repo_dir, &["checkout", "-q", DEFAULT_BRANCH]);
    git(&h.repo_dir, &["merge", "-q", "--ff-only", &pr_code]);
    let m1 = git(&h.repo_dir, &["rev-parse", "HEAD"]);
    h.server.record_push_run(99, &m1, "cancelled");

    let m2 = commit_files(&h.repo_dir, &[("CHANGELOG.md", "- triple()\n")], "Docs");
    let (id_m2, r_m2) = h.run_push(&m2);
    assert_eq!(r_m2.result("docs-gate"), &JobResult::Skipped);
    assert_eq!(
        r_m2.result("rust-gate"),
        &JobResult::Success,
        "{}",
        r_m2.logs
    );
    assert_eq!(
        r_m2.result("rust-full"),
        &JobResult::Success,
        "{}",
        r_m2.logs
    );
    assert!(r_m2.logs.contains("test integration_adds ... ok"));
    h.server.record_push_run(id_m2, &m2, "success");

    let m3 = commit_files(&h.repo_dir, &[("manual/notes.md", "Notes.\n")], "Docs");
    let (_, r_m3) = h.run_push(&m3);
    assert_eq!(r_m3.result("docs-gate"), &JobResult::Success);
    assert_eq!(r_m3.result("rust-gate"), &JobResult::Skipped);
    assert_eq!(r_m3.result("rust-full"), &JobResult::Skipped);

    let r_manual = h.run_manual(&m3, "true");
    assert_eq!(r_manual.result("rust-gate"), &JobResult::Success);
    assert_eq!(r_manual.result("rust-full"), &JobResult::Success);
}

#[cfg(unix)]
#[test]
fn node_example_project_covers_docs_code_merge_sequence_and_manual_start() {
    use harness::*;

    let pkg_json = r#"{
  "name": "sample-node",
  "version": "1.0.0",
  "scripts": {
    "lint": "node --check src/index.js",
    "typecheck": "node -e \"const m = require('./src/index.js'); if (typeof m.sum !== 'function') process.exit(1);\"",
    "test:unit": "node -e \"const assert = require('assert'); const { sum } = require('./src/index.js'); assert.strictEqual(sum(2, 3), 5);\"",
    "build": "node -e \"const fs = require('fs'); fs.mkdirSync('dist', { recursive: true }); fs.copyFileSync('src/index.js', 'dist/bundle.js');\"",
    "test:e2e": "node -e \"const assert = require('assert'); const { sum } = require('./dist/bundle.js'); assert.strictEqual(sum(20, 22), 42);\""
  }
}
"#;
    let (mut h, g0) = ExampleHarness::new(&[
        ("package.json", pkg_json),
        ("src/index.js", "exports.sum = (a, b) => a + b;\n"),
        ("README.md", "# Sample Node\n"),
    ]);
    assert_eq!(h.rendered.stack, CiStack::Node);

    // 1. Baseline push on the default branch: builds dist/bundle.js and runs test:e2e.
    let (id_g0, r_g0) = h.run_push(&g0);
    assert_eq!(
        r_g0.result("node-gate"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert_eq!(
        r_g0.result("node-full"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert!(h.cache_dir.join("dist/bundle.js").is_file());
    h.server.record_push_run(id_g0, &g0, "success");

    // 2. Docs-only PR: neither node-gate nor node-full runs; required gate passes.
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-docs", &g0]);
    let pr_docs = commit_files(
        &h.repo_dir,
        &[("packages/client/README.md", "Example\n=======\n")],
        "Guide",
    );
    let r_docs = h.run_pr(&g0, &pr_docs);
    assert_eq!(r_docs.result("docs-gate"), &JobResult::Success);
    assert_eq!(r_docs.result("node-gate"), &JobResult::Skipped);
    assert_eq!(r_docs.result("node-full"), &JobResult::Skipped);
    assert_eq!(r_docs.result("gate"), &JobResult::Success);

    let invalid = commit_files(&h.repo_dir, &[("package.json", "{")], "Invalid manifest");
    assert_eq!(h.run_pr(&g0, &invalid).result("gate"), &JobResult::Failure);

    let scripts = r#"{"scripts":{"test":"exit 1","test:full":"echo full-suite"}}"#;
    let suites = commit_files(&h.repo_dir, &[("package.json", scripts)], "Separate suites");
    assert_eq!(h.run_pr(&g0, &suites).result("gate"), &JobResult::Success);
    let full = h.run_manual(&suites, "true");
    assert_eq!(full.result("node-full"), &JobResult::Success);
    assert!(full.logs.contains("npm run test:full"));

    // 3. Broken code PR fails gate; fixed code PR runs only node-gate (skips build & test:e2e).
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-code", &g0]);
    let pr_broken = commit_files(
        &h.repo_dir,
        &[("src/index.js", "exports.sum = (a, b) => a - b;\n")],
        "Broken sum",
    );
    let r_broken = h.run_pr(&g0, &pr_broken);
    assert_eq!(r_broken.result("node-gate"), &JobResult::Failure);
    assert_eq!(r_broken.result("gate"), &JobResult::Failure);

    let pr_fixed = commit_files(
        &h.repo_dir,
        &[(
            "src/index.js",
            "exports.sum = (a, b) => a + b;\nexports.double = (x) => x * 2;\n",
        )],
        "Fix sum and add double",
    );
    let r_code = h.run_pr(&g0, &pr_fixed);
    assert_eq!(
        r_code.result("node-gate"),
        &JobResult::Success,
        "{}",
        r_code.logs
    );
    assert_eq!(r_code.result("node-full"), &JobResult::Skipped);
    assert_eq!(r_code.result("gate"), &JobResult::Success);
    assert!(!r_code.logs.contains("npm run build"));
    assert!(!r_code.logs.contains("npm run test:e2e"));

    // 4. Consecutive merges + docs follow-up + manual dispatch (fast-only vs full).
    git(&h.repo_dir, &["checkout", "-q", DEFAULT_BRANCH]);
    git(&h.repo_dir, &["merge", "-q", "--ff-only", &pr_fixed]);
    let m1 = git(&h.repo_dir, &["rev-parse", "HEAD"]);
    h.server.record_push_run(99, &m1, "cancelled");

    let m2 = commit_files(&h.repo_dir, &[("README.md", "# v1.1\n")], "Docs");
    let (id_m2, r_m2) = h.run_push(&m2);
    assert_eq!(r_m2.result("node-gate"), &JobResult::Success);
    assert_eq!(r_m2.result("node-full"), &JobResult::Success);
    assert!(r_m2.logs.contains("npm run build") && r_m2.logs.contains("npm run test:e2e"));
    h.server.record_push_run(id_m2, &m2, "success");

    let m3 = commit_files(&h.repo_dir, &[("CHANGELOG.md", "- v1.1\n")], "Changelog");
    let (_, r_m3) = h.run_push(&m3);
    assert_eq!(r_m3.result("docs-gate"), &JobResult::Success);
    assert_eq!(r_m3.result("node-gate"), &JobResult::Skipped);
    assert_eq!(r_m3.result("node-full"), &JobResult::Skipped);

    let r_manual_fast = h.run_manual(&m3, "false");
    assert_eq!(r_manual_fast.result("node-gate"), &JobResult::Success);
    assert_eq!(r_manual_fast.result("node-full"), &JobResult::Skipped);

    let r_manual_full = h.run_manual(&m3, "true");
    assert_eq!(r_manual_full.result("node-gate"), &JobResult::Success);
    assert_eq!(r_manual_full.result("node-full"), &JobResult::Success);
}

#[cfg(unix)]
#[test]
fn python_example_project_covers_docs_code_merge_sequence_and_manual_start() {
    use harness::*;

    let (mut h, g0) = ExampleHarness::new(&[
        (
            "pyproject.toml",
            "[project]\nname = \"sample-py\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\ndependencies = []\n",
        ),
        (
            "src/sample_py/__init__.py",
            "def calc(x: int) -> int:\n    return x * 2\n",
        ),
        (
            "tests/unit/test_calc.py",
            "import unittest\nfrom sample_py import calc\n\nclass UnitCalcTest(unittest.TestCase):\n    def test_calc(self):\n        self.assertEqual(calc(6), 12)\n",
        ),
        (
            "tests/integration/test_pipeline.py",
            "import unittest\nfrom sample_py import calc\n\nclass IntegrationPipelineTest(unittest.TestCase):\n    def test_pipeline(self):\n        self.assertEqual(calc(calc(5)), 20)\n",
        ),
        ("README.md", "# Sample Python\n"),
    ]);
    assert_eq!(h.rendered.stack, CiStack::Python);

    // 1. Baseline push on the default branch: populates .venv cache, runs unit + integration tests and builds dist/.
    let (id_g0, r_g0) = h.run_push(&g0);
    assert_eq!(
        r_g0.result("python-gate"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert_eq!(
        r_g0.result("python-full"),
        &JobResult::Success,
        "{}",
        r_g0.logs
    );
    assert!(h.cache_dir.join(".venv/bin/python").exists());
    assert!(
        std::fs::read_dir(h.cache_dir.join("dist"))
            .unwrap()
            .next()
            .is_some()
    );
    h.server.record_push_run(id_g0, &g0, "success");

    // 2. Docs-only PR: skips python-gate and python-full; required gate succeeds.
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-docs", &g0]);
    let pr_docs = commit_files(&h.repo_dir, &[("README.md", "# Docs\n")], "Update README");
    let r_docs = h.run_pr(&g0, &pr_docs);
    assert_eq!(r_docs.result("docs-gate"), &JobResult::Success);
    assert_eq!(r_docs.result("python-gate"), &JobResult::Skipped);
    assert_eq!(r_docs.result("python-full"), &JobResult::Skipped);
    assert_eq!(r_docs.result("gate"), &JobResult::Success);

    let broken_conf = commit_files(
        &h.repo_dir,
        &[("manual/conf.py", "def broken(:\n")],
        "Break documentation build configuration",
    );
    let r_conf = h.run_pr(&pr_docs, &broken_conf);
    assert_eq!(r_conf.result("python-gate"), &JobResult::Failure);
    assert_eq!(r_conf.result("gate"), &JobResult::Failure);

    // 3. Code PR: reuses cached .venv, runs fast unit tests only, skips integration & package build.
    git(&h.repo_dir, &["checkout", "-q", "-b", "pr-code", &g0]);
    let pr_code = commit_files(
        &h.repo_dir,
        &[(
            "src/sample_py/__init__.py",
            "def calc(x: int) -> int:\n    return x * 2\n\ndef inc(x: int) -> int:\n    return x + 1\n",
        )],
        "Add inc()",
    );
    let r_code = h.run_pr(&g0, &pr_code);
    assert_eq!(
        r_code.result("python-gate"),
        &JobResult::Success,
        "{}",
        r_code.logs
    );
    assert_eq!(r_code.result("python-full"), &JobResult::Skipped);
    assert_eq!(r_code.result("gate"), &JobResult::Success);
    assert!(!r_code.logs.contains("python3 -m venv .venv"));
    assert!(!r_code.logs.contains("tests/integration"));

    // 4. Consecutive merges + docs follow-up + manual dispatch.
    git(&h.repo_dir, &["checkout", "-q", DEFAULT_BRANCH]);
    git(&h.repo_dir, &["merge", "-q", "--ff-only", &pr_code]);
    let m1 = git(&h.repo_dir, &["rev-parse", "HEAD"]);
    h.server.record_push_run(99, &m1, "cancelled");

    let m2 = commit_files(
        &h.repo_dir,
        &[("manual/api.md", "inc(x)\n")],
        "Document inc",
    );
    let (id_m2, r_m2) = h.run_push(&m2);
    assert_eq!(
        r_m2.result("python-gate"),
        &JobResult::Success,
        "{}",
        r_m2.logs
    );
    assert_eq!(
        r_m2.result("python-full"),
        &JobResult::Success,
        "{}",
        r_m2.logs
    );
    assert!(r_m2.logs.contains("unittest discover -s tests/integration"));
    h.server.record_push_run(id_m2, &m2, "success");

    let m3 = commit_files(&h.repo_dir, &[("LICENSE", "MIT\n")], "Add LICENSE");
    let (_, r_m3) = h.run_push(&m3);
    assert_eq!(r_m3.result("docs-gate"), &JobResult::Success);
    assert_eq!(r_m3.result("python-gate"), &JobResult::Skipped);
    assert_eq!(r_m3.result("python-full"), &JobResult::Skipped);

    let r_manual = h.run_manual(&m3, "true");
    assert_eq!(r_manual.result("python-gate"), &JobResult::Success);
    assert_eq!(r_manual.result("python-full"), &JobResult::Success);
}
