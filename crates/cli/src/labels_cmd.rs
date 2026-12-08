//! `gitoodo labels migrate <account> <owner/repo> [--yes]`: switch an active repo from legacy
//! label names to the catalog (#464). Without `--yes` it only prints the preview.

use gitoodo_core::orchestration::activation::{self, MigrationError};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::store::settings::load_settings;
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub struct MigrateArgs {
    pub account: String,
    pub repo: String,
    pub confirmed: bool,
}

/// # Errors
/// Wrong words or an unknown option.
pub fn parse(words: &[&str]) -> Result<MigrateArgs, String> {
    let usage = "usage: gitoodo labels migrate <account> <owner/repo> [--yes]";
    let ["migrate", rest @ ..] = words else {
        return Err(usage.to_owned());
    };
    let mut positional = Vec::new();
    let mut confirmed = false;
    for word in rest {
        match *word {
            "--yes" => confirmed = true,
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => positional.push(other),
        }
    }
    let [account, repo] = positional.as_slice() else {
        return Err(usage.to_owned());
    };
    Ok(MigrateArgs {
        account: (*account).to_owned(),
        repo: (*repo).to_owned(),
        confirmed,
    })
}

fn line(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

pub async fn run(args: MigrateArgs) -> ExitCode {
    match migrate(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let in_app = format!("Settings › Repos › {} › Migrate old labels…", args.repo);
            let e = crate::work::keychain_hint(&e, &args.account, &in_app).unwrap_or(e);
            let _ = writeln!(std::io::stderr(), "{e}");
            ExitCode::FAILURE
        }
    }
}

async fn migrate(args: &MigrateArgs) -> Result<(), String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let mut config = Config::load(&dir)?;
    config
        .repos
        .retain(|r| r.account_id == args.account && r.full_name == args.repo);
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let targets = crate::work::targets(&config, &settings).await?;
    let target = targets
        .first()
        .ok_or_else(|| format!("repository {} is not active", args.repo))?;
    preview(target, &config.profile).await?;
    if !args.confirmed {
        line("nothing changed; run again with --yes to apply");
        return Ok(());
    }
    apply(target, &config.profile).await
}

/// Prints what switching `target` to the catalog would do to its labels. Read only.
pub(crate) async fn preview(
    target: &gitoodo_core::orchestration::Target,
    profile: &gitoodo_core::orchestration::config::Profile,
) -> Result<(), String> {
    let held = label_names(target).await?;
    let preview = activation::activation_preview(&held, profile);
    for m in preview.mapped.iter().filter(|m| m.rename) {
        line(&format!("rename  {} -> {}", m.existing, m.catalog));
    }
    for name in &preview.to_create {
        line(&format!("create  {name}"));
    }
    for name in &preview.untouched {
        line(&format!("keep    {name}"));
    }
    Ok(())
}

/// Renames the legacy labels of `target` to the catalog and creates the missing ones.
pub(crate) async fn apply(
    target: &gitoodo_core::orchestration::Target,
    profile: &gitoodo_core::orchestration::config::Profile,
) -> Result<(), String> {
    let done = activation::migrate_labels(target.adapter.as_ref(), &target.repo, profile, true)
        .await
        .map_err(|e| match e {
            MigrationError::Unconfirmed => "not confirmed".to_owned(),
            MigrationError::Forge(e) => e.to_string(),
        })?;
    for r in &done {
        match &r.error {
            None => line(&format!("renamed {} -> {}", r.existing, r.catalog)),
            Some(why) => line(&format!("skipped {} -> {} ({why})", r.existing, r.catalog)),
        }
    }
    let missing = activation::activation_preview(&label_names(target).await?, profile).to_create;
    for spec in profile
        .catalog()
        .into_iter()
        .filter(|s| missing.contains(&s.name))
    {
        target
            .adapter
            .put_repo_label(&target.repo, None, &spec)
            .await
            .map_err(|e| e.to_string())?;
        line(&format!("created {}", spec.name));
    }
    Ok(())
}

async fn label_names(target: &gitoodo_core::orchestration::Target) -> Result<Vec<String>, String> {
    Ok(target
        .adapter
        .repo_labels(&target.repo)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|l| l.spec.name)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_applies_only_with_yes() {
        let preview = parse(&["migrate", "a1", "o/r"]).unwrap();
        assert!(!preview.confirmed);
        let apply = parse(&["migrate", "a1", "o/r", "--yes"]).unwrap();
        assert!(apply.confirmed);
        assert!(parse(&["migrate", "a1"]).is_err());
    }
}
