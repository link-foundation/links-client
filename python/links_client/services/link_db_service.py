"""LinkDBService - Service wrapper for link-cli (clink) database operations.

Links are doublets ``(id: source target)``. Every reference is name-first: a
string name such as ``menu-item``, or the numeric address clink assigned to an
anonymous link. Type markers are loaded from a .lino file (see types.lino)
instead of being numbers in code.
"""

import hashlib
import os
import subprocess
from pathlib import Path
from typing import Any, Dict, Iterable, List, Optional, Sequence, Union

from links_client.js_json import stringify
from links_client.references import (
    Link,
    Reference,
    format_link,
    format_reference,
    is_reference,
    parse_changes,
    parse_links,
)
from links_client.types import DEFAULT_TYPES_PATH, load_types, require_types
from links_client.utils.logger import get_logger

logger = get_logger(__name__)

# Default database path
DEFAULT_DB_DIR = Path(__file__).parent.parent.parent.parent / "data"
DEFAULT_DB_FILE = DEFAULT_DB_DIR / "linkdb.links"

#: Address 0 is NULL ("no link") in clink: it is never a wildcard and cannot be created.
NULL_ADDRESS = 0

READ_ALL_QUERY = "((($i: $s $t)) (($i: $s $t)))"


def content_name(prefix: str, content: Any) -> str:
    """Build a link name from content, e.g. ``menu-item-3f2a9c1b7d4e``.

    The content is serialized exactly like ``JSON.stringify`` does (see
    :mod:`links_client.js_json`), so the JavaScript client derives the same
    name for the same content.
    """
    text = stringify(content)
    return f"{prefix}-{hashlib.sha256(text.encode('utf-8')).hexdigest()[:12]}"


def database_files(db_path: Union[str, Path]) -> List[str]:
    """Files clink keeps for a database: the links file, its lock file and
    the names file ``<directory>/<stem>.names.links``."""
    path = Path(db_path)
    return [str(path), f"{path}.lock", str(path.with_name(f"{path.stem}.names.links"))]


def _check_reference(value: Any, role: str) -> str:
    if is_reference(value) and value == NULL_ADDRESS:
        raise TypeError(
            f'{role} 0 is NULL ("no link") in clink and cannot be stored; '
            "use a name or an existing address"
        )
    if not is_reference(value):
        raise TypeError(f"{role} must be a link name or address, got {value!r}")
    return format_reference(value)


def _check_name(value: Any) -> str:
    if not isinstance(value, str):
        raise TypeError(
            f"clink assigns addresses itself; use a name instead of address {value!r}"
        )
    return _check_reference(value, "name")


def _same_pair(link: Optional[Link], source: Reference, target: Reference) -> bool:
    return link is not None and _same(link["source"], source) and _same(link["target"], target)


def _same(a: Any, b: Any) -> bool:
    """Compare references; the name "1" and the address 1 are different."""
    return type(a) is type(b) and a == b


def _key(reference: Reference) -> tuple:
    return (type(reference).__name__, reference)


