//! Links API: `ILinks` (flat links) and `RecursiveLinks` (nested values,
//! sequences and cycle-safe traversals).

pub mod ilinks;
pub mod recursive_links;

pub use ilinks::{ILinks, ILinksError, LinkConstants};
pub use recursive_links::{
    expand_nested, reachable_links, sequence_element_name, sequence_elements, Nested,
    RecursiveLinks, RecursiveLinksError,
};
