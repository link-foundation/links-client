"""RecursiveLinks tests (issue #28; mirrors js/tests/recursive-links.test.js).

Nested lists and dicts are stored as name-first links. Two-element lists are
doublets, longer lists are explicit sequences
``(S: sequence S) (S.1: S e1) (S.2: S.1 e2) ...``, and reads terminate on
self-referential and cyclic links.
"""

import pytest

from fake_clink import MemoryLinkDB
from links_client.api.ilinks import LinkConstants
from links_client.api.recursive_links import SEQUENCE_TYPE, RecursiveLinks, sequence_element_name
from links_client.services.link_db_service import content_name

ANY = LinkConstants.ANY


def memory_links():
    return RecursiveLinks(link_db=MemoryLinkDB())


@pytest.fixture
def recursive():
    return memory_links()


class TestNotation:
    def test_writes_nested_lists_with_ints_as_addresses_and_strings_as_names(self, recursive):
        assert recursive.to_links_notation([[1, 2], [3, 4]]) == "((1 2) (3 4))"
        assert recursive.to_links_notation([["home", "settings"]]) == "((home settings))"
        assert recursive.to_links_notation([[["a", "b"], "c"]]) == "(((a b) c))"
        # Names made of digits are quoted so they are not read back as addresses
        assert recursive.to_links_notation([["42", 42]]) == "(('42' 42))"
        assert recursive.to_links_notation([["a b", "it's"]]) == "((\'a b\' \"it\'s\"))"

    def test_writes_nested_dicts_as_named_links(self, recursive):
        assert recursive.to_links_notation({"1": [1, {"2": [5, 6]}, 3, 4]}) == "(('1': 1 ('2': 5 6) 3 4))"
        assert recursive.to_links_notation({"colors": ["red", "green"]}) == "((colors: red green))"

    def test_refuses_structures_that_contain_themselves(self, recursive, deadline):
        items = ["a"]
        items.append(items)
        with pytest.raises(TypeError, match="contains itself"):
            recursive.to_links_notation([items])
        mapping = {"a": ["x"]}
        mapping["a"].append(mapping)
        with pytest.raises(TypeError, match="contains itself"):
            recursive.to_links_notation(mapping)
        # Two lists that contain each other
        first, second = ["x"], ["y"]
        first.append(second)
        second.append(first)
        with pytest.raises(TypeError, match="contains itself"):
            recursive.to_links_notation([first])

    def test_a_list_used_twice_is_not_a_cycle(self, recursive):
        shared = ["p", "q"]
        assert recursive.to_links_notation([[shared, shared]]) == "(((p q) (p q)))"

    def test_parses_links_notation_with_the_links_notation_parser(self, recursive):
        assert recursive.parse_links_notation("((1 2) (3 4))") == [[1, 2], [3, 4]]
        assert recursive.parse_links_notation("(5 6)") == [5, 6]
        assert recursive.parse_links_notation("(1 2 3)") == [1, 2, 3]
        assert recursive.parse_links_notation("(home settings)") == ["home", "settings"]
        assert recursive.parse_links_notation("('42' 42)") == ["42", 42]
        assert recursive.parse_links_notation("(a: b c)") == [{"a": ["b", "c"]}]
        assert recursive.parse_links_notation("(x (a: b c) y)") == ["x", {"a": ["b", "c"]}, "y"]

    def test_round_trips_nested_lists_and_dicts(self, recursive):
        for original in [
            [[1, 2], [3, 4]],
            [["home", ["a", "b"]], ["42", 7]],
            [["red", "green", "blue"]],
        ]:
            assert recursive.parse_links_notation(recursive.to_links_notation(original)) == original
        notation = recursive.to_links_notation({"outer": ["x", {"inner": ["y", "z"]}, "w"]})
        assert notation == "((outer: x (inner: y z) w))"
        assert recursive.parse_links_notation(notation) == [{"outer": ["x", {"inner": ["y", "z"]}, "w"]}]


