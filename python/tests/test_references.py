"""References, clink output parsing and named-link checks (mirrors js/tests/references.test.js)."""

import os

import pytest

from links_client.references import (
    format_link,
    format_reference,
    is_address,
    is_reference,
    parse_changes,
    parse_links,
    reference_from_text,
)
from links_client.services.link_db_service import check_named_links, content_name, database_files


class TestReferences:
    def test_non_negative_ints_are_addresses_and_everything_else_names(self):
        assert is_address(0)
        assert is_address(7)
        assert not is_address("7")
        assert not is_address(-1)
        assert not is_address(1.5)
        assert not is_address(True)
        assert is_reference("menu-item")
        assert is_reference(3)
        assert not is_reference("")
        assert not is_reference(None)

    def test_names_made_of_digits_are_quoted_so_they_are_never_read_as_addresses(self):
        assert format_reference(2) == "2"
        assert format_reference("2") == "'2'"
        assert format_reference("menu-item") == "menu-item"
        assert format_reference("a b") == "'a b'"
        assert format_reference("Главное") == "Главное"
        assert format_reference("it's") == '"it\'s"'

    def test_the_name_star_is_quoted_so_clink_never_reads_it_as_any_link(self):
        assert format_reference("*") == "'*'"
        assert format_reference("a*") == "a*"
        assert parse_links(f"({format_reference('*')}: user {format_reference('*')})")[0]["id"] == "*"

    def test_names_clink_would_read_as_variables_are_rejected(self):
        with pytest.raises(TypeError, match=r'must not start with "\$"'):
            format_reference("$any")
        with pytest.raises(TypeError, match="Invalid link reference"):
            format_reference("")
        with pytest.raises(TypeError, match="Invalid link reference"):
            format_reference(None)

    def test_only_unquoted_ascii_digits_read_back_as_addresses(self):
        assert reference_from_text("12") == 12
        assert reference_from_text("12", "'") == "12"
        assert reference_from_text("item12") == "item12"
        assert reference_from_text("١٢") == "١٢"


class TestParsing:
    def test_clink_output_is_parsed_with_links_notation_not_a_digits_regex(self):
        odd = {"id": "a b", "source": "it's", "target": "Главное"}
        links = parse_links("\n".join([
            "(type: type type)",
            "(menu-item: type menu-item)",
            "('2': x y)",
            "(5: x z)",
            format_link(odd),
        ]))
        assert links == [
            {"id": "type", "source": "type", "target": "type"},
            {"id": "menu-item", "source": "type", "target": "menu-item"},
            {"id": "2", "source": "x", "target": "y"},
            {"id": 5, "source": "x", "target": "z"},
            odd,
        ]

    def test_names_with_digits_spaces_and_unicode_keep_their_text(self):
        links = parse_links("(item42: menu-item item42)\n('my item 7': 'a b' c3)\n(١٢: α ω)\n(3.14: pi '0')")
        assert links == [
            {"id": "item42", "source": "menu-item", "target": "item42"},
            {"id": "my item 7", "source": "a b", "target": "c3"},
            {"id": "١٢", "source": "α", "target": "ω"},
            {"id": "3.14", "source": "pi", "target": "0"},
        ]

    def test_quoted_digit_name_and_address_stay_apart(self):
        [link] = parse_links("(1: 1 '1')")
        assert link == {"id": 1, "source": 1, "target": "1"}
        assert type(link["source"]) is int and type(link["target"]) is str

    def test_lines_that_are_not_links_are_skipped(self):
        output = "\n".join([
            "Warning: something went wrong here",
            "(1: 1 '1')",
            "Unhandled exception (((",
            "(item42: menu-item item42)",
            "",
            "(١٢: a b)",
            "(a b c)",
        ])
        assert parse_links(output) == [
            {"id": 1, "source": 1, "target": "1"},
            {"id": "item42", "source": "menu-item", "target": "item42"},
            {"id": "١٢", "source": "a", "target": "b"},
        ]

    def test_empty_output_has_no_links(self):
        assert parse_links("") == []
        assert parse_links(None) == []
        assert parse_links("  \n ") == []
        assert parse_changes("") == []
        assert parse_changes(None) == []

    def test_change_records_of_creations_matches_updates_and_deletions(self):
        changes = parse_changes("\n".join([
            "() ((home: menu-item home))",
            "((home: menu-item home)) ((home: menu-item home))",
            "not links notation (((",
            "((6: 5 home)) ()",
        ]))
        assert changes == [
            {"before": None, "after": {"id": "home", "source": "menu-item", "target": "home"}},
            {
                "before": {"id": "home", "source": "menu-item", "target": "home"},
                "after": {"id": "home", "source": "menu-item", "target": "home"},
            },
            {"before": {"id": 6, "source": 5, "target": "home"}, "after": None},
        ]

    def test_parse_links_reads_what_change_records_leave_behind(self):
        output = "() ((home: menu-item home))\n((6: 5 home)) ()\n((7: a b)) ((7: a c))"
        assert parse_links(output) == [
            {"id": "home", "source": "menu-item", "target": "home"},
            {"id": 6, "source": 5, "target": "home"},
            {"id": 7, "source": "a", "target": "c"},
        ]

    def test_links_are_formatted_back_to_links_notation(self):
        assert format_link({"id": "2", "source": 1, "target": "a b"}) == "('2': 1 'a b')"
        odd = {"id": "a b", "source": "it's", "target": "Главное"}
        assert parse_links(format_link(odd)) == [odd]


