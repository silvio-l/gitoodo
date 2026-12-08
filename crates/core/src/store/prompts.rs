//! `prompts.json`: the prompt library (#1820, `crate::prompts`). Kept on this computer; an export
//! file is how it moves elsewhere.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use crate::prompts::Library;
use serde_json::Value;
use std::path::Path;

pub const PROMPTS_FILE: &str = "prompts.json";

/// Version 1 is the first shape; the step only stamps it.
const STEPS: &[MigrationStep] = &[|value: Value| value];

/// Loads the library; a missing file is an empty library, a corrupt one is set aside.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_prompts(dir: &Path) -> Result<Library, StoreError> {
    let (library, _recovered): (Library, bool) = load_versioned(&dir.join(PROMPTS_FILE), STEPS)?;
    Ok(library)
}

/// Saves the library.
///
/// # Errors
/// Encoding or I/O failure.
pub fn save_prompts(dir: &Path, library: &Library) -> Result<(), StoreError> {
    let mut value = serde_json::to_value(library)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("schema_version".into(), Value::from(STEPS.len() as u64));
    }
    write_atomic(&dir.join(PROMPTS_FILE), &serde_json::to_vec_pretty(&value)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompts::Draft;

    #[test]
    fn roundtrips_and_refuses_a_newer_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_prompts(dir.path()).unwrap(), Library::default());
        let mut library = Library::default();
        library
            .save(
                None,
                &Draft {
                    title: "A".into(),
                    text: "a".into(),
                    tags: vec![],
                },
            )
            .unwrap();
        save_prompts(dir.path(), &library).unwrap();
        assert_eq!(load_prompts(dir.path()).unwrap(), library);
        std::fs::write(
            dir.path().join(PROMPTS_FILE),
            r#"{"schema_version":9,"prompts":[]}"#,
        )
        .unwrap();
        assert!(matches!(
            load_prompts(dir.path()),
            Err(StoreError::UnsupportedVersion { .. })
        ));
    }
}
