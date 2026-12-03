"""MenuStorageService tests (issue #28; mirrors js/tests/menu-storage.test.js).

Menus are graphs of named items: items are instances ``(name: menu-item name)``
and ``(child parent)`` places an item under another one. An item may be its
own parent, have several parents or be part of a cycle, and every traversal
must still terminate.

The shared scenarios run against the in-memory clink emulator and against a
real clink 5.x in a temporary database (``-m integration``); those marked
EMULATOR_ONLY run on the emulator only, see tests/clink_support.py.
"""

import os

import pytest

from clink_support import EMULATOR_ONLY
from fake_clink import MemoryLinkDB
from links_client.services.menu_storage_service import (
    MENU_ITEM_TYPE,
    MenuStorageService,
    read_menu_graph,
)

SAMPLE_MENU = [
    {
        "label": "Главное",
        "icon": "pi pi-home",
        "items": [
            {"label": "Задачи", "icon": "pi pi-fw pi-home", "to": "/dash"},
            {"label": "Агенты", "icon": "pi pi-fw pi-th-large", "to": "/spaces"},
        ],
    },
    {
        "label": "Управление",
        "icon": "pi pi-briefcase",
        "items": [
            {"label": "Редактор", "icon": "pi pi-pencil", "to": "/editor"},
            {"label": "Таблицы", "icon": "pi pi-fw pi-table", "to": "/A2025/tables"},
        ],
    },
]


def outline(items):
    """Labels of a menu structure, children nested; references are marked with ``&``."""
    result = []
    for item in items:
        label = f"&{item['label']}" if item.get("_ref") else item["label"]
        result.append([label, outline(item["items"])] if "items" in item else label)
    return result


def by_id(links):
    return sorted(links, key=lambda link: str(link["id"]))


@pytest.fixture
def data_dir(temp_dir):
    return temp_dir / "menu-items"


@pytest.fixture
def menu(link_db, data_dir):
    return MenuStorageService(link_db, data_dir=data_dir)


@pytest.fixture
def memory_menu(data_dir):
    return MenuStorageService(MemoryLinkDB(), data_dir=data_dir)


