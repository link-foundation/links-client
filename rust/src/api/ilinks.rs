//! `ILinks` - Universal flat API compatible with Platform.Data `ILinks` interface
//!
//! Restrictions and substitutions are lists of [`Reference`]s: names,
//! addresses and variables (names starting with `$`).
//!
//! - [`LinkConstants::NULL`] (address 0) is "no link": clink never stores it,
//!   so a restriction that contains it matches nothing, and creating a link
//!   with it as id lets clink assign an address.
//! - [`LinkConstants::ANY`] is the variable `$any`; every variable matches anything.

use std::path::PathBuf;

use thiserror::Error;
use tracing::error;

use crate::references::{Link, LinkChange, Reference};
use crate::services::link_db_service::{LinkDBError, LinkDBService, NULL_ADDRESS};

/// Errors that can occur when using `ILinks`
#[derive(Error, Debug)]
pub enum ILinksError {
    /// The database refused or failed the operation
    #[error(transparent)]
    LinkDB(#[from] LinkDBError),

    /// A substitution that cannot be applied
    #[error("{0}")]
    InvalidSubstitution(String),

    /// A restriction that cannot be matched
    #[error("{0}")]
    InvalidRestriction(String),

    /// No link matches the restriction
    #[error("No links found matching restriction")]
    NoLinksFound,

    /// An operation that would silently change another link
    #[error("{0}")]
    Refused(String),
}

/// Constants for `ILinks` operations
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkConstants {
    /// Continue iteration
    Continue,
    /// Break iteration
    Break,
}

impl LinkConstants {
    /// "No link" (address 0): never stored, so it matches nothing in a
    /// restriction; as the id of a substitution it asks clink to assign one.
    pub const NULL: u64 = NULL_ADDRESS;

    /// The variable that matches anything in a restriction.
    pub const ANY: &'static str = "$any";

    /// [`Self::NULL`] as a reference.
    pub const fn null() -> Reference {
        Reference::Address(Self::NULL)
    }

    /// [`Self::ANY`] as a reference.
    pub fn any() -> Reference {
        Reference::name(Self::ANY)
    }
}

/// Whether an id in a substitution asks clink to assign the address
/// (missing, [`LinkConstants::NULL`] or a variable).
fn is_unassigned(id: Option<&Reference>) -> bool {
    id.is_none_or(|id| id.is_null() || id.is_variable())
}

/// Split a substitution into `(id, source, target)`.
fn split_substitution(
    substitution: &[Reference],
) -> Result<(Option<&Reference>, &Reference, &Reference), ILinksError> {
    match substitution {
        [source, target] => Ok((None, source, target)),
        [id, source, target] => Ok((Some(id), source, target)),
        _ => Err(ILinksError::InvalidSubstitution(
            "Substitution must contain [source, target] or [id, source, target]".to_string(),
        )),
    }
}

/// `ILinks` - Universal flat Turing complete API for Links
/// Compatible with <https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs>
///
/// Flat meaning it only works with a single link at a time.
#[derive(Debug, Default)]
pub struct ILinks {
    db: LinkDBService,
}

impl ILinks {
    /// An `ILinks` for the database file `db_path` (default `data/linkdb.links`).
    pub fn new(db_path: Option<PathBuf>) -> Self {
        Self::from_db(LinkDBService::new(db_path))
    }

    /// An `ILinks` backed by the in-memory clink emulator.
    pub fn in_memory() -> Self {
        Self::from_db(LinkDBService::in_memory())
    }

    /// An `ILinks` over an existing service.
    pub const fn from_db(db: LinkDBService) -> Self {
        Self { db }
    }

    /// The underlying database service.
    pub const fn db(&self) -> &LinkDBService {
        &self.db
    }

    /// Count links matching the restriction.
    ///
    /// * `restriction` - None or empty for all links, otherwise
    ///   - `[id]` - match by id
    ///   - `[source, target]` - match by source and target
    ///   - `[id, source, target]` - match all three
    pub async fn count(&self, restriction: Option<&[Reference]>) -> Result<usize, ILinksError> {
        let links = self.db.read_all_links().await.inspect_err(|err| {
            error!(error = %err, "Failed to count links");
        })?;
        Ok(Self::filter_links(&links, restriction)?.len())
    }

