"""clink behaviour behind LinkDBService's guards (issue #28; mirrors js/tests/direct-linkdb.test.js).

Each test runs the raw query with clink first, to show what clink does with
it, and then the LinkDBService call that guards against it on a database with
the same links. If a clink release changes one of these behaviours, the raw
half fails and points at the guard to revisit.
"""

import pytest

from clink_support import run_clink, stored_links
from links_client.references import parse_changes
from links_client.services.link_db_service import LinkDBService

pytestmark = pytest.mark.integration

AUTO = "--auto-create-missing-references"
MENU = "(type: type type) (menu-item: type menu-item) (home: menu-item home)"


class Databases:
    """Two databases with the same seed: one for raw clink, one for the client."""

    def __init__(self, directory, seed=None):
        self.raw_path = directory / "raw.links"
        client_path = directory / "client.links"
        if seed:
            run_clink(self.raw_path, f"() ({seed})", AUTO)
            run_clink(client_path, f"() ({seed})", AUTO)
        self.db = LinkDBService(client_path)

    def raw(self, query, *flags):
        return run_clink(self.raw_path, query, *flags)

    def raw_links(self):
        return stored_links(self.raw_path)


def test_treats_0_as_null_it_matches_nothing_and_cannot_be_stored(temp_dir):
    dbs = Databases(temp_dir, MENU)
    assert dbs.raw("(((0: $s $t)) ((0: $s $t)))", "--changes") == ""
    with pytest.raises(RuntimeError, match="unsupported link address 0"):
        dbs.raw("() ((home 0))", "--changes", AUTO)

    assert dbs.db.read_link(0) is None
    with pytest.raises(TypeError, match="target 0 is NULL"):
        dbs.db.create_link("home", 0)
    assert len(dbs.db.read_all_links()) == 3


def test_matches_every_link_for_a_name_that_does_not_exist_in_the_index_position(temp_dir):
    dbs = Databases(temp_dir, MENU)
    matches = parse_changes(dbs.raw("(((missing: $s $t)) ((missing: $s $t)))", "--changes"))
    assert [change["after"]["id"] for change in matches] == ["type", "menu-item", "home"]

    assert dbs.db.read_link("missing") is None
    assert dbs.db.delete_link("missing") is False
    assert dbs.db.update_link("missing", "home", "home") is None
    assert [link["id"] for link in dbs.db.read_all_links()] == ["type", "menu-item", "home"]


def test_turns_addresses_that_do_not_exist_into_points_or_into_the_new_address(temp_dir):
    dbs = Databases(temp_dir)
    assert [change["after"] for change in parse_changes(dbs.raw("() ((5 6))", "--changes", AUTO))] == [
        {"id": 1, "source": 5, "target": 6},
        {"id": 5, "source": 5, "target": 5},
        {"id": 6, "source": 6, "target": 6},
    ]
    with pytest.raises(RuntimeError, match="non-existent link '7'"):
        dbs.raw("() ((7 8))", "--changes")
    assert len(dbs.raw_links()) == 3

    with pytest.raises(ValueError, match="Address 5 does not exist"):
        dbs.db.create_link(5, 6)
    with pytest.raises(ValueError, match="Address 9 does not exist"):
        dbs.db.create_named_link("x", "menu", 9)
    assert dbs.db.read_all_links() == []


def test_renames_the_point_it_creates_for_a_missing_reference_of_n_r_r(temp_dir):
    dbs = Databases(temp_dir)
    dbs.raw("() ((b: a a))", "--changes", AUTO)
    assert dbs.raw_links() == [{"id": "b", "source": "b", "target": "b"}]

    with pytest.raises(ValueError, match="a is not stored yet"):
        dbs.db.create_named_link("b", "a", "a")
    assert dbs.db.read_all_links() == []
    # Once a is stored (and is not the point that owns (a a)), (b: a a) is stored as written
    dbs.db.create_links([{"id": "x", "source": "x", "target": "x"}, {"id": "a", "source": "x", "target": "a"}])
    assert dbs.db.create_named_link("b", "a", "a") == {"id": "b", "source": "a", "target": "a"}


def test_renames_the_link_that_owns_a_pair_when_a_new_name_is_given_to_it(temp_dir):
    dbs = Databases(temp_dir, "(x: x x) (y: y y) (a: x y)")
    dbs.raw("() ((b: x y))", "--changes", AUTO)
    assert [link["id"] for link in dbs.raw_links()] == ["x", "y", "b"]

    with pytest.raises(ValueError, match=r"the pair already belongs to \(a: x y\)"):
        dbs.db.create_named_link("b", "x", "y")
    assert [link["id"] for link in dbs.db.read_all_links()] == ["x", "y", "a"]


def test_stores_self_loops_and_two_cycles_and_deletes_a_cycle_from_one_end(temp_dir, deadline):
    dbs = Databases(temp_dir, "(loop: loop loop) (a: b a) (b: a b)")
    assert dbs.raw_links() == [
        {"id": "loop", "source": "loop", "target": "loop"},
        {"id": "a", "source": "b", "target": "a"},
        {"id": "b", "source": "a", "target": "b"},
    ]

    assert dbs.db.delete_link("a") is True
    assert dbs.db.read_all_links() == [{"id": "loop", "source": "loop", "target": "loop"}]
    assert dbs.db.delete_link("loop") is True
    assert dbs.db.read_all_links() == []