class TestSharedScenarios:
    @EMULATOR_ONLY
    def test_stores_a_menu_structure_under_content_names_and_reads_it_back(self, menu, link_db, data_dir):
        roots = menu.store_menu_structure(SAMPLE_MENU, 0)
        assert len(roots) == 2
        for root in roots:
            assert root.startswith("menu-item-") and len(root) == len("menu-item-") + 12
        assert roots[0] == menu.generate_item_id({"label": "Главное", "icon": "pi pi-home"})
        # The same name as the JavaScript client gives it (sha256 of the JSON, 12 hex digits)
        assert roots[0] == "menu-item-fe303b519537"

        structure = menu.get_menu_structure()
        assert outline(structure) == [
            ["Главное", ["Задачи", "Агенты"]],
            ["Управление", ["Редактор", "Таблицы"]],
        ]
        assert menu.get_menu_structure(0) == structure
        assert structure[0]["_itemId"] == roots[0]
        assert structure[0]["_linkId"] == roots[0]
        # A child's link is the anonymous relation (child parent)
        child = structure[0]["items"][0]
        assert type(child["_linkId"]) is int
        assert link_db.read_link(child["_linkId"]) == {
            "id": child["_linkId"], "source": child["_itemId"], "target": roots[0]}
        assert link_db.read_link(roots[0]) == {"id": roots[0], "source": MENU_ITEM_TYPE, "target": roots[0]}

        assert outline(menu.get_menu_structure(roots[1])) == ["Редактор", "Таблицы"]

        flat = menu.get_all_menu_items()
        assert len(flat) == 6
        assert sorted(item["_itemId"] for item in flat if item["_parentId"] is None) == sorted(roots)

        links = link_db.read_all_links()
        assert menu.get_statistics() == {"totalLinks": len(links), "totalFiles": 6, "rootItems": 2}
        assert len(os.listdir(data_dir)) == 6
        # Storing the same menu again changes nothing
        assert menu.store_menu_structure(SAMPLE_MENU) == roots
        assert len(link_db.read_all_links()) == len(links)

    @EMULATOR_ONLY
    def test_adds_and_deletes_items_and_refuses_parents_that_do_not_exist(self, menu, link_db):
        [root] = menu.store_menu_structure([SAMPLE_MENU[0]])
        extra = menu.store_menu_item({"label": "Новый пункт", "icon": "pi pi-star", "to": "/new-item"}, root)
        top = menu.store_menu_item({"label": "Top", "to": "/top"})
        assert outline(menu.get_menu_structure()) == [
            ["Главное", ["Задачи", "Агенты", "Новый пункт"]],
            "Top",
        ]
        with pytest.raises(ValueError, match="Parent menu item missing does not exist"):
            menu.store_menu_item({"label": "Lost"}, "missing")
        with pytest.raises(ValueError, match="does not exist"):
            menu.store_menu_structure([{"label": "Lost", "items": [{"label": "Leaf"}]}], "missing")
        # Refused items leave no data files behind
        assert menu.load_item_data(menu.generate_item_id({"label": "Lost"})) is None
        assert menu.load_item_data(menu.generate_item_id({"label": "Leaf"})) is None

        assert menu.delete_menu_item(extra) is True
        assert menu.delete_menu_item(top) is True
        assert outline(menu.get_menu_structure()) == [["Главное", ["Задачи", "Агенты"]]]
        assert link_db.read_link(extra) is None
        assert menu.load_item_data(extra) is None

        # Deleting an item deletes everything below it
        menu.delete_menu_item(root)
        assert menu.get_menu_structure() == []
        assert read_menu_graph(link_db.read_all_links()).items == []
        assert menu.get_statistics()["totalFiles"] == 0

    def test_terminates_on_an_item_that_is_its_own_parent(self, menu, link_db, deadline):
        item = {"label": "Loop", "to": "/loop"}
        loop = menu.generate_item_id(item)
        assert menu.store_menu_item(item, loop) == loop
        [relation] = link_db.find_links(source=loop, target=loop)
        assert type(relation["id"]) is int

        # Reachable only through its own cycle, so it is listed at the top
        assert outline(menu.get_menu_structure()) == [["Loop", ["&Loop"]]]
        assert outline(menu.get_menu_structure(loop)) == ["&Loop"]
        assert [entry["_parentId"] for entry in menu.get_all_menu_items()] == [loop]
        assert menu.get_statistics()["rootItems"] == 0

        # Only menu items are deleted: a type marker is not one, and deleting it
        # would cascade to every instance
        before = by_id(link_db.read_all_links())
        for other in ["menu-item", "type", "missing"]:
            assert menu.delete_menu_item(other) is False, other
        assert by_id(link_db.read_all_links()) == before
        assert menu.load_item_data(loop) == item

        assert menu.delete_menu_item(loop) is True
        graph = read_menu_graph(link_db.read_all_links())
        assert (graph.items, graph.relations, graph.children, graph.parents) == ([], [], {}, {})

    def test_terminates_on_a_two_cycle_and_deletes_it_from_either_end(self, menu, link_db, deadline):
        a = menu.store_menu_item({"label": "A"})
        b = menu.store_menu_item({"label": "B"}, a)
        menu.store_menu_item({"label": "A"}, b)
        c = menu.store_menu_item({"label": "C"}, b)

        assert outline(menu.get_menu_structure()) == [["A", [["B", ["&A", "C"]]]]]
        assert outline(menu.get_menu_structure(b)) == [["A", ["&B"]], "C"]
        assert len(menu.get_all_menu_items()) == 3

        menu.delete_menu_item(b)
        assert read_menu_graph(link_db.read_all_links()).items == []
        for name in [a, b, c]:
            assert menu.load_item_data(name) is None


