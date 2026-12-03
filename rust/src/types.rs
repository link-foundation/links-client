//! Type markers loaded from a links-notation (`.lino`) file.
//!
//! The markers the services need (`menu-item`, `user`, `sequence`, ...) are
//! data, not numbers in code. The crate embeds `types.lino`, the same file the
//! JavaScript package ships; pass another file to
//! [`LinkDBService::with_types_file`](crate::LinkDBService::with_types_file)
//! to rename or add markers.

use std::collections::HashSet;
use std::path::Path;

use thiserror::Error;

use crate::references::{parse_notation, to_doublet, Link};

/// The type markers shipped with the crate (a copy of `js/src/types.lino`).
pub const DEFAULT_TYPES: &str = include_str!("types.lino");

/// Origin used in error messages for the embedded markers.
pub const DEFAULT_TYPES_ORIGIN: &str = "types.lino";

/// The type of types, `type: type type`.
pub const TYPE_TYPE: &str = "type";
/// Marker of menu items.
pub const MENU_ITEM_TYPE: &str = "menu-item";
/// Marker of users.
pub const USER_TYPE: &str = "user";
/// Marker of tokens.
pub const TOKEN_TYPE: &str = "token";
/// Marker of passwords.
pub const PASSWORD_TYPE: &str = "password";
/// Marker of sequences.
pub const SEQUENCE_TYPE: &str = "sequence";

/// Type markers that cannot be read or are missing.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct TypesError(pub String);

/// Parse type marker definitions written in links notation.
///
/// Every top-level entry must be a named doublet `name: source target`, for
/// example `menu-item: type menu-item`. Anything else is rejected so that a
/// typo cannot silently drop a marker.
pub fn parse_types(text: &str, origin: &str) -> Result<Vec<Link>, TypesError> {
    let nodes = parse_notation(text).map_err(|error| TypesError(format!("{origin}: {error}")))?;
    let mut links = Vec::with_capacity(nodes.len());
    for node in &nodes {
        let link = to_doublet(node).ok_or_else(|| {
            TypesError(format!(
                "{origin}: every type marker must be a doublet \"name: source target\""
            ))
        })?;
        for reference in [&link.id, &link.source, &link.target] {
            reference
                .to_query()
                .map_err(|error| TypesError(format!("{origin}: {error}")))?;
        }
        links.push(link);
    }
    Ok(links)
}

/// The embedded type markers.
pub fn default_types() -> Vec<Link> {
    parse_types(DEFAULT_TYPES, DEFAULT_TYPES_ORIGIN).expect("the embedded types.lino is valid")
}

/// Load type marker definitions from a `.lino` file.
pub fn load_types(path: impl AsRef<Path>) -> Result<Vec<Link>, TypesError> {
    let path = path.as_ref();
    let origin = path.display().to_string();
    let text =
        std::fs::read_to_string(path).map_err(|error| TypesError(format!("{origin}: {error}")))?;
    parse_types(&text, &origin)
}

/// Check that the markers a service needs are defined.
pub fn require_types(types: &[Link], required: &[&str], origin: &str) -> Result<(), TypesError> {
    let names: HashSet<_> = types.iter().filter_map(|link| link.id.as_name()).collect();
    let missing: Vec<_> = required
        .iter()
        .copied()
        .filter(|name| !names.contains(name))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(TypesError(format!(
            "{origin}: missing type marker(s) {}",
            missing.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_types_follow_the_kernel_bootstrap() {
        let types = default_types();
        assert_eq!(types[0], Link::new("type", "type", "type"));
        for name in [
            MENU_ITEM_TYPE,
            USER_TYPE,
            TOKEN_TYPE,
            PASSWORD_TYPE,
            SEQUENCE_TYPE,
        ] {
            assert!(
                types.contains(&Link::new(name, TYPE_TYPE, name)),
                "missing {name}"
            );
        }
    }

    #[test]
    fn embedded_types_match_the_javascript_package() {
        let js = Path::new(env!("CARGO_MANIFEST_DIR")).join("../js/src/types.lino");
        if !js.exists() {
            eprintln!("skipping: {} is not available", js.display());
            return;
        }
        let text = std::fs::read_to_string(&js).unwrap();
        assert_eq!(
            DEFAULT_TYPES, text,
            "rust/src/types.lino must be a copy of js/src/types.lino"
        );
    }

    #[test]
    fn rejects_entries_that_are_not_doublets() {
        for text in [
            "a b",
            "(a: b)",
            "(a: b c d)",
            "(a: (b c) d)",
            "($a: type $a)",
        ] {
            assert!(parse_types(text, "bad.lino").is_err(), "{text}");
        }
        let error = parse_types("(a b)", "bad.lino").unwrap_err();
        assert_eq!(
            error.0,
            "bad.lino: every type marker must be a doublet \"name: source target\""
        );
    }

    #[test]
    fn reports_missing_markers() {
        let types = parse_types("type: type type\nuser: type user", "custom.lino").unwrap();
        assert!(require_types(&types, &["user"], "custom.lino").is_ok());
        let error = require_types(&types, &["menu-item", "token"], "custom.lino").unwrap_err();
        assert_eq!(
            error.0,
            "custom.lino: missing type marker(s) menu-item, token"
        );
    }

    #[test]
    fn loads_custom_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("types.lino");
        std::fs::write(&path, "type: type type\nentry: type entry\n").unwrap();
        let types = load_types(&path).unwrap();
        assert_eq!(types[1], Link::new("entry", "type", "entry"));
        assert!(load_types(dir.path().join("missing.lino")).is_err());
    }
}
