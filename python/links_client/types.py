"""Type markers loaded from a links-notation (.lino) file."""

from pathlib import Path
from typing import Iterable, List, Optional, Union

from links_client.references import (
    Link,
    format_reference,
    is_leaf_node,
    parse_notation,
    reference_of_node,
)

#: Path of the type markers shipped with the package.
DEFAULT_TYPES_PATH = Path(__file__).parent / "types.lino"

__all__ = ["DEFAULT_TYPES_PATH", "parse_types", "load_types", "require_types"]


def parse_types(text: str, origin: str = "types") -> List[Link]:
    """Parse type marker definitions written in links notation.

    Every top-level entry must be a named doublet ``name: source target``, for
    example ``menu-item: type menu-item``. Anything else is rejected so that a
    typo cannot silently drop a marker.
    """
    links: List[Link] = []
    for node in parse_notation(text):
        values = node.values or []
        if node.id is None or len(values) != 2 or not all(is_leaf_node(value) for value in values):
            raise ValueError(f'{origin}: every type marker must be a doublet "name: source target"')
        link = {
            "id": reference_of_node(node),
            "source": reference_of_node(values[0]),
            "target": reference_of_node(values[1]),
        }
        # format_reference rejects names clink cannot store safely ("$x", empty)
        for reference in link.values():
            format_reference(reference)
        links.append(link)
    return links


def load_types(types_path: Optional[Union[str, Path]] = None) -> List[Link]:
    """Load type marker definitions from a .lino file (the packaged types.lino by default)."""
    path = Path(types_path) if types_path is not None else DEFAULT_TYPES_PATH
    return parse_types(path.read_text(encoding="utf-8"), str(path))


def require_types(types: Iterable[Link], required: Iterable[str], origin: str = "types") -> None:
    """Check that the markers a service needs are defined."""
    names = {link["id"] for link in types}
    missing = [name for name in required if name not in names]
    if missing:
        raise ValueError(f"{origin}: missing type marker(s) {', '.join(missing)}")
