//! The JSON Schema generated from the wire types (PRD 02 FR-6 and FR-7).
//!
//! The schema is derived with `schemars` from the Rust types, which stay the single source of
//! truth. It checks structure only: types, required fields, and tag and enum values. It has no
//! length, count or size keyword (spec question Q30); the only size check is the framed line cap
//! ([`crate::limits::MAX_LINE_BYTES`]).

use serde_json::Value;

use crate::batch::Batch;

/// The JSON Schema (draft 2020-12) for one [`Batch`], the content of one framed line.
///
/// Every type a batch contains is under `$defs`. Tagged enums, such as the event body tagged by
/// `kind`, are a `oneOf` with one branch per tag value. The schema version is a plain integer
/// here; which versions are accepted is checked by [`crate::validate_batch`] (PRD 02 FR-10).
#[must_use]
pub fn batch_schema() -> Value {
    schemars::schema_for!(Batch).to_value()
}
