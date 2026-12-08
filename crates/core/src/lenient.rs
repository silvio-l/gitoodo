//! Optional fields that cannot take down what they belong to.
//!
//! The read model travels between processes that are not always the same build (the app, the
//! classifier, the dispatcher, the phone). An optional field one side cannot read (a new shape,
//! a bug in one field) falls back to its default and is logged; the issue, its release and its
//! repository still arrive, and the next poll heals it once both sides agree again.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// `deserialize_with` for an optional (`#[serde(default)]`) field: its value, or its default
/// when the value does not read.
///
/// # Errors
/// Only when the input itself is not valid JSON.
pub fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_else(|err| {
        tracing::warn!(
            event = "read_model.field_unreadable",
            field_type = std::any::type_name::<T>(),
            error = %err,
            "optional field left empty"
        );
        T::default()
    }))
}