    /// Call `handler` for each link matching the restriction until it returns
    /// [`LinkConstants::Break`].
    pub async fn each<F>(
        &self,
        restriction: Option<&[Reference]>,
        handler: Option<F>,
    ) -> Result<LinkConstants, ILinksError>
    where
        F: FnMut(&Link) -> LinkConstants,
    {
        let links = self.db.read_all_links().await.inspect_err(|err| {
            error!(error = %err, "Failed to iterate links");
        })?;
        let filtered = Self::filter_links(&links, restriction)?;
        let Some(mut handler) = handler else {
            return Ok(LinkConstants::Continue);
        };
        for link in &filtered {
            if handler(link) == LinkConstants::Break {
                return Ok(LinkConstants::Break);
            }
        }
        Ok(LinkConstants::Continue)
    }

    /// Create a link from `[source, target]` or `[id, source, target]`.
    ///
    /// An id that is missing, [`LinkConstants::NULL`] or a variable lets
    /// clink assign the address; a name creates the named link
    /// `(id: source target)`. clink assigns addresses itself, so an address
    /// as id is an error. Returns the id of the link.
    pub async fn create<F>(
        &self,
        substitution: &[Reference],
        handler: Option<F>,
    ) -> Result<Reference, ILinksError>
    where
        F: FnMut(LinkChange),
    {
        if substitution.len() < 2 {
            return Err(ILinksError::InvalidSubstitution(
                "Substitution must contain at least [source, target]".to_string(),
            ));
        }
        let (id, source, target) = split_substitution(substitution)?;
        let result = if is_unassigned(id) {
            self.db.create_link(source.clone(), target.clone()).await
        } else {
            match id {
                Some(Reference::Address(address)) => {
                    return Err(ILinksError::InvalidSubstitution(format!(
                        "clink assigns addresses itself; use a name instead of address {address}"
                    )));
                }
                Some(id) => {
                    self.db
                        .create_named_link(id.clone(), source.clone(), target.clone())
                        .await
                }
                None => unreachable!("an unassigned id is handled above"),
            }
        };
        let link = result.inspect_err(|err| error!(error = %err, "Failed to create link"))?;
        let id = link.id.clone();
        if let Some(mut handler) = handler {
            handler(LinkChange {
                before: None,
                after: Some(link),
            });
        }
        Ok(id)
    }

    /// Update the first link matching `restriction` to the pair of `substitution`.
    ///
    /// The id of a link cannot change: the id in `[id, source, target]` must
    /// be [`LinkConstants::ANY`] (or another variable), [`LinkConstants::NULL`]
    /// or the id of the link. Returns the id of the updated link (if the new
    /// pair belonged to another link, clink merged the two and that link's id
    /// is returned).
    pub async fn update<F>(
        &self,
        restriction: &[Reference],
        substitution: &[Reference],
        handler: Option<F>,
    ) -> Result<Reference, ILinksError>
    where
        F: FnMut(LinkChange),
    {
        if restriction.is_empty() {
            return Err(ILinksError::InvalidRestriction(
                "Restriction required for update".to_string(),
            ));
        }
        if substitution.len() < 2 {
            return Err(ILinksError::InvalidSubstitution(
                "Substitution must contain at least [source, target]".to_string(),
            ));
        }
        let (new_id, source, target) = split_substitution(substitution)?;
        let links = self.db.read_all_links().await?;
        let Some(before) = Self::filter_links(&links, Some(restriction))?
            .into_iter()
            .next()
        else {
            return Err(ILinksError::NoLinksFound);
        };
        if let Some(new_id) = new_id.filter(|id| !is_unassigned(Some(id)) && **id != before.id) {
            return Err(ILinksError::Refused(format!(
                "Cannot rename {} to {new_id}: update keeps the id, so pass Any, Null or the same id",
                before.id
            )));
        }
        let updated = self
            .db
            .update_link(before.id.clone(), source.clone(), target.clone())
            .await
            .inspect_err(|err| error!(error = %err, "Failed to update link"))?;
        let Some(after) = updated else {
            return Err(ILinksError::Refused(format!(
                "Link {} disappeared before it could be updated",
                before.id
            )));
        };
        let id = after.id.clone();
        if let Some(mut handler) = handler {
            handler(LinkChange {
                before: Some(before),
                after: Some(after),
            });
        }
        Ok(id)
    }

