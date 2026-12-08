//! Automations do not work the queue (#953). Working the queue is the autopilot's job: an
//! automation that takes issues would be a second worker the dispatcher does not count, and it
//! would take leases the dispatcher holds. Automations report (a daily overview, a summary); they
//! never call `gitoodo next`.
//!
//! [`works_queue`] recognises a job that works the queue by its prompt: the prompts of the removed
//! presets "Tick" and "Night run" in every app language, or any prompt that calls `gitoodo next` or
//! `gitoodo done`. [`retire_queue_jobs`] switches such jobs off once after the update; the app
//! shows them as replaced by the autopilot and does not switch them on again.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::error::AutomationError;
use super::prompt::AutomationsConfig;

/// Marker inside [`crate::paths::state_dir`]: the one-time switch-off has run. It names the jobs
/// it switched off.
pub const RETIRED_FILE: &str = "automation-queue-jobs-retired.json";

/// Prompts of the removed presets "Tick" and "Night run", in every app language (de, en, es, ar,
/// hi, zh-Hans), as they were prefilled; one per line (kept apart for the English spell check).
const OLD_PRESET_PROMPTS: &str = include_str!("old_queue_prompts.txt");

fn old_preset_prompts() -> impl Iterator<Item = &'static str> {
    OLD_PRESET_PROMPTS
        .lines()
        .filter(|line| !line.trim().is_empty())
}

/// Lower case with single spaces, so a reflowed or recased prompt still matches.
fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Whether a prompt works the queue: an old "Tick" or "Night run" prompt, or one that calls the
/// lease commands.
#[must_use]
pub fn works_queue(prompt: &str) -> bool {
    let text = normalized(prompt);
    text.contains("gitoodo next")
        || text.contains("gitoodo done")
        || old_preset_prompts().any(|old| normalized(old) == text)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Retired {
    switched_off: Vec<String>,
}

/// Switches off every enabled job that works the queue, once: after the first successful pass the
/// marker [`RETIRED_FILE`] stays and later calls change nothing. A missing job file needs no change;
/// a broken one is left alone and the pass runs again next time. Returns the ids switched off.
///
/// # Errors
/// The job file is broken or cannot be written, or the marker cannot be written.
pub fn retire_queue_jobs(
    config_dir: &Path,
    state_dir: &Path,
) -> Result<Vec<String>, AutomationError> {
    let marker = state_dir.join(RETIRED_FILE);
    if marker.exists() {
        return Ok(Vec::new());
    }
    let mut config = AutomationsConfig::load(config_dir)?;
    let mut switched_off = Vec::new();
    for job in &mut config.jobs {
        if job.enabled && works_queue(&job.prompt) {
            job.enabled = false;
            switched_off.push(job.id.clone());
        }
    }
    if !switched_off.is_empty() {
        config.save(config_dir)?;
    }
    let record = Retired {
        switched_off: switched_off.clone(),
    };
    let unwritable = || AutomationError::StateUnwritable { file: RETIRED_FILE };
    let bytes = serde_json::to_vec_pretty(&record).map_err(|_| unwritable())?;
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&marker, bytes))
        .map_err(|_| unwritable())?;
    Ok(switched_off)
}

#[cfg(test)]
mod tests {
    use super::super::prompt::{CONFIG_FILE, JobConfig, Precheck};
    use super::super::schedule::{Schedule, TimeOfDay};
    use super::*;

    fn job(id: &str, enabled: bool, prompt: &str) -> JobConfig {
        JobConfig {
            id: id.to_owned(),
            enabled,
            schedule: Schedule::Daily {
                at: TimeOfDay::new(8, 0).unwrap(),
            },
            precheck: Precheck::WakeDigest,
            prompt: prompt.to_owned(),
            directory: "~".to_owned(),
        }
    }

    #[test]
    fn old_preset_prompts_and_lease_commands_work_the_queue() {
        assert_eq!(old_preset_prompts().count(), 12);
        for old in old_preset_prompts() {
            assert!(works_queue(old), "{old}");
        }
        assert!(works_queue(
            "  look at the GITOODO queue and handle\nwhat is due now. Ask when you are blocked. "
        ));
        assert!(works_queue(
            "Run `gitoodo next --worker tick --host mac` and do it."
        ));
        assert!(works_queue("Finish with gitoodo  done --lease x."));
        // The daily view and other reporting prompts stay.
        assert!(!works_queue(
            "Summarize what happened since yesterday and what is due today, and name the three most important points."
        ));
        assert!(!works_queue(
            "Look at the Gitoodo queue and tell me what is new."
        ));
        assert!(!works_queue("gitoodo status --json, then summarize."));
    }

    #[test]
    fn switches_queue_jobs_off_once() {
        let config_dir = tempfile::tempdir().unwrap();
        let state_dir = tempfile::tempdir().unwrap();
        let config = AutomationsConfig {
            jobs: vec![
                job("tick", true, old_preset_prompts().next().unwrap()),
                job("own", true, "Call gitoodo next and work."),
                job("daily", true, "Summarize the day."),
                job("night", false, old_preset_prompts().nth(1).unwrap()),
            ],
        };
        config.save(config_dir.path()).unwrap();

        let off = retire_queue_jobs(config_dir.path(), state_dir.path()).unwrap();
        assert_eq!(off, ["tick", "own"]);
        let after = AutomationsConfig::load(config_dir.path()).unwrap();
        let enabled: Vec<_> = after.jobs.iter().map(|j| j.enabled).collect();
        assert_eq!(enabled, [false, false, true, false]);
        let marker = std::fs::read_to_string(state_dir.path().join(RETIRED_FILE)).unwrap();
        assert!(marker.contains("\"tick\"") && marker.contains("\"own\""));

        // A job switched on again in the file stays as the user set it: the pass runs only once.
        let mut again = after;
        again.jobs[0].enabled = true;
        again.save(config_dir.path()).unwrap();
        assert!(
            retire_queue_jobs(config_dir.path(), state_dir.path())
                .unwrap()
                .is_empty()
        );
        assert!(
            AutomationsConfig::load(config_dir.path())
                .unwrap()
                .find("tick")
                .unwrap()
                .enabled
        );
    }

    #[test]
    fn no_file_marks_done_and_a_broken_file_retries() {
        let config_dir = tempfile::tempdir().unwrap();
        let state_dir = tempfile::tempdir().unwrap();
        std::fs::write(config_dir.path().join(CONFIG_FILE), b"{broken").unwrap();
        assert!(retire_queue_jobs(config_dir.path(), state_dir.path()).is_err());
        assert!(!state_dir.path().join(RETIRED_FILE).exists());

        std::fs::remove_file(config_dir.path().join(CONFIG_FILE)).unwrap();
        assert!(
            retire_queue_jobs(config_dir.path(), state_dir.path())
                .unwrap()
                .is_empty()
        );
        assert!(state_dir.path().join(RETIRED_FILE).exists());
        assert!(!config_dir.path().join(CONFIG_FILE).exists());
    }
}
