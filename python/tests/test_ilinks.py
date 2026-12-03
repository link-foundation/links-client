"""ILinks tests (issue #28; mirrors js/tests/ilinks.test.js).

The Platform.Data-style flat API over name-first links: ``NULL`` is address 0
("no link") and ``ANY`` is a clink variable.
"""

import pytest

from fake_clink import MemoryLinkDB
from links_client.api.ilinks import ILinks, LinkConstants, is_variable
from links_client.services.link_db_service import READ_ALL_QUERY

ANY = LinkConstants.ANY
NULL = LinkConstants.NULL
BREAK = LinkConstants.BREAK
CONTINUE = LinkConstants.CONTINUE


@pytest.fixture
def links():
    return ILinks(link_db=MemoryLinkDB())


class TestConstants:
    def test_continue_break_null_as_address_zero_and_any_as_a_variable(self, links):
        constants = links.get_constants()
        assert constants is LinkConstants
        assert constants.CONTINUE != constants.BREAK
        assert constants.NULL.value == 0
        assert constants.ANY.value == "$any"
        assert is_variable(constants.ANY.value)
        assert is_variable("$s")
        assert not is_variable("any")
        assert not is_variable(0)
        assert not is_variable(None)


class TestEmulated:
    def test_creates_anonymous_links_and_returns_their_addresses(self, links):
        first = links.create(["home", "settings"])
        assert type(first) is int
        assert links.create([ANY, "home", "settings"]) == first, "doublets are unique"
        assert links.create([ANY.value, "home", "settings"]) == first
        assert links.create([NULL, "home", "settings"]) == first
        assert links.create([None, "home", "settings"]) == first
        assert links.create(["home", "about"]) != first

    def test_creates_named_links_and_returns_their_names(self, links):
        assert links.create(["home", "menu-item", "home"]) == "home"
        assert links.create(["home", "menu-item", "home"]) == "home"
        assert links.count(["home"]) == 1
        # A name made of digits stays a name
        assert links.create(["7", "menu-item", "7"]) == "7"
        assert links.count(["7"]) == 1
        assert links.count([7]) == 0

    def test_refuses_an_address_as_the_id_and_address_zero_as_a_reference(self, links):
        with pytest.raises(TypeError, match="use a name instead of address 7"):
            links.create([7, "a", "b"])
        with pytest.raises(TypeError, match="NULL"):
            links.create(["a", NULL])
        with pytest.raises(ValueError, match=r"Substitution must contain at least \[source, target\]"):
            links.create(["a"])
        with pytest.raises(ValueError, match="Substitution must contain at least"):
            links.create(None)

    def test_calls_the_create_handler_with_the_new_link(self, links):
        changes = []
        assert links.create(["home", "menu-item", "home"], changes.append) == "home"
        assert changes == [{"before": None, "after": {"id": "home", "source": "menu-item", "target": "home"}}]

    def test_counts_with_names_addresses_and_variables_and_null_matches_nothing(self, links):
        links.create(["home", "menu-item", "home"])
        links.create(["about", "menu-item", "about"])
        relation = links.create(["about", "home"])
        # home, about, the point menu-item and the relation
        assert links.count() == 4
        assert links.count(None) == 4
        assert links.count([ANY]) == 4
        # menu-item was missing, so it was created as the point (menu-item: menu-item menu-item)
        assert links.count(["menu-item", ANY]) == 3
        assert links.count([ANY, "menu-item", ANY]) == 3
        assert links.count([ANY, "menu-item", "home"]) == 1
        assert links.count(["about", "home"]) == 1
        assert links.count([relation]) == 1
        assert links.count(["missing"]) == 0
        assert links.count([NULL]) == 0
        assert links.count([NULL.value]) == 0
        assert links.count([NULL, ANY]) == 0
        assert links.count([ANY, NULL, ANY]) == 0
        # Variables with other names match too
        assert links.count(["$s", "$s"]) == 4
        with pytest.raises(TypeError, match="Restriction elements must be names, addresses or variables"):
            links.count([{}])

    def test_reads_everything_with_the_universal_query(self, links):
        links.create(["home", "settings"])
        sent = len(links.db.clink.queries)
        links.count([ANY])
        assert [entry["query"] for entry in links.db.clink.queries[sent:]] == [
            "((($i: $s $t)) (($i: $s $t)))"
        ]
        assert READ_ALL_QUERY == "((($i: $s $t)) (($i: $s $t)))"

    def test_iterates_matching_links_and_stops_on_break(self, links):
        for name in ["a", "b", "c"]:
            links.create([name, "item", name])
        seen = []
        assert links.each(["item", ANY], lambda link: seen.append(link["id"])) == CONTINUE
        # a, b, c and the point (item: item item)
        assert sorted(seen) == ["a", "b", "c", "item"]
        first = []

        def stop(link):
            first.append(link["id"])
            return BREAK

        assert links.each(["item", ANY], stop) == BREAK
        assert len(first) == 1
        assert links.each(["item", ANY]) == CONTINUE

    def test_updates_the_first_matching_link_and_reports_the_change(self, links):
        link_id = links.create(["p", "q"])
        changes = []
        assert links.update([link_id], ["p", "r"], changes.append) == link_id
        assert changes == [{
            "before": {"id": link_id, "source": "p", "target": "q"},
            "after": {"id": link_id, "source": "p", "target": "r"},
        }]
        assert links.update(["p", "r"], [ANY, "p", "s"]) == link_id
        assert links.update([link_id], [link_id, "p", "t"]) == link_id
        assert links.count([link_id, "p", "t"]) == 1

    def test_reports_the_surviving_link_when_an_update_merges_two_links(self, links):
        kept = links.create(["x", "y"])
        merged = links.create(["x", "z"])
        assert links.update([merged], ["x", "y"]) == kept
        assert links.count([merged]) == 0

    def test_refuses_updates_without_a_restriction_a_match_or_a_valid_substitution(self, links):
        link_id = links.create(["a", "b"])
        with pytest.raises(ValueError, match="Restriction required for update"):
            links.update(None, ["a", "c"])
        with pytest.raises(ValueError, match="Restriction required for update"):
            links.update([], ["a", "c"])
        with pytest.raises(ValueError, match="Substitution must contain at least"):
            links.update([link_id], ["a"])
        with pytest.raises(ValueError, match="No links found matching restriction"):
            links.update(["missing"], ["a", "c"])
        with pytest.raises(ValueError, match="Cannot rename"):
            links.update([link_id], ["renamed", "a", "c"])
        with pytest.raises(ValueError, match="m does not exist, so clink would create the point"):
            links.update([link_id], ["m", "m"])
        assert links.count([link_id, "a", "b"]) == 1

    def test_deletes_the_first_matching_link_and_the_links_that_refer_to_it(self, links):
        links.create(["home", "menu-item", "home"])
        relation = links.create(["settings", "home"])
        changes = []
        assert links.delete(["home"], changes.append) == "home"
        assert changes == [{"before": {"id": "home", "source": "menu-item", "target": "home"}, "after": None}]
        assert links.count([relation]) == 0
        assert links.count(["settings"]) == 1

    def test_refuses_deletes_without_a_restriction_or_a_match(self, links):
        links.create(["a", "b"])
        with pytest.raises(ValueError, match="Restriction required for delete"):
            links.delete(None)
        with pytest.raises(ValueError, match="No links found matching restriction"):
            links.delete(["missing"])
        with pytest.raises(ValueError, match="No links found matching restriction"):
            links.delete([NULL])
        assert links.count() == 3

    def test_deletes_self_loops_and_two_cycles(self, links, deadline):
        links.db.create_links([
            {"id": "a", "source": "b", "target": "x"},
            {"id": "b", "source": "a", "target": "x"},
            {"id": "loop", "source": "loop", "target": "x"},
        ])
        assert links.count(["loop", "loop", ANY]) == 1
        assert links.delete(["loop", "loop", ANY]) == "loop"
        assert links.delete(["b", ANY]) == "a"
        assert [link["id"] for link in links.db.read_all_links()] == ["x"]


@pytest.mark.integration
def test_creates_counts_updates_and_deletes_on_clink(temp_dir):
    links = ILinks(str(temp_dir / "ilinks.links"))
    assert links.create(["home", "menu-item", "home"]) == "home"
    relation = links.create(["settings", "home"])
    assert type(relation) is int
    assert links.count([ANY, "menu-item", "home"]) == 1
    assert links.count(["menu-item", "menu-item"]) == 1, "the auto-created point"
    assert links.count([NULL]) == 0
    assert links.update([relation], ["settings", "about"]) == relation
    assert links.count(["settings", "about"]) == 1
    assert links.delete(["home"]) == "home"
    assert links.count(["home"]) == 0
    # settings, about, menu-item and the updated relation (it no longer refers to home)
    assert links.count() == 4
