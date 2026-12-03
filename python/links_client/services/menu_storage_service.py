"""MenuStorageService - Service for storing menu configuration using link-cli"""

import json
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence, Union
from urllib.parse import quote

from links_client.references import Link, Reference
from links_client.services.link_db_service import NULL_ADDRESS, LinkDBService, content_name
from links_client.utils.logger import get_logger

logger = get_logger(__name__)

# Data directory for storing menu item content
DATA_DIR = Path(__file__).parent.parent.parent.parent / "data" / "menu-items"

#: Type marker of menu items, defined in types.lino.
MENU_ITEM_TYPE = "menu-item"


def _is_root(parent_id: Optional[Reference]) -> bool:
    return parent_id is None or (type(parent_id) is int and parent_id == NULL_ADDRESS)


def _same(a: Any, b: Any) -> bool:
    return type(a) is type(b) and a == b


class MenuGraph:
    """The menu graph read out of a list of links.

    - ``items``: item names, instances of the marker ``(name: menu-item name)``
    - ``relations``: anonymous doublets ``(child parent)`` between items
    - ``children``: parent name -> relations below it
    - ``parents``: child name -> relations above it

    Any shape is accepted, including an item that is its own parent and cycles.
    """

    def __init__(self, links: Sequence[Link]):
        self.items: List[Reference] = [
            link["id"] for link in links
            if _same(link["source"], MENU_ITEM_TYPE) and _same(link["target"], link["id"])
        ]
        # 1 and "1" are different dict keys, so names never match addresses
        item_set = set(self.items)
        self.relations: List[Link] = [
            link for link in links
            if link["id"] not in item_set and link["source"] in item_set and link["target"] in item_set
        ]
        self.children: Dict[Reference, List[Link]] = {}
        self.parents: Dict[Reference, List[Link]] = {}
        for relation in self.relations:
            self.children.setdefault(relation["target"], []).append(relation)
            self.parents.setdefault(relation["source"], []).append(relation)


def read_menu_graph(links: Sequence[Link]) -> MenuGraph:
    """Read the menu graph out of a list of links."""
    return MenuGraph(links)


