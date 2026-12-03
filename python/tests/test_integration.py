"""Integration of the storage services with a real clink (issue #28; mirrors js/tests/integration.test.js).

The services run with their own database files in a temporary data directory.
The database is then read with clink directly to check what is stored: the
type markers from types.lino, named instances and anonymous relations between
names, and no numeric type constants. A second service instance on the same
files sees the same data.
"""

import os

import pytest

from clink_support import stored_links
from links_client.services.auth_storage_service import AuthStorageService
from links_client.services.menu_storage_service import MENU_ITEM_TYPE, MenuStorageService
from links_client.types import load_types

pytestmark = pytest.mark.integration

MARKERS = load_types()


def pair(link):
    return (link["source"], link["target"])


def labels(items):
    return [
        [f"&{item['label']}" if item.get("_ref") else item["label"], labels(item["items"])]
        if "items" in item else (f"&{item['label']}" if item.get("_ref") else item["label"])
        for item in items
    ]


def test_stores_auth_data_as_named_instances_and_relations_between_names(temp_dir):
    auth = AuthStorageService(data_dir=temp_dir)
    db_path = temp_dir / "auth.links"
    assert auth.link_db.db_path == str(db_path)

    user = auth.create_user({"username": "alice_test", "email": "alice@test.com"})
    token = auth.create_token(user["userId"], {"apiKey": "test_api_key_12345", "permissions": ["read"]})
    password = auth.set_password(user["userId"], {"hash": "hash", "salt": "salt", "algorithm": "pbkdf2-sha512"})

    links = stored_links(db_path)
    # The markers come from types.lino, by name
    assert links[:len(MARKERS)] == MARKERS
    rest = links[len(MARKERS):]
    assert [link for link in rest if isinstance(link["id"], str)] == [
        {"id": user["userId"], "source": "user", "target": user["userId"]},
        {"id": token["tokenId"], "source": "token", "target": token["tokenId"]},
        {"id": password["passwordId"], "source": "password", "target": password["passwordId"]},
    ]
    # Ownership relations are anonymous links between names
    relations = [link for link in rest if isinstance(link["id"], int)]
    assert [pair(link) for link in relations] == [
        (token["tokenId"], user["userId"]), (password["passwordId"], user["userId"])]
    assert all(isinstance(link["source"], str) and isinstance(link["target"], str) for link in links)

    # Another instance on the same files sees the same data
    reopened = AuthStorageService(data_dir=temp_dir)
    assert reopened.get_user(user["userId"]) == user
    assert [item["tokenId"] for item in reopened.get_user_tokens(user["userId"])] == [token["tokenId"]]
    assert reopened.find_token_by_api_key("test_api_key_12345")["userId"] == user["userId"]
    assert reopened.get_user_password(user["userId"])["passwordId"] == password["passwordId"]
    stats = reopened.get_statistics()
    assert [stats["totalLinks"], stats["users"]["links"], stats["tokens"]["links"],
            stats["passwords"]["links"]] == [len(links), 1, 1, 1]

    reopened.delete_user(user["userId"])
    assert stored_links(db_path) == MARKERS


def test_stores_a_menu_with_a_cycle_as_a_graph_and_reads_it_back_after_reopening(temp_dir, deadline):
    options = {"db_path": temp_dir / "menu.links", "data_dir": temp_dir / "menu-items"}
    menu = MenuStorageService(**options)
    [main] = menu.store_menu_structure([
        {"label": "Main", "items": [{"label": "Tasks", "to": "/dash"}, {"label": "Agents", "to": "/spaces"}]}
    ])
    tasks = menu.generate_item_id({"label": "Tasks", "to": "/dash"})
    # Tasks also leads back to Main: the same content is the same item
    assert menu.store_menu_item({"label": "Main"}, tasks) == main

    links = stored_links(options["db_path"])
    assert links[:len(MARKERS)] == MARKERS
    items = [link for link in links if link["source"] == MENU_ITEM_TYPE and link["id"] == link["target"]]
    assert len(items) == 3
    assert any(pair(link) == (tasks, main) for link in links)
    assert any(pair(link) == (main, tasks) for link in links)

    reopened = MenuStorageService(**options)
    # Every item has a parent now, so the items are listed from the first one in the cycle
    assert labels(reopened.get_menu_structure()) == [["Main", [["Tasks", ["&Main"]], "Agents"]]]
    assert reopened.get_statistics()["rootItems"] == 0

    # A type marker is not a menu item: deleting it would cascade to every item
    assert reopened.delete_menu_item(MENU_ITEM_TYPE) is False
    assert stored_links(options["db_path"]) == links

    # Deleting Main follows the cycle once and removes everything below it
    assert reopened.delete_menu_item(main) is True
    assert stored_links(options["db_path"]) == MARKERS
    assert os.listdir(options["data_dir"]) == []
