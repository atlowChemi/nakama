//! Validation of incoming batches (PRD 02 FR-6 and FR-10).
//!
//! [`validate_batch`] checks raw bytes in three steps, and only then deserializes with serde:
//!
//! 1. The bytes must be JSON.
//! 2. Every message's `schema_version`, and the request's when the batch carries one
//!    ([`crate::Request`]), must be one the app accepts: [`crate::SCHEMA_VERSION`] or the one
//!    before it. This runs before the schema check, so a producer from a newer app is
//!    told its version is unsupported rather than that its new fields are wrong.
//! 3. The value must match [`crate::batch_schema`]. Errors name the failing JSON path and the
//!    schema rule.
//!
//! A request is part of its batch, so it is validated the same way: an unknown request `kind` or a
//! missing request field rejects the whole line.
//!
//! Nothing is rejected for its size (spec question Q30): the line cap lives in [`crate::framing`].
//!
//! Unknown properties are allowed, so a newer producer can add an optional field without breaking
//! an older app; unknown tag values (`type`, `kind` and enum values) are rejected.

use std::collections::HashSet;
use std::fmt;
use std::sync::OnceLock;

use jsonschema::error::{TypeKind, ValidationErrorKind};
use jsonschema::{ValidationError as SchemaError, Validator};
use serde_json::Value;

use crate::batch::Batch;
use crate::schema::batch_schema;
use crate::{OLDEST_SUPPORTED_SCHEMA_VERSION, SCHEMA_VERSION, is_supported_schema_version};

/// Validates one batch, given as the raw bytes of one framed line (without its newline), against
/// the generated JSON Schema, then deserializes it.
///
/// This does not check the line's size; [`crate::framing`] rejects an over-cap line before it is
/// read into memory.
///
/// Unknown properties are allowed, so a newer producer can add optional fields; unknown tag and
/// enum values are rejected. After the schema check, the original bytes (not the parsed value) are
/// deserialized, so a duplicate key, such as two `kind`s in one body, is still rejected.
///
/// # Errors
///
/// Returns [`ValidationError::Json`] if the bytes are not JSON,
/// [`ValidationError::UnsupportedVersion`] if a message carries a schema version the app does not
/// accept, [`ValidationError::Schema`] if the JSON does not match the schema, and
/// [`ValidationError::Deserialize`] if serde still rejects it (a number too large for its field).
pub fn validate_batch(bytes: &[u8]) -> Result<Batch, ValidationError> {
    let value: Value = serde_json::from_slice(bytes).map_err(ValidationError::Json)?;
    check_versions(&value)?;
    let validator = validator();
    if !validator.is_valid(&value) {
        let mut violations = Vec::new();
        for error in validator.iter_errors(&value) {
            collect(&error, &mut violations);
        }
        let mut seen = HashSet::with_capacity(violations.len());
        violations.retain(|violation| seen.insert(violation.clone()));
        return Err(ValidationError::Schema(violations));
    }
    // The parsed value keeps only the last of two duplicate keys; serde on the original bytes
    // rejects them.
    serde_json::from_slice(bytes).map_err(ValidationError::Deserialize)
}

/// How many violations [`ValidationError`]'s `Display` lists before summarizing the rest. This
/// only shortens the report: every violation is still in [`ValidationError::Schema`].
pub const MAX_DISPLAYED_VIOLATIONS: usize = 20;

/// The validator for [`batch_schema`], compiled once.
fn validator() -> &'static Validator {
    static VALIDATOR: OnceLock<Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        jsonschema::draft202012::new(&batch_schema())
            .expect("the generated batch schema is a valid JSON Schema")
    })
}

/// Rejects the first message, or the request, whose `schema_version` is an integer the app does
/// not accept. A missing or non-integer version is left to the schema check.
///
/// An integral float such as `2.0` counts as an integer, as it does in JSON Schema.
fn check_versions(batch: &Value) -> Result<(), ValidationError> {
    let messages = batch
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, message)| (format!("/messages/{index}/schema_version"), message));
    let request = batch
        .get("request")
        .map(|request| ("/request/schema_version".to_owned(), request));
    for (path, value) in messages.chain(request) {
        check_version(value, path)?;
    }
    Ok(())
}

