"""In-memory stand-in for clink 5.x, for tests that must run without clink.

A port of js/tests/support/fake-clink.js. It understands the query forms
LinkDBService sends and copies the clink 5.6.0 behaviour recorded in
experiments/evidence (see the README there):

- links are unique doublets; names are kept next to addresses;
- address 0 is NULL: it matches nothing and cannot be stored;
- a missing *name* in the index position of a restriction matches every link,
  a missing *address* matches nothing;
- create with --auto-create-missing-references makes missing names points
  ``(name: name name)``;
- a new name given to an existing pair renames that link, and a name already
  in use with another pair redefines that link;
- a batch registers its new names first as points, then defines them in
  order; ``(n: r r)`` with r missing is created as the point r renamed to n;
- update to a pair that already exists merges the updated link into the link
  that has the pair (see _merge);
- delete removes every link that refers to the deleted one, transitively.
"""

from collections import deque
from typing import Any, Dict, List, Optional

from links_notation import Parser, reference_quote

from links_client.references import format_reference, reference_of_node
from links_client.services.link_db_service import LinkDBService


def _is_variable(text: Any) -> bool:
    return isinstance(text, str) and text.startswith("$")


# clink reads an unquoted ``*`` as its Any constant (4294967292), never as a name
# (verified with clink 5.6.0); quoted, ``'*'`` is an ordinary name.
_ANY_ERROR = "Cannot ensure unsupported link address 4294967292"


def _is_any_token(node: Any) -> bool:
    if node.id != "*":
        return False
    quote = getattr(node, "quote", None)
    if quote is None:
        quote = reference_quote(getattr(node, "raw_id", None))
    return not quote