    /// Delete the first link matching `restriction`. clink also deletes the
    /// links that refer to it. Returns the id of the deleted link.
    pub async fn delete<F>(
        &self,
        restriction: &[Reference],
        handler: Option<F>,
    ) -> Result<Reference, ILinksError>
    where
        F: FnMut(LinkChange),
    {
        if restriction.is_empty() {
            return Err(ILinksError::InvalidRestriction(
                "Restriction required for delete".to_string(),
            ));
        }
        let links = self.db.read_all_links().await?;
        let Some(before) = Self::filter_links(&links, Some(restriction))?
            .into_iter()
            .next()
        else {
            return Err(ILinksError::NoLinksFound);
        };
        self.db
            .delete_link(before.id.clone())
            .await
            .inspect_err(|err| error!(error = %err, "Failed to delete link"))?;
        let id = before.id.clone();
        if let Some(mut handler) = handler {
            handler(LinkChange {
                before: Some(before),
                after: None,
            });
        }
        Ok(id)
    }

    /// Filter links by a restriction (see [`count`](Self::count)). Variables
    /// match anything; names and addresses match exactly, so
    /// [`LinkConstants::NULL`] matches nothing.
    pub fn filter_links(
        links: &[Link],
        restriction: Option<&[Reference]>,
    ) -> Result<Vec<Link>, ILinksError> {
        let Some(restriction) = restriction.filter(|restriction| !restriction.is_empty()) else {
            return Ok(links.to_vec());
        };
        for element in restriction {
            if element.as_name() == Some("") {
                return Err(ILinksError::InvalidRestriction(
                    "Restriction elements must be names, addresses or variables, got an empty name"
                        .to_string(),
                ));
            }
        }
        let matches =
            |pattern: &Reference, value: &Reference| pattern.is_variable() || pattern == value;
        let fields: fn(&Link) -> Vec<&Reference> = match restriction.len() {
            1 => |link| vec![&link.id],
            2 => |link| vec![&link.source, &link.target],
            3 => |link| vec![&link.id, &link.source, &link.target],
            count => {
                return Err(ILinksError::InvalidRestriction(format!(
                    "Restriction must be [id], [source, target] or [id, source, target], got {count} elements"
                )));
            }
        };
        Ok(links
            .iter()
            .filter(|link| {
                fields(link)
                    .into_iter()
                    .zip(restriction)
                    .all(|(value, pattern)| matches(pattern, value))
            })
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refs(items: &[&str]) -> Vec<Reference> {
        items.iter().map(|item| Reference::name(*item)).collect()
    }

    const NO_HANDLER: Option<fn(LinkChange)> = None;

    #[test]
    fn null_matches_nothing_and_any_matches_everything() {
        let links = vec![
            Link::new("a", "a", "a"),
            Link::new(5, "a", "b"),
            Link::new("c", "b", "a"),
        ];
        let any = LinkConstants::any();
        let null = LinkConstants::null();
        assert_eq!(any, "$any");
        assert_eq!(null, 0_u64);
        assert_eq!(ILinks::filter_links(&links, None).unwrap().len(), 3);
        assert_eq!(
            ILinks::filter_links(&links, Some(std::slice::from_ref(&any)))
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            ILinks::filter_links(&links, Some(std::slice::from_ref(&null))).unwrap(),
            Vec::<Link>::new()
        );
        assert_eq!(
            ILinks::filter_links(&links, Some(&[null, any.clone(), any.clone()])).unwrap(),
            Vec::<Link>::new()
        );
        let by_source = ILinks::filter_links(&links, Some(&[Reference::name("a"), any])).unwrap();
        assert_eq!(by_source.len(), 2);
        let by_address = ILinks::filter_links(&links, Some(&[5_u64.into()])).unwrap();
        assert_eq!(by_address, vec![Link::new(5, "a", "b")]);
        assert!(ILinks::filter_links(&links, Some(&refs(&["", "a"]))).is_err());
        assert!(ILinks::filter_links(&links, Some(&refs(&["a", "b", "c", "d"]))).is_err());
    }

    #[tokio::test]
    async fn creates_updates_and_deletes_with_handlers() {
        let links = ILinks::in_memory();
        let mut changes = Vec::new();
        let id = links
            .create(
                &refs(&["a", "b"]),
                Some(|change: LinkChange| changes.push(change)),
            )
            .await
            .unwrap();
        assert!(id.as_address().is_some());
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].before, None);
        assert_eq!(changes[0].after, Some(Link::new(id.clone(), "a", "b")));

        let named = links
            .create(&refs(&["home", "a", "home"]), NO_HANDLER)
            .await
            .unwrap();
        assert_eq!(named, "home");
        let unnamed = links
            .create(&[LinkConstants::null(), "b".into(), "a".into()], NO_HANDLER)
            .await
            .unwrap();
        assert!(unnamed.as_address().is_some());
        let variable = links
            .create(&refs(&["$x", "home", "b"]), NO_HANDLER)
            .await
            .unwrap();
        assert!(variable.as_address().is_some());

        let mut seen = Vec::new();
        let result = links
            .each(
                Some(&[LinkConstants::any(), "a".into(), LinkConstants::any()]),
                Some(|link: &Link| {
                    seen.push(link.clone());
                    LinkConstants::Break
                }),
            )
            .await
            .unwrap();
        assert_eq!(result, LinkConstants::Break);
        assert_eq!(seen.len(), 1);

        let mut update_changes = Vec::new();
        let updated = links
            .update(
                &refs(&["home"]),
                &[LinkConstants::any(), "b".into(), "home".into()],
                Some(|change: LinkChange| update_changes.push(change)),
            )
            .await
            .unwrap();
        assert_eq!(updated, "home");
        assert_eq!(
            update_changes[0].before,
            Some(Link::new("home", "a", "home"))
        );
        assert_eq!(
            update_changes[0].after,
            Some(Link::new("home", "b", "home"))
        );

        let before = links.count(None).await.unwrap();
        let mut deletions = Vec::new();
        let deleted = links
            .delete(
                std::slice::from_ref(&id),
                Some(|change: LinkChange| deletions.push(change)),
            )
            .await
            .unwrap();
        assert_eq!(deleted, id);
        assert_eq!(deletions[0].after, None);
        assert_eq!(links.count(None).await.unwrap(), before - 1);
    }

