"""ILinks - Universal flat API compatible with Platform.Data ILinks interface"""

from enum import Enum
from typing import Any, Callable, Dict, List, Optional, Sequence

from links_client.references import Link, Reference, is_reference
from links_client.services.link_db_service import NULL_ADDRESS, LinkDBService
from links_client.utils.logger import get_logger

logger = get_logger(__name__)


class LinkConstants(Enum):
    """Constants for ILinks operations.

    - ``NULL`` is address 0, which clink reads as "no link": it is never
      stored, so a restriction that contains it matches nothing.
    - ``ANY`` is a variable, as in clink queries (``$any``); it matches any
      reference. Restrictions accept the member or its value.
    """

    CONTINUE = "continue"
    BREAK = "break"
    NULL = NULL_ADDRESS
    ANY = "$any"


def is_variable(value: Any) -> bool:
    """Check whether a restriction element is a variable.

    clink writes variables as ``$name`` (the universal read form is
    ``((($i: $s $t)) (($i: $s $t)))``); a variable matches any reference.
    Names starting with ``$`` cannot be stored, so a variable never collides
    with a name.
    """
    return isinstance(value, str) and value.startswith("$")


def _plain(value: Any) -> Any:
    """Replace a LinkConstants member by its value."""
    return value.value if isinstance(value, LinkConstants) else value


def _same(a: Any, b: Any) -> bool:
    return type(a) is type(b) and a == b


def _split(substitution: Sequence[Any]) -> tuple:
    values = [_plain(value) for value in substitution]
    if len(values) == 2:
        return None, values[0], values[1]
    return values[0], values[1], values[2]


class ILinks:
    """ILinks - Universal flat Turing complete API for Links.

    Compatible with https://github.com/linksplatform/Data/blob/main/csharp/Platform.Data/ILinks.cs

    Flat meaning it only works with a single link at a time. References are
    names or addresses (see links_client.references); a restriction is
    ``[id]``, ``[source, target]`` or ``[id, source, target]`` where each
    element is a reference or a variable such as ``LinkConstants.ANY``.
    """

    def __init__(self, db_path: Optional[str] = None, link_db: Optional[LinkDBService] = None,
                 **options: Any):
        """
        Args:
            db_path: Path to database file
            link_db: Link database to use instead of creating one
            options: Options passed to LinkDBService
        """
        self.db = link_db or LinkDBService(db_path, **options)
        self.constants = LinkConstants

    def get_constants(self) -> type:
        """Get the constants for this Links instance (the LinkConstants enum)."""
        return self.constants

    def count(self, restriction: Optional[Sequence[Any]] = None) -> int:
        """Count links matching the restriction (None for all)."""
        try:
            return len(self._filter_links(self.db.read_all_links(), restriction))
        except Exception as error:
            logger.error("Failed to count links: %s", error)
            raise

    def each(
        self,
        restriction: Optional[Sequence[Any]] = None,
        handler: Optional[Callable[[Link], Any]] = None,
    ) -> LinkConstants:
        """Call handler for each link matching the restriction.

        The handler returns CONTINUE or BREAK. Returns CONTINUE if every link
        was visited, BREAK if the handler stopped the iteration.
        """
        try:
            filtered = self._filter_links(self.db.read_all_links(), restriction)
            if handler:
                for link in filtered:
                    if handler(link) == LinkConstants.BREAK:
                        return LinkConstants.BREAK
            return LinkConstants.CONTINUE
        except Exception as error:
            logger.error("Failed to iterate links: %s", error)
            raise

    def create(
        self,
        substitution: Optional[Sequence[Any]] = None,
        handler: Optional[Callable[[Dict[str, Any]], None]] = None,
    ) -> Reference:
        """Create a new link and return its name or address.

        The substitution is ``[source, target]`` or ``[id, source, target]``. A
        name in the id position creates a named link ``(id: source target)``;
        ANY, NULL or None there lets clink assign an address.
        """
        try:
            if not substitution or len(substitution) < 2:
                raise ValueError("Substitution must contain at least [source, target]")
            link_id, source, target = _split(substitution)
            if link_id is None or _same(link_id, NULL_ADDRESS) or is_variable(link_id):
                link = self.db.create_link(source, target)
            elif isinstance(link_id, str):
                link = self.db.create_named_link(link_id, source, target)
            else:
                raise TypeError(
                    f"clink assigns addresses itself; use a name instead of address {link_id!r}"
                )
            if handler:
                handler({"before": None, "after": link})
            return link["id"]
        except Exception as error:
            logger.error("Failed to create link: %s", error)
            raise

    def update(
        self,
        restriction: Optional[Sequence[Any]] = None,
        substitution: Optional[Sequence[Any]] = None,
        handler: Optional[Callable[[Dict[str, Any]], None]] = None,
    ) -> Reference:
        """Update the first link matching the restriction; returns its name or address.

        When another link already had the new pair, clink merges the two and
        the surviving link is reported.
        """
        try:
            if not restriction:
                raise ValueError("Restriction required for update")
            if not substitution or len(substitution) < 2:
                raise ValueError("Substitution must contain at least [source, target]")
            filtered = self._filter_links(self.db.read_all_links(), restriction)
            if not filtered:
                raise ValueError("No links found matching restriction")

            link_to_update = filtered[0]
            new_id, new_source, new_target = _split(substitution)
            if (new_id is not None and not _same(new_id, NULL_ADDRESS) and not is_variable(new_id)
                    and not _same(new_id, link_to_update["id"])):
                raise ValueError(
                    f"Cannot rename {link_to_update['id']} to {new_id}: update keeps the id, "
                    "so pass ANY, NULL or the same id"
                )
            before = dict(link_to_update)
            updated = self.db.update_link(link_to_update["id"], new_source, new_target)
            if not updated:
                raise RuntimeError(
                    f"Link {link_to_update['id']} disappeared before it could be updated"
                )
            if handler:
                handler({"before": before, "after": updated})
            return updated["id"]
        except Exception as error:
            logger.error("Failed to update link: %s", error)
            raise

    def delete(
        self,
        restriction: Optional[Sequence[Any]] = None,
        handler: Optional[Callable[[Dict[str, Any]], None]] = None,
    ) -> Reference:
        """Delete the first link matching the restriction; returns its name or address.

        clink also deletes the links that refer to the deleted one.
        """
        try:
            if not restriction:
                raise ValueError("Restriction required for delete")
            filtered = self._filter_links(self.db.read_all_links(), restriction)
            if not filtered:
                raise ValueError("No links found matching restriction")
            link_to_delete = filtered[0]
            before = dict(link_to_delete)
            self.db.delete_link(link_to_delete["id"])
            if handler:
                handler({"before": before, "after": None})
            return link_to_delete["id"]
        except Exception as error:
            logger.error("Failed to delete link: %s", error)
            raise

    def _filter_links(
        self, links: List[Link], restriction: Optional[Sequence[Any]]
    ) -> List[Link]:
        """Keep the links that match ``[id]``, ``[source, target]`` or ``[id, source, target]``."""
        if not restriction:
            return links
        pattern = [_plain(element) for element in restriction]
        for element in pattern:
            if not is_variable(element) and not is_reference(element):
                raise TypeError(
                    f"Restriction elements must be names, addresses or variables, got {element!r}"
                )
        if len(pattern) == 1:
            fields = ["id"]
        elif len(pattern) == 2:
            fields = ["source", "target"]
        else:
            fields = ["id", "source", "target"]
            pattern = pattern[:3]
        return [
            link for link in links
            if all(is_variable(value) or _same(value, link[field])
                   for field, value in zip(fields, pattern))
        ]