def check_named_links(links: Sequence[Dict[str, Any]], existing: Sequence[Link]) -> List[Link]:
    """Check named links against the stored links before they are created.

    clink silently rewrites data in these cases, so they are errors here:

    - the name is in use with another pair: clink would redefine that link;
    - the pair is in use under another id: doublets are unique, so clink
      would rename that link (the old name or address stops printing);
    - the link is ``(n: r r)`` and ``r`` is neither stored nor defined earlier
      in the batch: clink first makes ``r`` the point ``(r: r r)``, which owns
      the pair, and then renames that point to ``n`` instead of storing
      ``(n: r r)``.

    Returns the named links that already exist and need no query.
    """
    by_id = {_key(link["id"]): link for link in existing}
    by_pair = {(_key(link["source"]), _key(link["target"])): link for link in existing}
    present: List[Link] = []
    planned: Dict[tuple, Dict[str, Any]] = {}
    defined = set()
    for link in links:
        if link.get("id") is None:
            continue
        name = link["id"]
        current = by_id.get(_key(name))
        if current:
            if not _same_pair(current, link["source"], link["target"]):
                raise ValueError(
                    f"Link name {format_reference(name)} is already used by {format_link(current)}"
                )
            present.append(current)
            defined.add(_key(name))
            continue
        source, target = link["source"], link["target"]
        if (_same(source, target) and not _same(source, name) and isinstance(source, str)
                and _key(source) not in by_id and _key(source) not in defined):
            point = format_link({"id": source, "source": source, "target": source})
            raise ValueError(
                f"Cannot create {format_link(link)}: {format_reference(source)} is not stored yet, "
                f"so clink would create the point {point} first, and doublets are unique, so clink "
                f"would rename that point instead; create {format_reference(source)} first"
            )
        defined.add(_key(name))
        pair = (_key(source), _key(target))
        owner = by_pair.get(pair) or planned.get(pair)
        if owner and not _same(owner["id"], name):
            raise ValueError(
                f"Cannot create {format_link(link)}: the pair already belongs to "
                f"{format_link(owner)}, and doublets are unique, so clink would rename that link"
            )
        planned[pair] = link
    return present