    #[tokio::test]
    async fn refuses_addresses_renames_and_missing_links() {
        let links = ILinks::in_memory();
        links
            .create(&refs(&["a", "a", "a"]), NO_HANDLER)
            .await
            .unwrap();
        let before = links.db().read_all_links().await.unwrap();

        let error = links
            .create(&[7_u64.into(), "a".into(), "a".into()], NO_HANDLER)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "clink assigns addresses itself; use a name instead of address 7"
        );
        let error = links.create(&refs(&["a"]), NO_HANDLER).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            "Substitution must contain at least [source, target]"
        );
        let error = links
            .update(&refs(&["a"]), &refs(&["b", "a", "a"]), NO_HANDLER)
            .await
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Cannot rename a to b: update keeps the id, so pass Any, Null or the same id"
        );
        let error = links
            .update(&[LinkConstants::null()], &refs(&["a", "a"]), NO_HANDLER)
            .await
            .unwrap_err();
        assert!(matches!(error, ILinksError::NoLinksFound));
        // A missing name matches no stored link here (clink itself would match all)
        let error = links
            .delete(&refs(&["missing"]), NO_HANDLER)
            .await
            .unwrap_err();
        assert!(matches!(error, ILinksError::NoLinksFound));
        let error = links.delete(&[], NO_HANDLER).await.unwrap_err();
        assert_eq!(error.to_string(), "Restriction required for delete");
        let error = links
            .update(&[], &refs(&["a", "a"]), NO_HANDLER)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "Restriction required for update");
        let error = links
            .create(&[0_u64.into(), "a".into()], NO_HANDLER)
            .await
            .unwrap_err();
        assert!(error.to_string().starts_with("source 0 is NULL"), "{error}");

        assert_eq!(links.db().read_all_links().await.unwrap(), before);
    }
}
