//! Name-first references and parsing of clink output with `links-notation`.
//!
//! A [`Reference`] points at a link. It is either a name (such as `menu-item`
//! or `'my item'`) or, for anonymous links, the address clink assigned. Names
//! come first: a reference read from clink output is only an address when clink
//! printed it without quotes and it consists of digits.

use std::fmt;

use links_notation::{parse_lino_to_syntax_links, quote_reference, LiNo, SyntaxReference};
use thiserror::Error;

/// A parsed links-notation node, as returned by [`parse_notation`].
pub type Node = LiNo<SyntaxReference>;

/// A reference that cannot be written into a clink query.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct InvalidReference(pub String);

/// A link reference: a name, or the address clink assigned to a link.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reference {
    /// A link name such as `menu-item`
    Name(String),
    /// A link address assigned by clink; 0 is NULL ("no link")
    Address(u64),
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// clink reads an unquoted `*` as "any link" (address 4294967292), never as
/// a name: it cannot be created, and as an index it matches every link.
pub(crate) const ANY_TOKEN: &str = "*";

/// Names that are always quoted for clink, although links notation would
/// read them back unquoted: digit-only names, which clink would read as
/// addresses, and `*`, which clink would read as "any link".
fn always_quoted(name: &str) -> bool {
    is_digits(name) || name == ANY_TOKEN
}

impl Reference {
    /// A name reference.
    pub fn name(name: impl Into<String>) -> Self {
        Self::Name(name.into())
    }

    /// The name, when this is a name.
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Self::Name(name) => Some(name),
            Self::Address(_) => None,
        }
    }

    /// The address, when this is an address.
    pub const fn as_address(&self) -> Option<u64> {
        match self {
            Self::Name(_) => None,
            Self::Address(address) => Some(*address),
        }
    }

    /// Whether this is address 0, NULL ("no link") in clink.
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Address(0))
    }

    /// Whether the name starts with `$`, which clink reads as a variable.
    pub fn is_variable(&self) -> bool {
        matches!(self, Self::Name(name) if name.starts_with('$'))
    }

    /// Format the reference for a clink query.
    ///
    /// Names are quoted when links notation needs it. Names made only of
    /// digits are always quoted, so `'1'` stays the name "1" and is never read
    /// as address 1. The name `*` is always quoted too: unquoted, clink reads
    /// it as "any link", so deleting `*` would delete every link. Empty names
    /// and names starting with `$` are rejected: clink prints `$` names
    /// unquoted and would read them back as variables.
    pub fn to_query(&self) -> Result<String, InvalidReference> {
        match self {
            Self::Address(address) => Ok(address.to_string()),
            Self::Name(name) if name.is_empty() => Err(InvalidReference(
                "Invalid link reference: an empty name".to_string(),
            )),
            Self::Name(name) if name.starts_with('$') => Err(InvalidReference(format!(
                "Link names must not start with \"$\" (clink reads them as variables): {name}"
            ))),
            Self::Name(name) if always_quoted(name) => Ok(format!("'{name}'")),
            Self::Name(name) => Ok(quote_reference(name)),
        }
    }

    /// The reference as JSON: a string for names, a number for addresses.
    /// Content names (see `content_name`) hash this form, like the
    /// JavaScript package does.
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Name(name) => serde_json::Value::String(name.clone()),
            Self::Address(address) => serde_json::Value::from(*address),
        }
    }

    /// Read a reference from text and the quote it was written with: unquoted
    /// digits that fit in `u64` are an address, anything else is a name.
    pub fn from_text(text: &str, quoted: bool) -> Self {
        if !quoted && is_digits(text) {
            if let Ok(address) = text.parse() {
                return Self::Address(address);
            }
        }
        Self::Name(text.to_string())
    }

    /// Read a reference from a parsed links-notation reference.
    pub fn from_syntax(reference: &SyntaxReference) -> Self {
        let quoted = reference
            .raw
            .as_deref()
            .is_some_and(|raw| raw != reference.value);
        Self::from_text(&reference.value, quoted)
    }
}

impl fmt::Display for Reference {
    /// Like [`Reference::to_query`], but never fails: names clink cannot
    /// store are shown quoted as well as links notation allows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(address) => write!(f, "{address}"),
            Self::Name(name) if always_quoted(name) => write!(f, "'{name}'"),
            Self::Name(name) => f.write_str(&quote_reference(name)),
        }
    }
}