class MenuStorageService:
    """MenuStorageService - Store menu configurations using link-cli

    Architecture:
    - Link-cli stores the items and the relations between them
    - File system stores the actual menu item data (JSON files)

    Link schema (names, not numbers):
    - ``(menu-item: type menu-item)`` is the type marker, loaded from types.lino
    - ``(menu-item-3f2a9c1b7d4e: menu-item menu-item-3f2a9c1b7d4e)`` is an
      item; the name is derived from the item content
    - ``(child parent)`` places an item under a parent; items without a
      parent are root items

    Menus are graphs: an item may have several parents, be its own parent, or
    be part of a cycle. Traversals use a worklist and a visited set, so they
    always terminate.
    """

    def __init__(
        self,
        link_db: Optional[LinkDBService] = None,
        *,
        db_path: Optional[Union[str, Path]] = None,
        types_path: Optional[Union[str, Path]] = None,
        data_dir: Optional[Union[str, Path]] = None,
    ):
        """
        Args:
            link_db: Link database to use
            db_path: Database file when link_db is not given
            types_path: .lino file with the type markers
            data_dir: Directory for the item JSON files
        """
        self.link_db = link_db or LinkDBService(db_path, types_path=types_path)
        self.link_db.require_types([MENU_ITEM_TYPE])
        self.data_dir = Path(data_dir) if data_dir is not None else DATA_DIR
        self._ensure_data_directory()

    def _ensure_data_directory(self) -> None:
        """Ensure data directory exists"""
        self.data_dir.mkdir(parents=True, exist_ok=True)

    def generate_item_id(self, item: Dict[str, Any]) -> str:
        """Generate a stable name from menu item content, e.g. ``menu-item-3f2a9c1b7d4e``.

        The JavaScript client derives the same name for the same item.
        """
        return content_name(MENU_ITEM_TYPE, item)

    def _data_file(self, item_id: Reference) -> Path:
        # Encoded like encodeURIComponent: generated names stay as they are and
        # a name taken from a request cannot escape the data directory.
        return self.data_dir / f"{quote(str(item_id), safe='-_.!~*()' + chr(39))}.json"

    def save_item_data(self, item_id: Reference, item: Dict[str, Any]) -> None:
        """Save menu item data to file"""
        self._ensure_data_directory()
        with open(self._data_file(item_id), "w", encoding="utf-8") as file:
            json.dump(item, file, indent=2, ensure_ascii=False)

    def load_item_data(self, item_id: Reference) -> Optional[Dict[str, Any]]:
        """Load menu item data from file; None if there is none."""
        try:
            with open(self._data_file(item_id), "r", encoding="utf-8") as file:
                return json.load(file)
        except FileNotFoundError:
            return None

    def _store_links(self, item_ids: List[str], relations: List[Dict[str, Reference]]) -> None:
        """Write item instances and parent relations with one clink query."""
        self.link_db.ensure_types()
        links = self.link_db.read_all_links()
        known = set(read_menu_graph(links).items) | set(item_ids)
        for relation in relations:
            if relation["parent"] not in known:
                raise ValueError(f"Parent menu item {relation['parent']} does not exist")
        unique = list(dict.fromkeys(item_ids))
        # create_links refuses names that are used by other links
        self.link_db.create_links(
            [{"id": item_id, "source": MENU_ITEM_TYPE, "target": item_id} for item_id in unique]
            + [{"source": relation["child"], "target": relation["parent"]} for relation in relations],
            existing=links,
        )

    def store_menu_item(self, item: Dict[str, Any], parent_id: Optional[Reference] = None) -> str:
        """Store a menu item with its parent relationship.

        Args:
            item: Menu item (must have label, icon, to/items)
            parent_id: Parent item name; None or 0 for a root item

        Returns:
            Item name
        """
        item_id = self.generate_item_id(item)
        # Create the item and, below a parent, the relation (item_id parent_id);
        # the data file is written only once the links are accepted
        self._store_links(
            [item_id], [] if _is_root(parent_id) else [{"child": item_id, "parent": parent_id}]
        )
        self.save_item_data(item_id, item)
        logger.info("Menu item stored in link database: itemId=%s, parentId=%s", item_id, parent_id)
        return item_id

    def store_menu_structure(
        self, menu_items: List[Dict[str, Any]], parent_id: Optional[Reference] = None
    ) -> List[str]:
        """Store a complete menu structure.

        The input is walked with a worklist; an item dict that contains itself
        is stored once and linked again.

        Args:
            menu_items: Menu items list
            parent_id: Parent item name; None or 0 for root items

        Returns:
            Names of the top-level items
        """
        item_ids: List[str] = []
        item_data: List[Dict[str, Any]] = []
        relations: List[Dict[str, Reference]] = []
        top_level: List[str] = []
        seen: Dict[int, str] = {}
        parent = None if _is_root(parent_id) else parent_id
        stack = [(item, parent, True) for item in reversed(menu_items)]

        while stack:
            item, item_parent, top = stack.pop()
            item_id = seen.get(id(item))
            first_visit = item_id is None

            if first_visit:
                # Create a copy without nested items for the link
                item_without_children = {k: v for k, v in item.items() if k != "items"}
                item_id = self.generate_item_id(item_without_children)
                seen[id(item)] = item_id
                item_ids.append(item_id)
                item_data.append(item_without_children)

            if top:
                top_level.append(item_id)
            if item_parent is not None:
                relations.append({"child": item_id, "parent": item_parent})

            children = item.get("items")
            if first_visit and isinstance(children, list):
                for child in reversed(children):
                    stack.append((child, item_id, False))

        # Data files are written only once the links are accepted
        self._store_links(item_ids, relations)
        for item_id, data in zip(item_ids, item_data):
            self.save_item_data(item_id, data)
        return top_level

    def get_menu_structure(self, parent_id: Optional[Reference] = None) -> List[Dict[str, Any]]:
        """Retrieve menu structure by building from links.

        Items are expanded depth-first in link order. An item reached again (it
        has several parents or is part of a cycle) is listed as a reference
        with ``_ref: True`` and without ``items``. Without a parent, items that
        are only reachable through a cycle are listed at the top level as well.

        Args:
            parent_id: Parent item name; None or 0 for root items

        Returns:
            List of menu items
        """
        graph = read_menu_graph(self.link_db.read_all_links())
        result: List[Dict[str, Any]] = []
        visited = set()
        nodes: List[Dict[str, Any]] = []
        stack: List[tuple] = []

        def expand(entries: List[tuple], into: List[Dict[str, Any]]) -> None:
            for item_id, link_id in reversed(entries):
                stack.append((item_id, link_id, into))

        def drain() -> None:
            while stack:
                item_id, link_id, into = stack.pop()
                item_data = self.load_item_data(item_id)
                if item_data is None:
                    continue
                menu_item = {**item_data, "_linkId": link_id, "_itemId": item_id}
                into.append(menu_item)
                if item_id in visited:
                    menu_item["_ref"] = True
                    continue
                visited.add(item_id)
                children = graph.children.get(item_id, [])
                if children:
                    menu_item["items"] = []
                    nodes.append(menu_item)
                    expand([(link["source"], link["id"]) for link in children], menu_item["items"])

        if _is_root(parent_id):
            roots = [item_id for item_id in graph.items if item_id not in graph.parents]
            expand([(item_id, item_id) for item_id in roots], result)
            drain()
            # Items that only cycles lead to have no root above them
            for item_id in graph.items:
                if item_id not in visited:
                    expand([(item_id, item_id)], result)
                    drain()
        else:
            visited.add(parent_id)
            children = graph.children.get(parent_id, [])
            expand([(link["source"], link["id"]) for link in children], result)
            drain()

        # Children without data files are skipped, which can leave empty lists
        for node in nodes:
            if not node["items"]:
                del node["items"]

        return result

    def get_all_menu_items(self) -> List[Dict[str, Any]]:
        """Get all menu items (flat list).

        One entry per placement, so an item with two parents is listed twice.
        Root items have ``_parentId: None``.
        """
        graph = read_menu_graph(self.link_db.read_all_links())
        items: List[Dict[str, Any]] = []
        for item_id in graph.items:
            item_data = self.load_item_data(item_id)
            if item_data is None:
                continue
            placements = graph.parents.get(item_id, [])
            if not placements:
                items.append({**item_data, "_linkId": item_id, "_itemId": item_id, "_parentId": None})
            for link in placements:
                items.append({**item_data, "_linkId": link["id"], "_itemId": item_id,
                              "_parentId": link["target"]})
        return items

    def delete_menu_item(self, item_id: Reference) -> bool:
        """Delete a menu item and everything below it. Cycles are followed once.

        Only menu items are deleted: for any other name (such as a type marker,
        whose deletion would cascade to every instance) nothing is deleted and
        False is returned.
        """
        graph = read_menu_graph(self.link_db.read_all_links())
        if item_id not in graph.items:
            return False

        # Collect the item and its descendants with a worklist and a visited set
        to_delete: List[Reference] = []
        visited = {item_id}
        worklist = [item_id]
        while worklist:
            current = worklist.pop()
            to_delete.append(current)
            for link in graph.children.get(current, []):
                if link["source"] not in visited:
                    visited.add(link["source"])
                    worklist.append(link["source"])

        # Deleting an item also deletes the relations that refer to it (clink
        # removes links that refer to a deleted link); sweep any that are left.
        for current in to_delete:
            self.link_db.delete_link(current)
        deleted = set(to_delete)
        leftovers = [
            link for link in self.link_db.read_all_links()
            if link["source"] in deleted or link["target"] in deleted
        ]
        for link in leftovers:
            self.link_db.delete_link(link["id"])

        # Delete item data files
        for current in to_delete:
            try:
                self._data_file(current).unlink()
            except OSError as error:
                logger.warning("Failed to delete item data file: itemId=%s, error=%s", current, error)

        return True

    def clear_all_menus(self) -> bool:
        """Clear all menu data (the link database and the item files)."""
        self.link_db.clear_database()
        try:
            for file_path in self.data_dir.glob("*.json"):
                file_path.unlink()
        except OSError as error:
            logger.warning("Failed to clear menu data files: %s", error)
        return True

    def get_statistics(self) -> Dict[str, int]:
        """Get statistics about stored menu data."""
        all_links = self.link_db.read_all_links()
        graph = read_menu_graph(all_links)
        self._ensure_data_directory()
        json_files = list(self.data_dir.glob("*.json"))
        return {
            "totalLinks": len(all_links),
            "totalFiles": len(json_files),
            "rootItems": len([item_id for item_id in graph.items if item_id not in graph.parents]),
        }