/// Rejects `value`'s `schema_version` (at `path`) if it is an integer the app does not accept.
pub(crate) fn check_version(value: &Value, path: String) -> Result<(), ValidationError> {
    let Some(version) = value.get("schema_version").and_then(as_version) else {
        return Ok(());
    };
    if u32::try_from(version).is_ok_and(is_supported_schema_version) {
        Ok(())
    } else {
        Err(ValidationError::UnsupportedVersion { path, version })
    }
}

/// A JSON number that is a non-negative integer, including an integral float such as `2.0`.
/// Floats beyond `u64::MAX` saturate.
#[allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "an exact integral check on a non-negative float, then a saturating cast"
)]
fn as_version(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|number| *number >= 0.0 && number.fract() == 0.0)
            .map(|number| number as u64)
    })
}

/// Why a batch was rejected.
#[derive(Debug)]
pub enum ValidationError {
    /// The bytes are not JSON.
    Json(serde_json::Error),
    /// A message was written with a schema version this app does not accept (PRD 02 FR-10).
    UnsupportedVersion {
        /// JSON Pointer to the message's `schema_version`, such as `/messages/0/schema_version`.
        path: String,
        /// The version the producer wrote.
        version: u64,
    },
    /// The JSON does not match the schema. Holds every violation, at least one; `Display` lists
    /// the first [`MAX_DISPLAYED_VIOLATIONS`].
    Schema(Vec<Violation>),
    /// The JSON matches the schema, but serde rejected it: a number too large for its field, or a
    /// duplicate key.
    Deserialize(serde_json::Error),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "batch is not JSON: {error}"),
            Self::UnsupportedVersion { path, version } => {
                write!(
                    formatter,
                    "{path}: schema version {version} is not supported; "
                )?;
                if OLDEST_SUPPORTED_SCHEMA_VERSION == SCHEMA_VERSION {
                    write!(formatter, "this app accepts version {SCHEMA_VERSION}")?;
                } else {
                    write!(
                        formatter,
                        "this app accepts versions {OLDEST_SUPPORTED_SCHEMA_VERSION} to {SCHEMA_VERSION}"
                    )?;
                }
                if *version > u64::from(SCHEMA_VERSION) {
                    write!(formatter, " (the producer is newer than this app)")
                } else {
                    write!(formatter, " (the producer is older than this app)")
                }
            }
            Self::Schema(violations) => {
                write!(formatter, "batch does not match the schema: ")?;
                for (index, violation) in
                    violations.iter().take(MAX_DISPLAYED_VIOLATIONS).enumerate()
                {
                    if index > 0 {
                        write!(formatter, "; ")?;
                    }
                    write!(formatter, "{violation}")?;
                }
                let hidden = violations.len().saturating_sub(MAX_DISPLAYED_VIOLATIONS);
                if hidden > 0 {
                    write!(formatter, "; and {hidden} more")?;
                }
                Ok(())
            }
            Self::Deserialize(error) => write!(formatter, "batch is not valid: {error}"),
        }
    }
}

impl std::error::Error for ValidationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(error) | Self::Deserialize(error) => Some(error),
            Self::UnsupportedVersion { .. } | Self::Schema(_) => None,
        }
    }
}

/// One place where a batch breaks the schema.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Violation {
    /// JSON Pointer to the failing value, such as `/messages/0/body/kind`. Empty for the whole
    /// batch.
    pub path: String,
    /// The JSON Schema keyword that failed, such as `required`, `type` or `const`.
    pub rule: String,
    /// What is wrong, in words.
    pub message: String,
}

impl Violation {
    fn from_error(error: &SchemaError<'_>) -> Self {
        Self {
            path: error.instance_path().as_str().to_owned(),
            rule: error.kind().keyword().to_owned(),
            message: error.to_string(),
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "/"
        } else {
            &self.path
        };
        write!(formatter, "{path}: {} ({})", self.message, self.rule)
    }
}

/// Turns one schema error into violations, looking inside `oneOf` and `anyOf` failures for the
/// error that matters.
fn collect(error: &SchemaError<'_>, out: &mut Vec<Violation>) {
    match error.kind() {
        ValidationErrorKind::OneOfNotValid { context } | ValidationErrorKind::AnyOf { context } => {
            collect_union(error, context, out);
        }
        _ => out.push(Violation::from_error(error)),
    }
}

