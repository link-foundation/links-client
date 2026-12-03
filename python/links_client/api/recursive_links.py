"""RecursiveLinks - Recursive API wrapper for nested lists and dicts"""

from typing import Any, Dict, List, Optional, Sequence, Set, Union

from links_client.api.ilinks import ILinks, LinkConstants
from links_client.references import (
    Link,
    Reference,
    format_reference,
    is_reference,
    parse_notation,
    reference_of_node,
)
from links_client.services.link_db_service import content_name
from links_client.utils.logger import get_logger

logger = get_logger(__name__)

#: Type marker of sequences, defined in types.lino.
SEQUENCE_TYPE = "sequence"

Nested = Union[List[Any], Reference]


def sequence_element_name(sequence: str, position: int) -> str:
    """Name of the link that holds element ``position`` (1-based) of a sequence, e.g. ``colors.2``."""
    return f"{sequence}.{position}"


def _same(a: Any, b: Any) -> bool:
    return type(a) is type(b) and a == b


def _key(reference: Any) -> tuple:
    return (type(reference).__name__, reference)


class RecursiveLinks:
    """RecursiveLinks - Recursive wrapper for ILinks that supports nested structures.

    Converts between Python nested lists/dicts and links:

    - ``[[1, 2], [3, 4]]`` creates the doublets ``(1 2)`` and ``(3 4)``
    - ``{"colors": ["red", "green", "blue"]}`` creates the sequence ``colors``
    - ``{"1": [1, {"2": [5, 6]}, 3, 4]}`` is ``('1': 1 ('2': 5 6) 3 4)``

    Every reference is a name (``str``) or an address (``int``). A list with
    exactly two elements is a doublet. Longer lists become explicit sequences::

        (colors: sequence colors)    the sequence is an instance of `sequence`
        (colors.1: colors red)       element 1
        (colors.2: colors.1 green)   element 2 follows element 1
        (colors.3: colors.2 blue)    element 3 follows element 2

    Anonymous n-ary lists get a name derived from their content (``seq-…``).
    """

    def __init__(self, db_path: Optional[str] = None, **options: Any):
        """
        Args:
            db_path: Path to database file
            options: Options passed to ILinks (and LinkDBService)
        """
        self.links = ILinks(db_path, **options)
        self.db = self.links.db

    def get_links(self) -> ILinks:
        """Get the underlying ILinks instance."""
        return self.links

    def create_from_nested_list(self, nested_list: Sequence[Any]) -> List[Reference]:
        """Create links from a nested list: ``[[1, 2], [3, 4]]`` is ``(1 2)`` and ``(3 4)``.

        Returns the references of the created links: addresses for doublets,
        names for sequences.
        """
        try:
            references: List[Reference] = []
            for item in nested_list:
                if isinstance(item, list):
                    if len(item) < 2:
                        raise ValueError("List items must have at least 2 elements [source, target]")
                    references.append(self._create_value(item, {}, set()))
                else:
                    logger.warning("Skipping non-list item in nested list: %r", item)
            return references
        except Exception as error:
            logger.error("Failed to create from nested list: %s", error)
            raise

    def create_from_nested_dict(self, nested_dict: Dict[str, Any]) -> Dict[str, Reference]:
        """Create links from a nested dict whose keys are names.

        ``{"1": [1, {"2": [5, 6]}, 3, 4]}`` is ``('1': 1 ('2': 5 6) 3 4)``. A
        value with two elements is a named doublet, any other length a named
        sequence. Returns a map of names to the created links' names.
        """
        try:
            reference_map: Dict[str, Reference] = {}
            self._create_entries(nested_dict, reference_map, set())
            return reference_map
        except Exception as error:
            logger.error("Failed to create from nested dict: %s", error)
            raise

    def _create_entries(
        self, mapping: Dict[str, Any], reference_map: Dict[str, Reference], active: Set[int]
    ) -> List[Reference]:
        references: List[Reference] = []
        for name, value in mapping.items():
            if not isinstance(value, list):
                logger.warning("Skipping non-list value in nested dict: %r: %r", name, value)
                continue
            reference = self._create_value(value, reference_map, active, name)
            reference_map[name] = reference
            references.append(reference)
        return references

    def _elements(
        self, items: List[Any], reference_map: Dict[str, Reference], active: Set[int]
    ) -> List[Reference]:
        """Turn list items into references, creating nested links first.

        A nested dict contributes one element per entry, as in links notation.
        """
        elements: List[Reference] = []
        for element in items:
            if isinstance(element, list):
                elements.append(self._create_value(element, reference_map, active))
            elif isinstance(element, dict):
                elements.extend(self._create_entries(element, reference_map, active))
            elif is_reference(element):
                elements.append(element)
            else:
                raise TypeError(
                    f"Elements must be names, addresses, lists or dicts, got {element!r}"
                )
        return elements

    def _create_value(
        self,
        items: List[Any],
        reference_map: Dict[str, Reference],
        active: Set[int],
        name: Optional[str] = None,
    ) -> Reference:
        """Create the link for one list: a doublet for two elements, otherwise a sequence."""
        if id(items) in active:
            raise TypeError(
                "Cannot store a list that contains itself; name the link and refer to the name instead"
            )
        if not items:
            raise ValueError("Cannot create sequence from empty list")
        active.add(id(items))
        try:
            elements = self._elements(items, reference_map, active)
            if len(elements) == 2:
                source, target = elements
                link = (self.db.create_link(source, target) if name is None
                        else self.db.create_named_link(name, source, target))
                return link["id"]
            return self.create_sequence(elements, name)
        finally:
            active.discard(id(items))

    def create_sequence(self, elements: Sequence[Reference], name: Optional[str] = None) -> str:
        """Store references as an explicit sequence and return its name.

        Writes ``(name: sequence name)`` and one named link per element, each
        pointing at the previous one. The name is derived from the content by
        default.
        """
        if not elements:
            raise ValueError("Cannot create sequence from empty list")
        elements = list(elements)
        for element in elements:
            format_reference(element)
        sequence = name if name is not None else content_name("seq", elements)
        self.db.require_types([SEQUENCE_TYPE])
        self.db.ensure_types()

        stored = self.db.read_all_links()
        # Addresses of named links are printed as names; missing addresses are refused
        aliases = self.db.resolve_addresses(elements, stored)
        resolved = [aliases.get(e, e) if isinstance(e, int) else e for e in elements]
        current = self.read_sequence(sequence, stored)
        if current is not None:
            if len(current) == len(resolved) and all(map(_same, current, resolved)):
                return sequence
            raise ValueError(
                f"Sequence {format_reference(sequence)} already holds "
                f"({' '.join(format_reference(element) for element in current)})"
            )

        links: List[Dict[str, Any]] = [{"id": sequence, "source": SEQUENCE_TYPE, "target": sequence}]
        for index, element in enumerate(resolved):
            links.append({
                "id": sequence_element_name(sequence, index + 1),
                "source": sequence if index == 0 else sequence_element_name(sequence, index),
                "target": element,
            })
        # create_links refuses names that are used by other links
        self.db.create_links(links, existing=stored)
        return sequence

    def read_sequence(
        self, sequence: Reference, links: Optional[Sequence[Link]] = None
    ) -> Optional[List[Reference]]:
        """Read the elements of a sequence created by create_sequence.

        Returns None when ``sequence`` is not a sequence.
        """
        all_links = links if links is not None else self.db.read_all_links()
        by_id = {_key(link["id"]): link for link in all_links}
        head = by_id.get(_key(sequence))
        if (not head or not _same(head["source"], SEQUENCE_TYPE)
                or not _same(head["target"], sequence) or not isinstance(sequence, str)):
            return None
        elements: List[Reference] = []
        previous: Reference = sequence
        # Every step consumes a distinct link, so the walk ends even on bad data
        for position in range(1, len(by_id) + 1):
            link = by_id.get(_key(sequence_element_name(sequence, position)))
            if not link or not _same(link["source"], previous):
                break
            elements.append(link["target"])
            previous = link["id"]
        return elements

    def read_as_nested(self, reference: Reference) -> Nested:
        """Expand a reference into nested lists.

        A sequence becomes the list of its elements, a doublet
        ``[source, target]``, and a point (a link whose source and target are
        itself, such as ``(1: 1 1)``) or an unknown reference stays a
        reference. Each link is expanded once: a reference that occurs inside
        its own expansion (a cycle) is returned as the reference itself, and
        any other repeat reuses the value expanded first, so shared structure
        is read in linear time. The walk uses an explicit stack.
        """
        links = self.db.read_all_links()
        by_id = {_key(link["id"]): link for link in links}
        sequences: Dict[tuple, List[Reference]] = {}
        for link in links:
            if _same(link["source"], SEQUENCE_TYPE) and _same(link["target"], link["id"]):
                sequences[_key(link["id"])] = self.read_sequence(link["id"], links) or []

        def children_of(ref: Reference) -> Optional[List[Reference]]:
            if _key(ref) in sequences:
                return sequences[_key(ref)]
            link = by_id.get(_key(ref))
            if not link or (_same(link["source"], ref) and _same(link["target"], ref)):
                return None
            return [link["source"], link["target"]]

        root_children = children_of(reference)
        if root_children is None:
            return reference
        # Iterative depth-first expansion; on_path holds the references being
        # expanded and expanded the value of each reference expanded so far
        root = {"reference": reference, "children": root_children, "result": [], "next": 0}
        stack = [root]
        on_path = {_key(reference)}
        expanded: Dict[tuple, List[Any]] = {}
        while stack:
            frame = stack[-1]
            if frame["next"] == len(frame["children"]):
                stack.pop()
                on_path.discard(_key(frame["reference"]))
                expanded[_key(frame["reference"])] = frame["result"]
                if stack:
                    stack[-1]["result"].append(frame["result"])
                continue
            child = frame["children"][frame["next"]]
            frame["next"] += 1
            if _key(child) in expanded:
                frame["result"].append(expanded[_key(child)])
                continue
            grand_children = None if _key(child) in on_path else children_of(child)
            if grand_children is None:
                frame["result"].append(child)
            else:
                on_path.add(_key(child))
                stack.append({"reference": child, "children": grand_children, "result": [], "next": 0})
        return root["result"]

    def read_as_nested_list(self, restriction: Optional[Sequence[Any]] = None) -> List[List[Reference]]:
        """Read the links matching the restriction as ``[source, target]`` pairs."""
        try:
            result: List[List[Reference]] = []
            visited = set()

            def handler(link: Link) -> LinkConstants:
                if _key(link["id"]) not in visited:
                    visited.add(_key(link["id"]))
                    result.append([link["source"], link["target"]])
                return LinkConstants.CONTINUE

            self.links.each(restriction, handler)
            return result
        except Exception as error:
            logger.error("Failed to read as nested list: %s", error)
            raise

    def to_links_notation(self, input_data: Any) -> str:
        """Convert a nested list or dict to a links notation string.

        - ``[[1, 2], [3, 4]]`` -> ``((1 2) (3 4))``
        - ``{"1": [1, {"2": [5, 6]}, 3, 4]}`` -> ``(('1': 1 ('2': 5 6) 3 4))``

        Integers are addresses and strings are names; names made of digits are
        quoted so that they are not read back as addresses.
        """
        active: Set[int] = set()

        def convert(item: Any, ref_name: Optional[str] = None) -> str:
            if isinstance(item, (list, dict)):
                if id(item) in active:
                    raise TypeError("Cannot convert a structure that contains itself to links notation")
                active.add(id(item))
                try:
                    if isinstance(item, list):
                        inner = " ".join(convert(element) for element in item)
                        return f"({format_reference(ref_name)}: {inner})" if ref_name is not None else f"({inner})"
                    # Nested dict with its own references
                    return " ".join(convert(value, ref) for ref, value in item.items())
                finally:
                    active.discard(id(item))
            return format_reference(item)

        if isinstance(input_data, list):
            return convert(input_data)
        if isinstance(input_data, dict):
            return f"({convert(input_data)})"
        return format_reference(input_data)

    def parse_links_notation(self, notation: str) -> List[Any]:
        """Parse a links notation string with the links-notation parser.

        ``((1 2) (3 4))`` -> ``[[1, 2], [3, 4]]`` and ``(a: b c)`` ->
        ``[{"a": ["b", "c"]}]``. Unquoted digits are addresses (``int``);
        everything else is a name.
        """
        nodes = parse_notation(notation)

        def convert(top: Any) -> List[Any]:
            # Explicit stack instead of recursion, so deep input cannot overflow it
            root = {"node": top, "out": [], "next": 0}
            stack = [root]
            while stack:
                frame = stack[-1]
                values = frame["node"].values or []
                if frame["next"] == len(values):
                    stack.pop()
                    if stack:
                        node = frame["node"]
                        value = {node.id: frame["out"]} if node.id is not None else frame["out"]
                        stack[-1]["out"].append(value)
                    continue
                child = values[frame["next"]]
                frame["next"] += 1
                if not child.values:
                    frame["out"].append([] if child.id is None else reference_of_node(child))
                else:
                    stack.append({"node": child, "out": [], "next": 0})
            return [{top.id: root["out"]}] if top.id is not None else root["out"]

        if len(nodes) == 1:
            return convert(nodes[0])
        return [convert(node)[0] if node.id is not None else convert(node) for node in nodes]