class LinkDBService:
    """Wrapper for link-cli database operations.

    Uses the clink tool (link-cli) for associative link-based data storage.
    """

    def __init__(
        self,
        db_path: Optional[Union[str, Path]] = None,
        *,
        auto_create_missing_references: bool = True,
        types_path: Optional[Union[str, Path]] = None,
        clink_path: str = "clink",
    ):
        """
        Args:
            db_path: Database file (defaults to data/linkdb.links)
            auto_create_missing_references: Let create and update create missing
                references as point links (clink's --auto-create-missing-references)
            types_path: .lino file with the type markers (defaults to the packaged types.lino)
            clink_path: clink executable
        """
        self.db_path = str(db_path or DEFAULT_DB_FILE)
        self.auto_create_missing_references = auto_create_missing_references
        self.clink_path = clink_path
        self.types_path = str(types_path or DEFAULT_TYPES_PATH)
        self.types = load_types(self.types_path)
        self._types_ready: Optional[List[Optional[Link]]] = None

    def execute_query(
        self,
        query: str,
        before: bool = False,
        changes: bool = False,
        after: bool = False,
        trace: bool = False,
        auto_create_missing_references: bool = False,
    ) -> str:
        """Execute a clink command and return its output.

        Raises:
            RuntimeError: If clink is not available or the query fails
        """
        command = [self.clink_path, query, "--db", self.db_path]
        if before:
            command.append("--before")
        if changes:
            command.append("--changes")
        if after:
            command.append("--after")
        if trace:
            command.append("--trace")
        if auto_create_missing_references:
            command.append("--auto-create-missing-references")

        # Include ~/.dotnet/tools, where `dotnet tool install --global` puts clink
        env = os.environ.copy()
        dotnet_tools = os.path.join(os.path.expanduser("~"), ".dotnet", "tools")
        env["PATH"] = os.pathsep.join([dotnet_tools, env.get("PATH", "")])

        logger.debug("Executing clink command: %s", command)
        try:
            result = subprocess.run(
                command, capture_output=True, text=True, encoding="utf-8", env=env, check=True
            )
        except FileNotFoundError:
            logger.error("clink command not found - link-cli may not be installed")
            raise RuntimeError(
                "LinkDB not available: clink command not found. Please install link-cli."
            )
        except subprocess.CalledProcessError as error:
            detail = (error.stderr or "").strip() or (error.stdout or "").strip() or str(error)
            logger.error("Failed to execute clink command: %s (query: %s)", detail, query)
            raise RuntimeError(f"LinkDB query failed: {detail}")

        if result.stderr:
            logger.warning("clink command produced stderr: %s", result.stderr)
        return result.stdout.strip()

    def parse_links(self, output: str) -> List[Link]:
        """Parse links ``(id: source target)`` from clink output."""
        return parse_links(output)

    def parse_changes(self, output: str) -> List[Dict[str, Optional[Link]]]:
        """Parse the change records of a query run with ``changes=True``."""
        return parse_changes(output)

    def resolve_addresses(
        self, references: Iterable[Reference], existing: Optional[Sequence[Link]] = None
    ) -> Dict[int, Reference]:
        """Map numeric references that are addresses of named links to those names.

        clink prints such links by name. Addresses of anonymous links are left out.

        An address that does not exist is an error: clink assigns addresses
        itself, and with auto-create it would make a missing address the point
        ``(5: 5 5)``, or give the new link that address (``() ((1 2))`` with 2
        missing stores ``(2: 1 2)``). Links that do not exist yet are referred
        to by name.
        """
        known = {link["id"] for link in existing or [] if isinstance(link["id"], int)}
        aliases: Dict[int, Reference] = {}
        seen = set()
        for reference in references:
            if (not isinstance(reference, int) or isinstance(reference, bool)
                    or reference == NULL_ADDRESS or reference in known or reference in seen):
                continue
            seen.add(reference)
            link = self.read_link(reference)
            if not link:
                raise ValueError(
                    f"Address {reference} does not exist; clink assigns addresses itself and "
                    f"would turn it into the point ({reference}: {reference} {reference}) or into "
                    "the address of the new link, so refer to links that do not exist yet by name"
                )
            if not _same(link["id"], reference):
                aliases[reference] = link["id"]
        return aliases

    @staticmethod
    def _alias(aliases: Dict[int, Reference], reference: Reference) -> Reference:
        if isinstance(reference, int) and not isinstance(reference, bool):
            return aliases.get(reference, reference)
        return reference

    def _prepare_links(
        self, links: Sequence[Dict[str, Any]], existing: Sequence[Link]
    ) -> tuple:
        """Replace addresses of named links by their names, then check the
        links with check_named_links."""
        aliases = self.resolve_addresses(
            [ref for link in links for ref in (link["source"], link["target"])], existing
        )
        resolved = [
            {**link, "source": self._alias(aliases, link["source"]),
             "target": self._alias(aliases, link["target"])}
            for link in links
        ]
        return resolved, check_named_links(resolved, existing)

    def create_link(self, source: Reference, target: Reference) -> Link:
        """Create an anonymous link ``(source target)``.

        Doublets are unique, so creating an existing pair returns the existing link.
        """
        _check_reference(source, "source")
        _check_reference(target, "target")
        # An address that belongs to a named link is printed as that name.
        aliases = self.resolve_addresses([source, target])
        source = self._alias(aliases, source)
        target = self._alias(aliases, target)
        query = f"() (({format_reference(source)} {format_reference(target)}))"
        output = self.execute_query(
            query, changes=True,
            auto_create_missing_references=self.auto_create_missing_references,
        )
        # With auto-create clink also reports the point links it created for
        # missing references, and not necessarily in query order.
        for change in parse_changes(output):
            if _same_pair(change["after"], source, target):
                return change["after"]
        raise RuntimeError("Failed to parse created link")

    def create_named_link(self, name: str, source: Reference, target: Reference) -> Link:
        """Create a named link ``(name: source target)``, e.g. ``(home: menu-item home)``.

        Creating it again is a no-op. A name that is already used with another
        pair, or a pair that already belongs to another link, is an error,
        because clink would redefine or rename that link.
        """
        ref = _check_name(name)
        _check_reference(source, "source")
        _check_reference(target, "target")
        resolved, present = self._prepare_links(
            [{"id": name, "source": source, "target": target}], self.read_all_links()
        )
        if present:
            return present[0]
        link = resolved[0]
        query = f"() (({ref}: {format_reference(link['source'])} {format_reference(link['target'])}))"
        output = self.execute_query(
            query, changes=True,
            auto_create_missing_references=self.auto_create_missing_references,
        )
        for change in parse_changes(output):
            if change["after"] and _same(change["after"]["id"], name):
                return change["after"]
        raise RuntimeError("Failed to parse created link")

    def create_links(
        self, links: Sequence[Dict[str, Any]], existing: Optional[Sequence[Link]] = None
    ) -> List[Optional[Link]]:
        """Create several links in one query.

        Named links are ``{"id", "source", "target"}``, anonymous ones
        ``{"source", "target"}``. Names may refer to each other in any order.
        Named links are checked like in create_named_link first. Returns the
        resulting links in input order.
        """
        if not links:
            return []
        for link in links:
            _check_reference(link["source"], "source")
            _check_reference(link["target"], "target")
            if link.get("id") is not None:
                _check_name(link["id"])
        resolved, _ = self._prepare_links(
            links, existing if existing is not None else self.read_all_links()
        )
        parts = []
        for link in resolved:
            pair = f"{format_reference(link['source'])} {format_reference(link['target'])}"
            parts.append(f"({pair})" if link.get("id") is None
                         else f"({format_reference(link['id'])}: {pair})")
        output = self.execute_query(
            f"() ({' '.join(parts)})", changes=True,
            auto_create_missing_references=self.auto_create_missing_references,
        )
        changes = parse_changes(output)
        results: List[Optional[Link]] = []
        for link in resolved:
            match = None
            if link.get("id") is not None:
                match = next((c["after"] for c in changes
                              if c["after"] and _same(c["after"]["id"], link["id"])), None)
            if match is None:
                match = next((c["after"] for c in changes
                              if _same_pair(c["after"], link["source"], link["target"])), None)
            results.append(match)
        return results

    def read_all_links(self) -> List[Link]:
        """Read all links from the database."""
        return parse_links(self.execute_query(READ_ALL_QUERY, after=True))

    def read_link(self, link_id: Reference) -> Optional[Link]:
        """Read a link by name or address; None if it does not exist."""
        if not is_reference(link_id) or link_id == NULL_ADDRESS:
            return None
        ref = format_reference(link_id)
        output = self.execute_query(f"((({ref}: $s $t)) (({ref}: $s $t)))", changes=True)
        # clink treats a name that does not exist like a variable in this
        # position and matches every link, so keep only the requested one.
        found = [change["after"] for change in parse_changes(output) if change["after"]]
        for link in found:
            if _same(link["id"], link_id):
                return link
        # An address matches at most one link; a named link prints its name.
        if isinstance(link_id, int) and len(found) == 1:
            return found[0]
        return None

    def find_links(
        self,
        id: Optional[Reference] = None,  # noqa: A002 - mirrors the link field
        source: Optional[Reference] = None,
        target: Optional[Reference] = None,
    ) -> List[Link]:
        """Find links by any combination of id, source and target (compared exactly)."""
        restriction = {"id": id, "source": source, "target": target}
        return [
            link for link in self.read_all_links()
            if all(value is None or _same(link[key], value) for key, value in restriction.items())
        ]

    def update_link(
        self, link_id: Reference, new_source: Reference, new_target: Reference
    ) -> Optional[Link]:
        """Update a link; None if the link does not exist.

        If another link already has the new pair, clink merges the two (links
        that referred to the updated link now refer to the other one, and a
        link that thereby duplicates another pair is merged too) and the
        surviving link is returned.
        """
        _check_reference(link_id, "id")
        _check_reference(new_source, "source")
        _check_reference(new_target, "target")
        existing = self.read_link(link_id)
        if not existing:
            return None
        aliases = self.resolve_addresses([new_source, new_target])
        source = self._alias(aliases, new_source)
        target = self._alias(aliases, new_target)
        substitution = f"{format_reference(source)} {format_reference(target)}"
        if (_same(source, target) and isinstance(source, str)
                and not _same(source, existing["id"]) and not self.read_link(source)):
            # clink would create the point (r: r r), which owns the new pair,
            # and merge the updated link into it.
            point = format_link({"id": source, "source": source, "target": source})
            raise ValueError(
                f"Cannot update {format_link(existing)} to ({substitution}): "
                f"{format_reference(source)} does not exist, so clink would create the point "
                f"{point} and merge the link into it; create {format_reference(source)} first"
            )
        ref = format_reference(existing["id"])
        output = self.execute_query(
            f"((({ref}: $s $t)) (({ref}: {substitution})))", changes=True,
            auto_create_missing_references=self.auto_create_missing_references,
        )
        changes = parse_changes(output)
        # An update lists links by name: check the markers again if it
        # changed or merged one
        if any(link and any(_same(marker["id"], link["id"]) for marker in self.types)
               for change in changes for link in (change["before"], change["after"])):
            self._types_ready = None
        for change in changes:
            if change["before"] and _same(change["before"]["id"], existing["id"]) and change["after"]:
                return change["after"]
        merged = self.find_links(source=source, target=target)
        return merged[0] if merged else None

    def delete_link(self, link_id: Reference) -> bool:
        """Delete a link. clink also deletes every link that refers to it.

        Returns True if the link existed and was deleted.
        """
        existing = self.read_link(link_id)
        if not existing:
            return False
        ref = format_reference(existing["id"])
        output = self.execute_query(f"((({ref}: $s $t)) ())", changes=True)
        # clink lists deleted links by address, so a marker deleted along with
        # the link cannot be recognised by name: check the markers again after
        # any delete that took more than the link itself
        cascaded = len(parse_changes(output)) > 1
        if cascaded or any(_same(link["id"], existing["id"]) for link in self.types):
            self._types_ready = None
        return True

    def ensure_types(self, force: bool = False) -> List[Optional[Link]]:
        """Make sure the type markers from the types file exist in the database.

        The first call writes them with one query; later calls reuse the result.
        """
        if self._types_ready is None or force:
            existing = self.read_all_links()
            try:
                check_named_links(self.types, existing)
            except ValueError as error:
                raise ValueError(
                    f"Type markers from {self.types_path} conflict with the database: {error}"
                ) from error
            self._types_ready = self.create_links(self.types, existing=existing)
        return self._types_ready

    def require_types(self, names: Iterable[str]) -> None:
        """Check that the given markers are defined in the types file."""
        require_types(self.types, names, self.types_path)

    def create_instance(self, type_name: str, name: str) -> Link:
        """Create an instance of a type marker, ``(name: type name)``."""
        self.require_types([type_name])
        self.ensure_types()
        return self.create_named_link(name, type_name, name)

    def get_instances(self, type_name: str, links: Optional[Sequence[Link]] = None) -> List[Link]:
        """List the instances of a type marker: links ``(name: type name)``."""
        all_links = links if links is not None else self.read_all_links()
        return [
            link for link in all_links
            if _same(link["source"], type_name) and _same(link["target"], link["id"])
        ]

    def store_menu_item(self, menu_item: Dict[str, Any]) -> str:
        """Store menu item data as an instance of the ``menu-item`` marker.

        The name is derived from the item content. Returns the link name.
        """
        return self.create_instance("menu-item", content_name("menu-item", menu_item))["id"]

    def get_all_menu_items(self) -> List[Link]:
        """Get all menu item links ``(name: menu-item name)``."""
        return self.get_instances("menu-item")

    def delete_menu_item(self, link_id: Reference) -> bool:
        """Delete a menu item link ``(name: menu-item name)``.

        Other links, such as the type markers (whose deletion would cascade to
        every instance), are left alone and False is returned.
        """
        existing = self.read_link(link_id)
        if existing is None or existing["source"] != "menu-item" or existing["target"] != existing["id"]:
            return False
        return self.delete_link(existing["id"])

    def remove_database(self) -> None:
        """Remove the database files (links, names and lock files)."""
        for file in database_files(self.db_path):
            try:
                os.remove(file)
            except FileNotFoundError:
                pass
        self._types_ready = None

    def clear_database(self) -> bool:
        """Clear all data from the database (type markers included)."""
        try:
            self.execute_query("((($i: $s $t)) ())", changes=True)
        except Exception as error:
            logger.error("Failed to clear database: %s", error)
            raise
        self._types_ready = None
        return True