/// Explains a value that matched none of a union's branches.
///
/// A tagged enum is a `oneOf` with a branch per tag value, and an optional value an `anyOf` of the
/// type and `null`. Reporting "matches none of the branches" would hide the real error, so:
///
/// - A branch that fails on the value's own type, or on a constant at the value or directly under
///   it (a tag such as `kind`), is one the value did not mean. If exactly one branch is left, its
///   errors are reported.
/// - If every branch failed on the same tag, the tag is reported with the values it may take.
/// - If every branch failed on the value's type, the type is reported with every allowed type.
/// - If every branch requires the same missing property (a missing tag), that is reported.
fn collect_union(
    error: &SchemaError<'_>,
    branches: &[Vec<SchemaError<'static>>],
    out: &mut Vec<Violation>,
) {
    let path = error.instance_path().as_str();
    let mismatches: Vec<Option<&SchemaError<'static>>> = branches
        .iter()
        .map(|branch| branch.iter().find(|error| is_mismatch(error, path)))
        .collect();
    let candidates: Vec<&Vec<SchemaError<'static>>> = branches
        .iter()
        .zip(&mismatches)
        .filter_map(|(branch, mismatch)| mismatch.is_none().then_some(branch))
        .collect();
    let violation = match candidates.as_slice() {
        [only] => {
            for error in *only {
                collect(error, out);
            }
            return;
        }
        [] => common_mismatch(&mismatches.into_iter().flatten().collect::<Vec<_>>()),
        all => common_required(all, path),
    };
    out.push(violation.unwrap_or_else(|| Violation::from_error(error)));
}

/// Whether `error` shows its branch is not the one the value at `path` meant: a type error on the
/// value itself, or a constant failing on the value or on a property directly under it.
fn is_mismatch(error: &SchemaError<'_>, path: &str) -> bool {
    let at = error.instance_path().as_str();
    match error.kind() {
        ValidationErrorKind::Type { .. } => at == path,
        ValidationErrorKind::Constant { .. } => at == path || is_child(at, path),
        _ => false,
    }
}

/// Whether the JSON Pointer `child` points directly under `parent`.
fn is_child(child: &str, parent: &str) -> bool {
    child
        .strip_prefix(parent)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|segment| !segment.contains('/'))
}

/// One violation for branches that all failed the same way: the same tag, or the value's type.
fn common_mismatch(mismatches: &[&SchemaError<'static>]) -> Option<Violation> {
    let (first, rest) = mismatches.split_first()?;
    let path = first.instance_path().as_str();
    let rule = first.kind().keyword();
    if rest
        .iter()
        .any(|error| error.instance_path().as_str() != path || error.kind().keyword() != rule)
    {
        return None;
    }
    let mut expected = Vec::new();
    for error in mismatches {
        match error.kind() {
            ValidationErrorKind::Constant { expected_value } => {
                expected.push(expected_value.to_string());
            }
            ValidationErrorKind::Type {
                kind: TypeKind::Single(kind),
            } => expected.push(format!("\"{kind}\"")),
            ValidationErrorKind::Type {
                kind: TypeKind::Multiple(kinds),
            } => expected.extend(kinds.iter().map(|kind| format!("\"{kind}\""))),
            _ => return None,
        }
    }
    let mut unique = Vec::with_capacity(expected.len());
    for value in expected {
        if !unique.contains(&value) {
            unique.push(value);
        }
    }
    let message = match first.kind() {
        ValidationErrorKind::Constant { .. } => {
            format!("{} is not one of {}", first.instance(), unique.join(", "))
        }
        _ => format!(
            "{} is not of type {}",
            first.instance(),
            unique.join(" or ")
        ),
    };
    Some(Violation {
        path: path.to_owned(),
        rule: rule.to_owned(),
        message,
    })
}

/// The `required` error every branch shares at `path`, such as a missing tag.
fn common_required(branches: &[&Vec<SchemaError<'static>>], path: &str) -> Option<Violation> {
    let (first, rest) = branches.split_first()?;
    let required = |error: &&SchemaError<'static>| match error.kind() {
        ValidationErrorKind::Required { property } if error.instance_path().as_str() == path => {
            Some(property.clone())
        }
        _ => None,
    };
    first
        .iter()
        .find(|error| {
            required(error).is_some_and(|property| {
                rest.iter().all(|branch| {
                    branch
                        .iter()
                        .any(|other| required(&other) == Some(property.clone()))
                })
            })
        })
        .map(Violation::from_error)
}