impl From<&str> for Reference {
    fn from(name: &str) -> Self {
        Self::Name(name.to_string())
    }
}

impl From<String> for Reference {
    fn from(name: String) -> Self {
        Self::Name(name)
    }
}

impl From<&String> for Reference {
    fn from(name: &String) -> Self {
        Self::Name(name.clone())
    }
}

impl From<u64> for Reference {
    fn from(address: u64) -> Self {
        Self::Address(address)
    }
}

impl From<&Self> for Reference {
    fn from(reference: &Self) -> Self {
        reference.clone()
    }
}

impl PartialEq<str> for Reference {
    fn eq(&self, other: &str) -> bool {
        self.as_name() == Some(other)
    }
}

impl PartialEq<&str> for Reference {
    fn eq(&self, other: &&str) -> bool {
        self.as_name() == Some(*other)
    }
}

impl PartialEq<u64> for Reference {
    fn eq(&self, other: &u64) -> bool {
        self.as_address() == Some(*other)
    }
}

/// A doublet `(id: source target)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Link {
    /// Link name or address
    pub id: Reference,
    /// Source reference
    pub source: Reference,
    /// Target reference
    pub target: Reference,
}

impl Link {
    /// Build a link from anything that converts into references.
    pub fn new(
        id: impl Into<Reference>,
        source: impl Into<Reference>,
        target: impl Into<Reference>,
    ) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            target: target.into(),
        }
    }

    /// Whether the link has this source and target.
    pub fn has_pair(&self, source: &Reference, target: &Reference) -> bool {
        &self.source == source && &self.target == target
    }

    /// Whether the link is a point: its source and target are the link itself.
    pub fn is_point(&self) -> bool {
        self.source == self.id && self.target == self.id
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}: {} {})", self.id, self.source, self.target)
    }
}

/// A change record printed by clink with `--changes`: `() ((id: s t))` for a
/// creation, `((id: s t)) ((id: s t))` for an update or a match, and
/// `((id: s t)) ()` for a deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChange {
    /// Link before the change (None for a creation)
    pub before: Option<Link>,
    /// Link after the change (None for a deletion)
    pub after: Option<Link>,
}

/// The reference text of a node: the id of a link, or the reference itself.
pub const fn node_reference(node: &Node) -> Option<&SyntaxReference> {
    match node {
        LiNo::Ref(reference) => Some(reference),
        LiNo::Link { id, .. } => id.as_ref(),
    }
}

/// The values of a node (empty for a plain reference).
pub fn node_values(node: &Node) -> &[Node] {
    match node {
        LiNo::Ref(_) => &[],
        LiNo::Link { values, .. } => values,
    }
}

/// Whether a node is a single reference without values.
pub fn is_leaf(node: &Node) -> bool {
    node_reference(node).is_some() && node_values(node).is_empty()
}

/// Convert a node of the form `(id: source target)` into a link.
pub fn to_doublet(node: &Node) -> Option<Link> {
    let id = node_reference(node)?;
    let [source, target] = node_values(node) else {
        return None;
    };
    if !is_leaf(source) || !is_leaf(target) {
        return None;
    }
    Some(Link {
        id: Reference::from_syntax(id),
        source: Reference::from_syntax(node_reference(source)?),
        target: Reference::from_syntax(node_reference(target)?),
    })
}

/// One side of a change: `()` gives `Ok(None)` and `((id: source target))`
/// the link; anything else is not a side.
fn change_side(node: &Node) -> Result<Option<Link>, ()> {
    if node_reference(node).is_some() {
        return Err(());
    }
    match node_values(node) {
        [] => Ok(None),
        [link] => to_doublet(link).map(Some).ok_or(()),
        _ => Err(()),
    }
}

/// Parse a links-notation document.
pub fn parse_notation(text: &str) -> Result<Vec<Node>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    parse_lino_to_syntax_links(text).map_err(|error| error.to_string())
}

/// Parse clink output. When the whole output does not parse, it is read line
/// by line, so one unexpected line (a warning, a stack trace) does not hide
/// the links on the other lines.
pub fn parse_document(output: &str) -> Vec<Node> {
    if let Ok(nodes) = parse_notation(output) {
        return nodes;
    }
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| parse_notation(line).ok())
        .flatten()
        .collect()
}

fn as_change(node: &Node) -> Option<LinkChange> {
    if node_reference(node).is_some() {
        return None;
    }
    let [before, after] = node_values(node) else {
        return None;
    };
    Some(LinkChange {
        before: change_side(before).ok()?,
        after: change_side(after).ok()?,
    })
}