class TestEmulated:
    def test_shares_the_database_with_its_ilinks_instance(self, recursive):
        links = recursive.get_links()
        assert links.db is recursive.db
        before = links.count()
        recursive.create_from_nested_list([["a", "b"]])
        assert links.count() > before

    def test_stores_two_element_lists_as_doublets_and_returns_their_addresses(self, recursive):
        pair, nested = recursive.create_from_nested_list([["home", "settings"], [["a", "b"], "c"]])
        assert type(pair) is int
        assert type(nested) is int
        assert recursive.read_as_nested(pair) == ["home", "settings"]
        assert recursive.read_as_nested(nested) == [["a", "b"], "c"]
        # Addresses of stored links can be used as references
        [again] = recursive.create_from_nested_list([[pair, "c"]])
        assert recursive.read_as_nested(again) == [["home", "settings"], "c"]

    def test_refuses_addresses_that_do_not_exist_instead_of_creating_them(self, recursive):
        with pytest.raises(ValueError, match="Address 1 does not exist"):
            recursive.create_from_nested_list([[1, 2]])
        assert recursive.db.read_all_links() == []

    def test_stores_longer_lists_as_explicit_sequences(self, recursive):
        [colors] = recursive.create_from_nested_list([["red", "green", "blue"]])
        assert colors == content_name("seq", ["red", "green", "blue"])
        assert recursive.db.read_link(colors) == {"id": colors, "source": SEQUENCE_TYPE, "target": colors}
        assert recursive.db.read_link(sequence_element_name(colors, 1)) == {
            "id": f"{colors}.1", "source": colors, "target": "red"}
        assert recursive.db.read_link(sequence_element_name(colors, 2)) == {
            "id": f"{colors}.2", "source": f"{colors}.1", "target": "green"}
        assert recursive.db.read_link(sequence_element_name(colors, 3)) == {
            "id": f"{colors}.3", "source": f"{colors}.2", "target": "blue"}
        assert recursive.read_sequence(colors) == ["red", "green", "blue"]
        assert recursive.read_as_nested(colors) == ["red", "green", "blue"]
        # The same content gives the same sequence
        assert recursive.create_from_nested_list([["red", "green", "blue"]]) == [colors]
        # A one-element list is a sequence too when it is nested
        [single] = recursive.create_from_nested_list([[["only"], "x"]])
        assert recursive.read_as_nested(single) == [["only"], "x"]

    def test_writes_a_named_sequence_in_one_query(self, recursive):
        recursive.db.ensure_types()
        sent = len(recursive.db.clink.queries)
        assert recursive.create_sequence(["e1", "e2", "e3"], "S") == "S"
        writes = [entry["query"] for entry in recursive.db.clink.queries[sent:] if entry["query"].startswith("() ")]
        assert writes == ["() ((S: sequence S) (S.1: S e1) (S.2: S.1 e2) (S.3: S.2 e3))"]
        assert sequence_element_name("S", 2) == "S.2"

    def test_stores_named_doublets_and_sequences_from_nested_dicts(self, recursive):
        names = recursive.create_from_nested_dict({
            "pair": ["a", "b"],
            "outer": ["x", {"inner": ["y", "z"]}, "w", "v"],
        })
        assert names == {"pair": "pair", "inner": "inner", "outer": "outer"}
        assert recursive.db.read_link("pair") == {"id": "pair", "source": "a", "target": "b"}
        assert recursive.read_sequence("outer") == ["x", "inner", "w", "v"]
        assert recursive.read_as_nested("outer") == ["x", ["y", "z"], "w", "v"]
        # Names are not renamed or redefined
        with pytest.raises(ValueError, match=r"Link name pair is already used by \(pair: a b\)"):
            recursive.create_from_nested_dict({"pair": ["a", "c"]})
        with pytest.raises(ValueError, match=r"Sequence outer already holds \(x inner w v\)"):
            recursive.create_sequence(["p", "q", "r"], "outer")
        with pytest.raises(ValueError, match="Sequence outer already holds"):
            recursive.create_sequence(["x", "inner"], "outer")
        assert recursive.create_sequence(["x", "inner", "w", "v"], "outer") == "outer"
        with pytest.raises(ValueError, match=r"Link name pair is already used by \(pair: a b\)"):
            recursive.create_sequence(["p", "q", "r"], "pair")

    def test_refuses_empty_and_one_element_input(self, recursive):
        with pytest.raises(ValueError, match="at least 2 elements"):
            recursive.create_from_nested_list([["x"]])
        with pytest.raises(ValueError, match="Cannot create sequence from empty list"):
            recursive.create_from_nested_list([[[], "x"]])
        with pytest.raises(ValueError, match="Cannot create sequence from empty list"):
            recursive.create_sequence([])
        with pytest.raises(TypeError, match="Elements must be names, addresses, lists or dicts"):
            recursive.create_from_nested_list([["x", None]])
        with pytest.raises(TypeError, match="NULL"):
            recursive.create_from_nested_list([["x", 0]])
        assert recursive.db.read_all_links() == []

    def test_refuses_python_input_that_contains_itself(self, recursive, deadline):
        items = ["x", "y"]
        items.append(items)
        with pytest.raises(TypeError, match="contains itself; name the link and refer to the name instead"):
            recursive.create_from_nested_list([items])
        first, second = ["x"], ["y"]
        first.append(second)
        second.append(first)
        with pytest.raises(TypeError, match="contains itself"):
            recursive.create_from_nested_list([first])
        mapping = {"a": ["x"]}
        mapping["a"].append(mapping)
        with pytest.raises(TypeError, match="contains itself"):
            recursive.create_from_nested_dict(mapping)
        assert recursive.db.read_all_links() == []

    def test_stores_a_list_used_twice(self, recursive):
        shared = ["p", "q"]
        [link] = recursive.create_from_nested_list([[shared, shared]])
        assert recursive.read_as_nested(link) == [["p", "q"], ["p", "q"]]

    def test_stores_self_referential_sequences_by_name(self, recursive, deadline):
        # A cycle is stored by naming the link and referring to the name
        assert recursive.create_from_nested_dict({"loop": ["loop", "a", "b"]}) == {"loop": "loop"}
        assert recursive.read_sequence("loop") == ["loop", "a", "b"]
        assert recursive.read_as_nested("loop") == ["loop", "a", "b"]

    def test_expands_self_loops_two_cycles_and_points_without_looping(self, recursive, deadline):
        recursive.db.create_links([
            {"id": "a", "source": "b", "target": "x"},
            {"id": "b", "source": "a", "target": "x"},
            {"id": "loop", "source": "loop", "target": "x"},
            {"id": "self", "source": "self", "target": "self"},
        ])
        assert recursive.read_as_nested("loop") == ["loop", "x"]
        assert recursive.read_as_nested("a") == [["a", "x"], "x"]
        assert recursive.read_as_nested("b") == [["b", "x"], "x"]
        # Points and unknown references stay references
        assert recursive.read_as_nested("self") == "self"
        assert recursive.read_as_nested("x") == "x"
        assert recursive.read_as_nested("unknown") == "unknown"
        assert recursive.read_sequence("a") is None

    def test_expands_each_link_once_so_shared_structure_is_read_in_linear_time(self, recursive, deadline):
        # (n1: a b) (n2: n1 n1) ... (n40: n39 n39) holds 2**39 copies of (a b) when expanded naively
        chain = [{"id": "n1", "source": "a", "target": "b"}]
        chain += [{"id": f"n{k}", "source": f"n{k - 1}", "target": f"n{k - 1}"} for k in range(2, 41)]
        recursive.db.create_links(chain)
        ab = ["a", "b"]
        assert recursive.read_as_nested("n3") == [[ab, ab], [ab, ab]]
        n3 = recursive.read_as_nested("n3")
        assert n3[0] is n3[1], "a repeat reuses the value expanded first"

        def bottom(value):
            for _ in range(40, 1, -1):
                assert value[0] is value[1]
                value = value[0]
            return value

        assert bottom(recursive.read_as_nested("n40")) == ab
        # The same chain with a cycle: n1 refers back to n40, which stays a reference inside its own expansion
        recursive.db.update_link("n1", "n40", "b")
        assert bottom(recursive.read_as_nested("n40")) == ["n40", "b"]
    def test_expands_a_sequence_whose_element_refers_back_to_it(self, recursive, deadline):
        recursive.db.create_links([
            {"id": "S", "source": SEQUENCE_TYPE, "target": "S"},
            {"id": "S.1", "source": "S", "target": "a"},
            {"id": "d", "source": "S", "target": "x"},
            {"id": "S.2", "source": "S.1", "target": "d"},
        ])
        assert recursive.read_sequence("S") == ["a", "d"]
        assert recursive.read_as_nested("S") == ["a", ["S", "x"]]
        assert recursive.read_as_nested("d") == [["a", "d"], "x"]

    def test_stops_reading_a_sequence_whose_elements_do_not_follow_each_other(self, recursive):
        recursive.db.create_links([
            {"id": "S", "source": SEQUENCE_TYPE, "target": "S"},
            {"id": "S.1", "source": "S", "target": "a"},
            {"id": "S.2", "source": "S", "target": "b"},
        ])
        assert recursive.read_sequence("S") == ["a"]

    def test_reads_stored_links_as_source_target_pairs(self, recursive):
        recursive.create_from_nested_dict({"pair": ["a", "b"], "other": ["a", "c"]})
        assert recursive.read_as_nested_list(["pair"]) == [["a", "b"]]
        # pair, other and the point (a: a a)
        assert recursive.read_as_nested_list([ANY, "a", ANY]) == [["a", "b"], ["a", "a"], ["a", "c"]]
        # pair, other and the points a, b and c
        assert len(recursive.read_as_nested_list()) == 5


@pytest.mark.integration
def test_stores_doublets_sequences_and_cycles_on_clink(temp_dir, deadline):
    recursive = RecursiveLinks(str(temp_dir / "recursive.links"))
    pair, colors = recursive.create_from_nested_list([[["a", "b"], "c"], ["red", "green", "blue"]])
    assert type(pair) is int
    assert recursive.read_as_nested(pair) == [["a", "b"], "c"]
    assert recursive.read_as_nested(colors) == ["red", "green", "blue"]

    assert recursive.create_from_nested_dict({"loop": ["loop", {"inner": ["y", "z"]}, "w"]}) == {
        "inner": "inner", "loop": "loop"}
    assert recursive.read_as_nested("loop") == ["loop", ["y", "z"], "w"]

    recursive.db.create_links([
        {"id": "p", "source": "q", "target": "x"},
        {"id": "q", "source": "p", "target": "x"},
    ])
    assert recursive.read_as_nested("p") == [["p", "x"], "x"]
    with pytest.raises(ValueError, match="does not exist"):
        recursive.create_from_nested_list([[pair + 1000, "c"]])