class FakeClink:
    def __init__(self) -> None:
        self.links: Dict[int, Dict[str, int]] = {}  # address -> {source, target} (addresses)
        self.names: Dict[str, int] = {}  # name -> address
        self.name_of: Dict[int, str] = {}  # address -> name
        self.queries: List[Dict[str, Any]] = []

    def _allocate(self) -> int:
        address = 1
        while address in self.links:
            address += 1
        return address

    def _print(self, address: int) -> str:
        return format_reference(self.name_of.get(address, address))

    def _print_link(self, address: int, link: Optional[Dict[str, int]] = None) -> str:
        link = link or self.links[address]
        return f"({self._print(address)}: {self._print(link['source'])} {self._print(link['target'])})"

    def _find_pair(self, source: int, target: int) -> Optional[int]:
        for address, link in self.links.items():
            if link["source"] == source and link["target"] == target:
                return address
        return None

    def _set_name(self, address: int, name: str) -> None:
        previous = self.name_of.get(address)
        if previous is not None:
            del self.names[previous]
        self.names[name] = address
        self.name_of[address] = name

    def _drop_name(self, address: int) -> None:
        name = self.name_of.pop(address, None)
        if name is not None:
            self.names.pop(name, None)

    def _resolve(self, node: Any, auto_create: bool, out: List[str]) -> int:
        """Resolve a reference node of a substitution to an address, creating points when allowed."""
        if _is_any_token(node):
            raise RuntimeError(_ANY_ERROR)
        reference = reference_of_node(node)
        if isinstance(reference, int):
            if reference == 0:
                raise RuntimeError("0 is the null link and cannot be used in a substitution")
            if reference not in self.links:
                raise RuntimeError(f"Link {reference} does not exist")
            return reference
        if _is_variable(reference):
            raise RuntimeError(f"Unbound variable {reference}")
        if reference in self.names:
            return self.names[reference]
        if not auto_create:
            raise RuntimeError(f"Reference {reference} does not exist")
        address = self._allocate()
        self.links[address] = {"source": address, "target": address}
        self._set_name(address, reference)
        out.append(f"() ({self._print_link(address)})")
        return address

    def _match(self, node: Any) -> List[int]:
        """Addresses a restriction ``(index: $s $t)`` matches."""
        reference = reference_of_node(node)
        if isinstance(reference, int):
            return [reference] if reference in self.links else []
        if _is_any_token(node) or _is_variable(reference) or reference not in self.names:
            # A missing name acts like a variable here (verified with clink 5.6.0)
            return list(self.links)
        return [self.names[reference]]

    @staticmethod
    def _name_of_node(node: Any) -> Optional[str]:
        if node.id is None:
            return None
        if _is_any_token(node):
            raise RuntimeError(_ANY_ERROR)
        name = reference_of_node(node)
        if isinstance(name, int):
            raise RuntimeError("clink assigns addresses itself")
        return name

    def _create_batch(self, nodes: List[Any], auto_create: bool, out: List[str]) -> None:
        """Create a batch ``() ((a: s t) (s t) ...)``. Names defined in the batch may refer to each other."""
        # clink registers the new names of a batch first, so they are not
        # auto-created as points when an earlier link refers to them.
        fresh = set()
        for node in nodes:
            name = self._name_of_node(node)
            if name is not None and name not in self.names:
                address = self._allocate()
                self.links[address] = {"source": address, "target": address}
                self._set_name(address, name)
                fresh.add(address)
        for node in nodes:
            name = self._name_of_node(node)
            source = self._resolve(node.values[0], auto_create, out)
            target = self._resolve(node.values[1], auto_create, out)
            address = None if name is None else self.names.get(name)
            owner = self._find_pair(source, target)
            if owner is not None and owner != address and owner in fresh:
                # (a: b b) before b is defined: b is still a point here. clink
                # 5.6.0 then loses one of the links in ways this emulator does
                # not copy (experiments/evidence/probe-points-560.txt);
                # LinkDBService refuses it.
                raise RuntimeError(
                    f"FakeClink does not emulate {node} colliding with the point {self._print_link(owner)}"
                )
            if address is None:
                if owner is not None:
                    out.append(f"({self._print_link(owner)}) ({self._print_link(owner)})")
                    continue
                created = self._allocate()
                self.links[created] = {"source": source, "target": target}
                out.append(f"() ({self._print_link(created)})")
                continue
            if address in fresh:
                fresh.discard(address)
                if owner is not None and owner != address:
                    # A new name for an existing pair renames that link
                    del self.links[address]
                    self._drop_name(address)
                    self._set_name(owner, name)
                    out.append(f"({self._print_link(owner)}) ({self._print_link(owner)})")
                    continue
                self.links[address] = {"source": source, "target": target}
                out.append(f"() ({self._print_link(address)})")
                continue
            link = self.links[address]
            if link["source"] == source and link["target"] == target:
                out.append(f"({self._print_link(address)}) ({self._print_link(address)})")
            elif owner is not None:
                self._merge(address, owner, out)
            else:
                # A name in use with another pair: the link is redefined
                before = self._print_link(address)
                self.links[address] = {"source": source, "target": target}
                out.append(f"({before}) ({self._print_link(address)})")

    def _merge(self, address: int, survivor: int, out: List[str], clear_name_first: bool = False) -> None:
        """Merge ``address`` into ``survivor``, as clink does when a link is
        updated or redefined to a pair that already exists: links that referred
        to it now refer to the survivor, and a link that thereby duplicates
        another pair is merged into that one in turn."""
        queue = deque([(address, survivor)])
        while queue:
            gone, keep = queue.popleft()
            if gone == keep or gone not in self.links:
                continue
            if clear_name_first:
                self._drop_name(gone)
            before = self._print_link(gone)
            for other, link in list(self.links.items()):
                if other == gone or (link["source"] != gone and link["target"] != gone):
                    continue
                source = keep if link["source"] == gone else link["source"]
                target = keep if link["target"] == gone else link["target"]
                owner = self._find_pair(source, target)
                if owner is not None and owner != other:
                    queue.append((other, owner))
                    continue
                previous = self._print_link(other)
                link["source"] = source
                link["target"] = target
                out.append(f"({previous}) ({self._print_link(other)})")
            out.append(f"({before}) ()")
            del self.links[gone]
            self._drop_name(gone)

    def _delete(self, addresses: List[int], out: List[str]) -> None:
        doomed: List[int] = []
        doomed_set = set()
        work = list(addresses)
        while work:
            address = work.pop()
            if address in doomed_set or address not in self.links:
                continue
            doomed.append(address)
            doomed_set.add(address)
            for other, link in self.links.items():
                if other not in doomed_set and (link["source"] == address or link["target"] == address):
                    work.append(other)

        # clink clears the names of deleted links before it prints them
        def show(address: int) -> str:
            return str(address) if address in doomed_set else self._print(address)

        for address in doomed:
            link = self.links[address]
            out.append(f"(({address}: {show(link['source'])} {show(link['target'])})) ()")
        for address in doomed:
            del self.links[address]
            self._drop_name(address)

    def _update(self, index: List[int], substitution: Any, auto_create: bool, out: List[str]) -> None:
        for address in index:
            if address not in self.links:
                continue
            source_node, target_node = substitution.values
            source = self._resolve(source_node, auto_create, out)
            target = self._resolve(target_node, auto_create, out)
            owner = self._find_pair(source, target)
            if owner is not None and owner != address:
                self._merge(address, owner, out, clear_name_first=True)
                continue
            before = self._print_link(address)
            self.links[address] = {"source": source, "target": target}
            out.append(f"({before}) ({self._print_link(address)})")

    def run(
        self,
        query: str,
        before: bool = False,
        changes: bool = False,
        after: bool = False,
        trace: bool = False,
        auto_create_missing_references: bool = False,
    ) -> str:
        """Run a query like ``clink <query> --db <db> [flags]``; same flags as LinkDBService.execute_query."""
        self.queries.append({"query": query, "changes": changes, "after": after,
                             "auto_create_missing_references": auto_create_missing_references})
        lines: List[str] = []
        if before:
            lines.extend(self.dump())
        out: List[str] = []
        nodes = Parser().parse(query) if query.strip() else []
        for node in nodes:
            values = node.values or []
            if len(values) != 2:
                raise RuntimeError(f"Unsupported query: {query}")
            restriction, substitution = values
            restricted = restriction.values or []
            substituted = substitution.values or []
            if not restricted:
                self._create_batch(substituted, auto_create_missing_references, out)
                continue
            if len(restricted) != 1:
                raise RuntimeError(f"Unsupported restriction: {query}")
            index = self._match(restricted[0])
            if not substituted:
                self._delete(index, out)
            elif all(_is_variable(item.id) for item in substituted[0].values):
                for address in index:
                    out.append(f"({self._print_link(address)}) ({self._print_link(address)})")
            else:
                self._update(index, substituted[0], auto_create_missing_references, out)
        if changes:
            lines.extend(out)
        if after:
            lines.extend(self.dump())
        return "\n".join(lines)

    def dump(self) -> List[str]:
        """The database as clink prints it with --after."""
        return [self._print_link(address) for address in sorted(self.links)]


class MemoryLinkDB(LinkDBService):
    """LinkDBService over a FakeClink: the real query building and output
    parsing, without starting clink."""

    def __init__(self, **options: Any):
        super().__init__("memory.links", **options)
        self.clink = FakeClink()

    def execute_query(self, query: str, before: bool = False, changes: bool = False,
                      after: bool = False, trace: bool = False,
                      auto_create_missing_references: bool = False) -> str:
        return self.clink.run(query, before=before, changes=changes, after=after, trace=trace,
                              auto_create_missing_references=auto_create_missing_references)

    def remove_database(self) -> None:
        self.clink = FakeClink()
        self._types_ready = None
