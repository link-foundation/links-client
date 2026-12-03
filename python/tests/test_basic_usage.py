"""Basic clink usage the client is built on (issue #28; mirrors js/tests/basic-usage.test.js).

Queries are name-first and clink's output is read with the links-notation
parser instead of a ``\\d+`` regex. The first tests parse output recorded from
clink 5.6.0 and always run; the last one runs the same queries against a real
clink in a temporary database (``-m integration``).
"""

import pytest

from clink_support import READ_ALL, run_clink, stored_links
from links_client.references import parse_changes, parse_links
from links_client.services.link_db_service import database_files

#: Output of clink 5.6.0 for the queries in the integration test, recorded in a fresh database.
RECORDED = {
    "create": "() ((type: type type))\n() ((menu-item: type menu-item))\n"
              "() ((item42: menu-item item42))\n() ((home: menu-item home))",
    "relation": "() ((5: item42 home))",
    "children": "((home: menu-item home)) ((home: menu-item home))\n((5: item42 home)) ((5: item42 home))",
    "all": "(type: type type)\n(menu-item: type menu-item)\n(item42: menu-item item42)\n"
           "(home: menu-item home)\n(5: item42 home)\n(6: home home)",
    "update": "((5: item42 home)) ((5: home item42))",
    # Deleted links are printed by address: their names are gone by then
    "delete": "((3: menu-item 3)) ()\n((5: home 3)) ()",
}


class TestClinkOutput:
    def test_reads_named_and_anonymous_links_with_the_links_notation_parser(self):
        assert [change["after"] for change in parse_changes(RECORDED["create"])] == [
            {"id": "type", "source": "type", "target": "type"},
            {"id": "menu-item", "source": "type", "target": "menu-item"},
            {"id": "item42", "source": "menu-item", "target": "item42"},
            {"id": "home", "source": "menu-item", "target": "home"},
        ]
        assert parse_changes(RECORDED["relation"]) == [
            {"before": None, "after": {"id": 5, "source": "item42", "target": "home"}}
        ]
        links = parse_links(RECORDED["all"])
        assert [link["id"] for link in links] == ["type", "menu-item", "item42", "home", 5, 6]
        assert links[5] == {"id": 6, "source": "home", "target": "home"}

    def test_reads_matches_updates_and_deletions_as_change_records(self):
        assert [change["after"]["id"] for change in parse_changes(RECORDED["children"])] == ["home", 5]
        assert parse_changes(RECORDED["update"]) == [{
            "before": {"id": 5, "source": "item42", "target": "home"},
            "after": {"id": 5, "source": "home", "target": "item42"},
        }]
        assert parse_changes(RECORDED["delete"]) == [
            {"before": {"id": 3, "source": "menu-item", "target": 3}, "after": None},
            {"before": {"id": 5, "source": "home", "target": 3}, "after": None},
        ]


@pytest.mark.integration
def test_creates_reads_updates_and_deletes_links_by_name_on_clink(temp_dir):
    db_path = temp_dir / "basic.links"
    # Names with digits survive (clink 2.2.2 rewrote them)
    created = run_clink(
        db_path,
        "() ((type: type type) (menu-item: type menu-item) (item42: menu-item item42) (home: menu-item home))",
        "--changes",
    )
    assert "," not in created
    assert [change["after"]["id"] for change in parse_changes(created)] == ["type", "menu-item", "item42", "home"]
    # Names are kept next to the links file, in basic.names.links
    _, _, names_file = database_files(db_path)
    assert names_file == str(temp_dir / "basic.names.links")
    assert (temp_dir / "basic.links").exists() and (temp_dir / "basic.names.links").exists()

    # An anonymous relation gets the next address
    [relation] = parse_changes(run_clink(db_path, "() ((item42 home))", "--changes"))
    assert type(relation["after"]["id"]) is int
    assert [relation["after"]["source"], relation["after"]["target"]] == ["item42", "home"]
    address = relation["after"]["id"]

    # A restriction by target finds the links that point at home
    children = parse_changes(run_clink(db_path, "((($i: $s home)) (($i: $s home)))", "--changes"))
    assert [change["after"]["id"] for change in children] == ["home", address]

    # A self-loop is legal data
    [loop] = parse_changes(run_clink(db_path, "() ((home home))", "--changes"))
    assert [loop["after"]["source"], loop["after"]["target"]] == ["home", "home"]

    [update] = parse_changes(
        run_clink(db_path, f"((({address}: item42 home)) (({address}: home item42)))", "--changes"))
    assert update["after"] == {"id": address, "source": "home", "target": "item42"}

    # Deleting a link deletes the links that refer to it
    run_clink(db_path, "(((item42: $s $t)) ())", "--changes")
    assert parse_links(run_clink(db_path, READ_ALL, "--after")) == [
        {"id": "type", "source": "type", "target": "type"},
        {"id": "menu-item", "source": "type", "target": "menu-item"},
        {"id": "home", "source": "menu-item", "target": "home"},
        {"id": loop["after"]["id"], "source": "home", "target": "home"},
    ]
    run_clink(db_path, "(((home: $s $t)) ())", "--changes")
    assert [link["id"] for link in stored_links(db_path)] == ["type", "menu-item"]