class TestEmulatedOnly:
    def test_lists_an_item_with_two_parents_once_expanded_and_once_as_a_reference(self, memory_menu, deadline):
        menu = memory_menu
        a = menu.store_menu_item({"label": "A"})
        b = menu.store_menu_item({"label": "B"})
        shared = menu.store_menu_item({"label": "Shared"}, a)
        assert menu.store_menu_item({"label": "Shared"}, b) == shared
        leaf = menu.store_menu_item({"label": "Leaf"}, shared)

        assert outline(menu.get_menu_structure()) == [
            ["A", [["Shared", ["Leaf"]]]],
            ["B", ["&Shared"]],
        ]
        assert outline(menu.get_menu_structure(b)) == [["Shared", ["Leaf"]]]
        placements = sorted(entry["_parentId"] for entry in menu.get_all_menu_items()
                            if entry["_itemId"] == shared)
        assert placements == sorted([a, b])
        assert len(menu.get_all_menu_items()) == 5
        assert menu.get_statistics()["rootItems"] == 2

        # Deleting a parent deletes everything below it, the shared item included
        assert menu.delete_menu_item(a) is True
        assert outline(menu.get_menu_structure()) == ["B"]
        for name in [a, shared, leaf]:
            assert menu.load_item_data(name) is None
        assert menu.load_item_data(b) == {"label": "B"}

    def test_deletes_a_long_cycle_reached_from_a_root(self, memory_menu, deadline):
        menu = memory_menu
        root = menu.store_menu_item({"label": "root"})
        names = [menu.store_menu_item({"label": "n0"}, root)]
        for index in range(1, 50):
            names.append(menu.store_menu_item({"label": f"n{index}"}, names[-1]))
        # Close the cycle n49 -> n0
        menu.store_menu_item({"label": "n0"}, names[-1])
        assert len(menu.get_all_menu_items()) == 52
        structure = menu.get_menu_structure()
        depth, node = 0, structure[0]
        while "items" in node:
            node, depth = node["items"][0], depth + 1
        assert node.get("_ref") is True and node["label"] == "n0"
        assert depth == 51
        assert menu.delete_menu_item(root) is True
        assert menu.get_menu_structure() == []

    def test_stores_an_item_dict_that_contains_itself_once_and_links_it_again(self, memory_menu, deadline):
        menu = memory_menu
        item = {"label": "Self", "items": []}
        item["items"].extend([item, {"label": "Leaf"}])
        [self_id] = menu.store_menu_structure([item])
        assert outline(menu.get_menu_structure()) == [["Self", ["&Self", "Leaf"]]]
        assert menu.load_item_data(self_id)["label"] == "Self"

    def test_stores_dicts_that_contain_each_other(self, memory_menu, deadline):
        menu = memory_menu
        first = {"label": "First", "items": []}
        second = {"label": "Second", "items": [first]}
        first["items"].append(second)
        [first_id] = menu.store_menu_structure([first])
        assert outline(menu.get_menu_structure()) == [["First", [["Second", ["&First"]]]]]
        assert menu.delete_menu_item(first_id) is True
        assert menu.get_all_menu_items() == []

    def test_keeps_a_group_item_whose_only_data_is_its_children(self, memory_menu):
        # The group is stored with the data {}, which is still an item
        memory_menu.store_menu_structure([{"items": [{"label": "Child"}]}])
        structure = memory_menu.get_menu_structure()
        assert len(structure) == 1
        assert outline(structure[0]["items"]) == ["Child"]
        assert len(memory_menu.get_all_menu_items()) == 2

    def test_keeps_data_files_of_names_from_requests_inside_the_data_directory(self, memory_menu, data_dir):
        memory_menu.save_item_data("../escape", {"label": "x"})
        assert os.listdir(data_dir) == ["..%2Fescape.json"]
        assert memory_menu.load_item_data("../escape") == {"label": "x"}
        assert not (data_dir.parent / "escape.json").exists()

    def test_clears_links_type_markers_and_data_files(self, memory_menu, data_dir):
        memory_menu.store_menu_structure(SAMPLE_MENU)
        assert memory_menu.clear_all_menus() is True
        assert memory_menu.link_db.read_all_links() == []
        assert os.listdir(data_dir) == []

    def test_refuses_a_types_file_without_the_menu_item_marker(self, temp_dir):
        types_path = temp_dir / "types.lino"
        types_path.write_text("type: type type\n", encoding="utf-8")
        with pytest.raises(ValueError, match="menu-item"):
            MenuStorageService(MemoryLinkDB(types_path=types_path), data_dir=temp_dir / "menu")