class TestContentNamesAndFiles:
    def test_content_names_are_stable_and_match_javascript(self):
        assert content_name("menu-item", {"label": "Home"}) == content_name("menu-item", {"label": "Home"})
        assert content_name("menu-item", {"label": "A"}) == "menu-item-32f9dbceb02f"
        assert content_name("seq", ["c", "d", "e"]) == "seq-b43024dcf8ee"
        assert content_name("menu-item", {"label": "Главное", "icon": "pi pi-home"}) == "menu-item-fe303b519537"

    def test_database_files(self):
        assert database_files(os.path.join("data", "auth.links")) == [
            os.path.join("data", "auth.links"),
            os.path.join("data", "auth.links.lock"),
            os.path.join("data", "auth.names.links"),
        ]


class TestCheckNamedLinks:
    existing = [
        {"id": "type", "source": "type", "target": "type"},
        {"id": "menu-item", "source": "type", "target": "menu-item"},
        {"id": 7, "source": "home", "target": "settings"},
    ]

    def test_returns_named_links_that_already_exist_with_the_same_pair(self):
        present = check_named_links(
            [
                {"id": "menu-item", "source": "type", "target": "menu-item"},
                {"id": "user", "source": "type", "target": "user"},
            ],
            self.existing,
        )
        assert present == [self.existing[1]]

    def test_refuses_a_name_in_use_with_another_pair(self):
        with pytest.raises(ValueError, match=r"Link name menu-item is already used by \(menu-item: type menu-item\)"):
            check_named_links([{"id": "menu-item", "source": "type", "target": "user"}], self.existing)

    def test_refuses_a_pair_that_belongs_to_another_link(self):
        with pytest.raises(ValueError, match=r"the pair already belongs to \(7: home settings\)"):
            check_named_links([{"id": "home-settings", "source": "home", "target": "settings"}], self.existing)
        with pytest.raises(ValueError, match=r"the pair already belongs to \(a: x y\)"):
            check_named_links(
                [{"id": "a", "source": "x", "target": "y"}, {"id": "b", "source": "x", "target": "y"}],
                self.existing,
            )

    def test_ignores_anonymous_links(self):
        assert check_named_links([{"source": "home", "target": "settings"}], self.existing) == []

    def test_name_one_and_address_one_are_different_keys(self):
        existing = [{"id": 1, "source": 1, "target": 1}]
        # The name "1" is free even though the address 1 is taken
        assert check_named_links([{"id": "1", "source": "a", "target": "b"}], existing) == []
        # The pair (1 1) of addresses belongs to address 1, the pair ('1' '1') of names does not
        with pytest.raises(ValueError, match="the pair already belongs to"):
            check_named_links([{"id": "x", "source": 1, "target": 1}], existing)

    def test_refuses_a_point_pair_whose_reference_is_not_stored(self):
        with pytest.raises(ValueError, match=r"r is not stored yet, so clink would create the point \(r: r r\)"):
            check_named_links([{"id": "n", "source": "r", "target": "r"}], self.existing)
        # Stored, or defined earlier in the batch, is fine
        assert check_named_links([{"id": "n", "source": "menu-item", "target": "menu-item"}], self.existing) == []
        assert check_named_links(
            [{"id": "r", "source": "a", "target": "b"}, {"id": "n", "source": "r", "target": "r"}],
            self.existing,
        ) == []
