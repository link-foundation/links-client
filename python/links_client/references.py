"""Name-first references and parsing of clink output with links-notation.

A reference points at a link. It is either a name (a string such as
``menu-item`` or ``'Главное меню'``) or, for anonymous links, the address clink
assigned (a positive ``int``). Names come first: a reference is only an address
when clink printed it without quotes and it consists of digits.
"""

from typing import Any, Dict, List, Optional, Tuple, Union

from links_notation import Parser, ParseError, quote_reference, reference_quote

Reference = Union[str, int]
Link = Dict[str, Reference]
Change = Dict[str, Optional[Link]]

# clink reads an unquoted ``*`` as "any link" (address 4294967292), never as a name.
_ANY_TOKEN = "*"

__all__ = [
    "Reference",
    "is_address",
    "is_reference",
    "format_reference",
    "reference_from_text",
    "reference_of_node",
    "is_leaf_node",
    "parse_notation",
    "parse_changes",
    "parse_links",
    "format_link",
]


def is_address(value: Any) -> bool:
    """Check whether a value is a link address (a non-negative ``int``)."""
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def is_reference(value: Any) -> bool:
    """Check whether a value can be used as a reference: an address or a non-empty name."""
    return is_address(value) or (isinstance(value, str) and len(value) > 0)


def format_reference(reference: Reference) -> str:
    """Format a reference for a clink query.

    Names are quoted when links-notation needs it. Names made only of digits
    are always quoted, so ``'1'`` stays the name "1" and is never read as
    address 1. The name ``*`` is always quoted too: unquoted, clink reads it as
    "any link", so deleting ``*`` would delete the first link in the database.
    Names starting with ``$`` are rejected because clink prints them unquoted
    and would read them back as variables.
    """
    if is_address(reference):
        return str(reference)
    if not isinstance(reference, str) or not reference:
        raise TypeError(f"Invalid link reference: {reference!r}")
    if reference.startswith("$"):
        raise TypeError(
            f'Link names must not start with "$" (clink reads them as variables): {reference}'
        )
    if (reference.isascii() and reference.isdigit()) or reference == _ANY_TOKEN:
        return f"'{reference}'"
    return quote_reference(reference)


def reference_from_text(text: str, quote: Optional[str] = None) -> Reference:
    """Read a reference: an address for unquoted digits, otherwise a name."""
    if not quote and text.isascii() and text.isdigit():
        return int(text)
    return text


def reference_of_node(node: Any) -> Reference:
    """Read the reference of a parsed links-notation node."""
    quote = getattr(node, "quote", None)
    if quote is None:
        quote = reference_quote(getattr(node, "raw_id", None))
    return reference_from_text(node.id, quote)


def is_leaf_node(node: Any) -> bool:
    """Check whether a parsed node is a plain reference without values."""
    return node.id is not None and not node.values


def _to_doublet(node: Any) -> Optional[Link]:
    """Convert a node of the form ``(id: source target)`` into a link."""
    if node.id is None or not node.values or len(node.values) != 2:
        return None
    source, target = node.values
    if not is_leaf_node(source) or not is_leaf_node(target):
        return None
    return {
        "id": reference_of_node(node),
        "source": reference_of_node(source),
        "target": reference_of_node(target),
    }


def _change_side(node: Any) -> Tuple[bool, Optional[Link]]:
    """Read one side of a change, ``()`` or ``((id: source target))``."""
    if node.id is not None:
        return False, None
    values = node.values or []
    if not values:
        return True, None
    if len(values) == 1:
        link = _to_doublet(values[0])
        return link is not None, link
    return False, None


def _parse_strictly(parser: Parser, text: str) -> List[Any]:
    # parse() recovers silently from unbalanced parentheses by folding the rest
    # of the text into one node; parse_cst() refuses them, as the JavaScript
    # parser does, so an unexpected line cannot swallow the links after it.
    parser.parse_cst(text)
    return parser.parse(text)


def _parse_document(output: str) -> List[Any]:
    parser = Parser()
    try:
        return _parse_strictly(parser, output)
    except ParseError:
        # Read line by line so that one unexpected line (a warning, a stack
        # trace) does not hide the links on the other lines.
        nodes: List[Any] = []
        for line in output.split("\n"):
            if not line.strip():
                continue
            try:
                nodes.extend(_parse_strictly(parser, line))
            except ParseError:
                continue
        return nodes


def _change_of(node: Any) -> Optional[Tuple[Optional[Link], Optional[Link]]]:
    if node.id is not None or not node.values or len(node.values) != 2:
        return None
    before_matched, before = _change_side(node.values[0])
    after_matched, after = _change_side(node.values[1])
    if not (before_matched and after_matched):
        return None
    return before, after


def parse_notation(text: str) -> List[Any]:
    """Parse a links-notation document into nodes (a thin wrapper over the parser)."""
    return Parser().parse(text)


def parse_changes(output: Optional[str]) -> List[Change]:
    """Parse the change records clink prints with ``--changes``.

    ``() ((id: s t))`` is a creation, ``((id: s t)) ((id: s t))`` an update or a
    match, and ``((id: s t)) ()`` a deletion. Returns ``{"before", "after"}``
    dictionaries in output order.
    """
    if not output or not output.strip():
        return []
    changes: List[Change] = []
    for node in _parse_document(output):
        change = _change_of(node)
        if change and (change[0] or change[1]):
            changes.append({"before": change[0], "after": change[1]})
    return changes


def parse_links(output: Optional[str]) -> List[Link]:
    """Parse links from clink output.

    Plain lines ``(id: source target)`` (printed with ``--after`` or
    ``--before``) are returned as they are. A change record contributes the
    link it leaves behind, or the deleted link for a deletion. Lines that are
    not links are skipped.
    """
    if not output or not output.strip():
        return []
    links: List[Link] = []
    for node in _parse_document(output):
        doublet = _to_doublet(node)
        if doublet:
            links.append(doublet)
            continue
        change = _change_of(node)
        if change:
            link = change[1] or change[0]
            if link:
                links.append(link)
    return links


def format_link(link: Link) -> str:
    """Format a link as links notation, ``(id: source target)``."""
    return "({}: {} {})".format(
        format_reference(link["id"]),
        format_reference(link["source"]),
        format_reference(link["target"]),
    )
