//! Reachability, path walking, and path-pattern matching over a space graph.

mod algorithms;
mod normalized;
mod types;

use higher_graphen_core::CoreError;

pub use algorithms::{find_simple_cycles_in, matches_path_pattern_in, reachable_in, walk_paths_in};
pub use types::*;

pub(crate) use normalized::{
    NormalizedCellPattern, NormalizedCycleSearchOptions, NormalizedPathPattern,
    NormalizedPathPatternSegment, NormalizedTraversalOptions,
};

pub(crate) fn malformed(field: &str, reason: impl Into<String>) -> CoreError {
    CoreError::MalformedField {
        field: field.to_owned(),
        reason: reason.into(),
    }
}