/// Parse the change records clink prints with `--changes`, in output order.
pub fn parse_changes(output: &str) -> Vec<LinkChange> {
    parse_document(output)
        .iter()
        .filter_map(as_change)
        .filter(|change| change.before.is_some() || change.after.is_some())
        .collect()
}

/// Parse links from clink output.
///
/// Plain lines `(id: source target)` (printed with `--after` or `--before`)
/// are returned as they are. A change record contributes the link it leaves
/// behind, or the deleted link for a deletion. Other lines are skipped.
pub fn parse_links(output: &str) -> Vec<Link> {
    parse_document(output)
        .iter()
        .filter_map(|node| {
            to_doublet(node)
                .or_else(|| as_change(node).and_then(|change| change.after.or(change.before)))
        })
        .collect()
}

/// Format a link for a query, `(id: source target)`.
pub fn format_link(link: &Link) -> Result<String, InvalidReference> {
    Ok(format!(
        "({}: {} {})",
        link.id.to_query()?,
        link.source.to_query()?,
        link.target.to_query()?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_unquoted_digits_only() {
        let links = parse_links("('12': type '12')\n(4: 12 'a b')");
        assert_eq!(links[0], Link::new("12", "type", "12"));
        assert_eq!(links[1].id, Reference::Address(4));
        assert_eq!(links[1].source, Reference::Address(12));
        assert_eq!(links[1].target, Reference::name("a b"));
    }

    #[test]
    fn names_with_digits_round_trip() {
        for name in [
            "1", "12", "007", "my item", "12:30", "a(b)", "name", "*", "a*",
        ] {
            let reference = Reference::name(name);
            let text = reference.to_query().unwrap();
            let parsed = parse_links(&format!("({text}: {text} {text})"));
            assert_eq!(parsed, vec![Link::new(name, name, name)], "{name}");
        }
    }

    #[test]
    fn quotes_the_name_star_so_clink_never_reads_it_as_any_link() {
        let star = Reference::name("*");
        assert_eq!(star.to_query().unwrap(), "'*'");
        assert_eq!(star.to_string(), "'*'");
        assert_eq!(Reference::name("a*").to_query().unwrap(), "a*");
        let query = format!("({0}: user {0})", star.to_query().unwrap());
        assert_eq!(parse_links(&query), vec![Link::new("*", "user", "*")]);
        // clink prints the name back unquoted; it is still the name "*"
        assert_eq!(
            parse_links("(*: user *)"),
            vec![Link::new("*", "user", "*")]
        );
    }

    #[test]
    fn rejects_names_clink_cannot_store() {
        assert!(Reference::name("").to_query().is_err());
        let error = Reference::name("$x").to_query().unwrap_err();
        assert!(error.0.contains("must not start with \"$\""));
        assert_eq!(Reference::Address(0).to_query().unwrap(), "0");
    }

    #[test]
    fn parses_change_records() {
        let output = "() ((a: a a))\n((4: a b)) ((4: b a))\n((7: 3 a)) ()\n(type: type type)";
        let changes = parse_changes(output);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].before, None);
        assert_eq!(changes[0].after, Some(Link::new("a", "a", "a")));
        assert_eq!(changes[1].before, Some(Link::new(4, "a", "b")));
        assert_eq!(changes[1].after, Some(Link::new(4, "b", "a")));
        assert_eq!(changes[2].before, Some(Link::new(7, 3, "a")));
        assert_eq!(changes[2].after, None);
        let links = parse_links(output);
        assert_eq!(links.len(), 4);
        assert_eq!(links[3], Link::new("type", "type", "type"));
    }

    #[test]
    fn skips_lines_that_are_not_links() {
        let output = "warning: something (odd\n(a: b c)\n() ((d: d d))";
        assert_eq!(
            parse_links(output),
            vec![Link::new("a", "b", "c"), Link::new("d", "d", "d")]
        );
        assert_eq!(parse_links(""), Vec::<Link>::new());
        assert_eq!(parse_changes("   "), Vec::<LinkChange>::new());
    }

    #[test]
    fn displays_links_like_clink() {
        assert_eq!(
            Link::new("my item", 3, "1").to_string(),
            "('my item': 3 '1')"
        );
        assert_eq!(Reference::from(5_u64), 5_u64);
        assert_eq!(Reference::from("a"), "a");
    }
}
