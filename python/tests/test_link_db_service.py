"""LinkDBService tests (issue #28: name-first links; mirrors js/tests/link-db-service.test.js).

The shared scenarios run twice: against the in-memory clink emulator (always)
and against a real clink 5.x in a temporary database (``-m integration``);
those marked EMULATOR_ONLY run on the emulator only, see tests/clink_support.py.
"""

import logging
import os
import subprocess
from pathlib import Path

import pytest

from clink_support import EMULATOR_ONLY
from fake_clink import MemoryLinkDB
from links_client.services.link_db_service import (
    NULL_ADDRESS,
    READ_ALL_QUERY,
    LinkDBService,
    content_name,
    database_files,
)


def by_id(links):
    return sorted(links, key=lambda link: str(link["id"]))


@pytest.fixture(params=["memory", pytest.param("clink", marks=pytest.mark.integration)])
def make_db(request, temp_dir):
    """Open a LinkDBService with options, over the emulator or a real clink."""
    def make(**options):
        if request.param == "memory":
            return MemoryLinkDB(**options)
        return LinkDBService(temp_dir / "test.links", **options)
    return make


class TestSharedScenarios:
    def test_refuses_address_zero_which_is_null_before_sending_a_query(self, link_db):
        with pytest.raises(TypeError, match="NULL"):
            link_db.create_link(NULL_ADDRESS, "a")
        with pytest.raises(TypeError):
            link_db.create_link("a", 0)
        with pytest.raises(TypeError):
            link_db.create_named_link("a", 0, "a")
        with pytest.raises(TypeError):
            link_db.create_links([{"source": "a", "target": 0}])
        with pytest.raises(TypeError):
            link_db.update_link("a", "b", 0)
        assert link_db.read_link(0) is None
        assert link_db.read_all_links() == []

    def test_refuses_addresses_as_names(self, link_db):
        with pytest.raises(TypeError, match="use a name instead of address 5"):
            link_db.create_named_link(5, "a", "b")
        with pytest.raises(TypeError):
            link_db.create_links([{"id": 5, "source": "a", "target": "b"}])

    def test_creates_anonymous_links_and_missing_references_as_points(self, link_db):
        link = link_db.create_link("home", "settings")
        assert type(link["id"]) is int
        assert (link["source"], link["target"]) == ("home", "settings")
        # Doublets are unique
        assert link_db.create_link("home", "settings") == link
        assert by_id(link_db.read_all_links()) == by_id([
            link,
            {"id": "home", "source": "home", "target": "home"},
            {"id": "settings", "source": "settings", "target": "settings"},
        ])
        assert link_db.read_link(link["id"]) == link

    @EMULATOR_ONLY
    def test_refuses_addresses_that_do_not_exist(self, link_db):
        link = link_db.create_link("a", "b")
        missing = link["id"] + 10
        before = by_id(link_db.read_all_links())
        with pytest.raises(ValueError, match=f"Address {missing} does not exist"):
            link_db.create_link(missing, "a")
        with pytest.raises(ValueError, match="does not exist"):
            link_db.create_named_link("x", "a", missing)
        with pytest.raises(ValueError, match="does not exist"):
            link_db.create_links([{"source": link["id"], "target": missing}])
        with pytest.raises(ValueError, match="does not exist"):
            link_db.update_link(link["id"], missing, "b")
        assert by_id(link_db.read_all_links()) == before
        # Existing addresses are fine
        nested = link_db.create_link(link["id"], "a")
        assert (nested["source"], nested["target"]) == (link["id"], "a")

    def test_refuses_missing_references_when_auto_creation_is_off(self, make_db):
        db = make_db(auto_create_missing_references=False)
        with pytest.raises(RuntimeError):
            db.create_link("home", "settings")
        assert db.read_all_links() == []

    def test_creates_named_links_once_and_never_renames_or_redefines(self, link_db):
        home = link_db.create_named_link("home", "menu-item", "home")
        assert home == {"id": "home", "source": "menu-item", "target": "home"}
        assert link_db.create_named_link("home", "menu-item", "home") == home

        with pytest.raises(ValueError, match=r"Link name home is already used by \(home: menu-item home\)"):
            link_db.create_named_link("home", "user", "home")
        relation = link_db.create_link("home", "settings")
        with pytest.raises(ValueError, match="the pair already belongs to"):
            link_db.create_named_link("home-settings", "home", "settings")
        with pytest.raises(ValueError, match=r"the pair already belongs to \(a: x y\)"):
            link_db.create_links([{"id": "a", "source": "x", "target": "y"},
                                  {"id": "b", "source": "x", "target": "y"}])

        assert link_db.read_link("home") == home
        assert link_db.read_link(relation["id"]) == relation

    def test_creates_links_that_refer_to_each_other_in_one_query_in_any_order(self, link_db):
        links = [
            {"id": "S.2", "source": "S.1", "target": "c"},
            {"id": "S.1", "source": "S", "target": "b"},
            {"id": "S", "source": "sequence", "target": "S"},
            {"source": "S.2", "target": "S"},
        ]
        created = link_db.create_links(links)
        assert created[:3] == links[:3]
        assert type(created[3]["id"]) is int
        assert link_db.read_link("S") == {"id": "S", "source": "sequence", "target": "S"}

    @EMULATOR_ONLY
    def test_reads_a_missing_name_as_none_and_leaves_the_database_alone(self, link_db):
        # clink matches every link for a missing name in the index position,
        # so a careless update or delete would touch all of them.
        link_db.create_named_link("home", "menu-item", "home")
        link_db.create_link("home", "settings")
        before = by_id(link_db.read_all_links())

        assert link_db.read_link("missing") is None
        assert link_db.read_link(987654) is None
        assert link_db.update_link("missing", "a", "b") is None
        assert link_db.delete_link("missing") is False
        assert link_db.delete_link(987654) is False
        assert by_id(link_db.read_all_links()) == before

    @EMULATOR_ONLY
    def test_finds_links_by_exact_id_source_and_target(self, link_db):
        home = link_db.create_named_link("home", "menu-item", "home")
        about = link_db.create_named_link("about", "menu-item", "about")
        relation = link_db.create_link("about", "home")
        # menu-item was missing, so clink created the point (menu-item: menu-item menu-item)
        marker = {"id": "menu-item", "source": "menu-item", "target": "menu-item"}
        assert by_id(link_db.find_links(source="menu-item")) == by_id([home, about, marker])
        assert link_db.find_links(source="about", target="home") == [relation]
        assert link_db.find_links(id="home") == [home]
        assert link_db.find_links(target="nowhere") == []

    def test_updates_links_and_returns_the_survivor_when_the_new_pair_exists(self, link_db):
        moved = link_db.create_link("p", "q")
        assert link_db.update_link(moved["id"], "p", "r") == {"id": moved["id"], "source": "p", "target": "r"}

        kept = link_db.create_link("x", "y")
        merged = link_db.create_link("x", "z")
        referrer = link_db.create_link(merged["id"], "w")
        # Doublets are unique, so clink merges (x z) into (x y) and points the
        # links that referred to it at the survivor.
        assert link_db.update_link(merged["id"], "x", "y") == kept
        assert link_db.read_link(merged["id"]) is None
        assert link_db.read_link(referrer["id"]) == {"id": referrer["id"], "source": kept["id"], "target": "w"}

    def test_cascades_deletes_and_terminates_on_a_self_loop_and_a_two_cycle(self, link_db, deadline):
        link_db.create_links([
            {"id": "a", "source": "b", "target": "x"},
            {"id": "b", "source": "a", "target": "x"},
            {"id": "loop", "source": "loop", "target": "x"},
            {"source": "loop", "target": "a"},
        ])
        assert link_db.read_link("a") == {"id": "a", "source": "b", "target": "x"}
        assert link_db.read_link("b") == {"id": "b", "source": "a", "target": "x"}
        assert link_db.delete_link("a") is True
        assert by_id(link_db.read_all_links()) == [
            {"id": "loop", "source": "loop", "target": "x"},
            {"id": "x", "source": "x", "target": "x"},
        ]
        assert link_db.delete_link("a") is False
        assert link_db.delete_link("loop") is True
        # x is a point (x: x x), the smallest self-loop
        assert link_db.delete_link("x") is True
        assert link_db.read_all_links() == []

    @EMULATOR_ONLY
    def test_makes_a_two_cycle_with_updates_and_deletes_it_from_one_end(self, link_db, deadline):
        link_db.create_links([{"id": "a", "source": "x", "target": "y"},
                              {"id": "b", "source": "x", "target": "z"}])
        assert link_db.update_link("a", "b", "b") == {"id": "a", "source": "b", "target": "b"}
        assert link_db.update_link("b", "a", "a") == {"id": "b", "source": "a", "target": "a"}
        assert link_db.delete_link("b") is True
        assert sorted(link["id"] for link in link_db.read_all_links()) == ["x", "y", "z"]

    @EMULATOR_ONLY
    def test_refuses_links_that_clink_would_turn_into_a_renamed_or_merged_point(self, link_db):
        # `a` is missing: clink creates the point (a: a a), which owns the
        # pair, and renames it to b instead of storing (b: a a).
        with pytest.raises(ValueError, match=r"a is not stored yet, so clink would create the point \(a: a a\) first"):
            link_db.create_named_link("b", "a", "a")
        # `b` is defined later in the batch, so it is still a point when (a: b b) is stored
        with pytest.raises(ValueError, match="b is not stored yet"):
            link_db.create_links([{"id": "a", "source": "b", "target": "b"},
                                  {"id": "b", "source": "c", "target": "d"}])
        assert link_db.read_all_links() == []

        # Defined earlier in the batch, or stored, is fine
        link_db.create_links([{"id": "q", "source": "r", "target": "s"},
                              {"id": "p", "source": "q", "target": "q"}])
        assert link_db.read_link("p") == {"id": "p", "source": "q", "target": "q"}
        with pytest.raises(ValueError) as error:
            link_db.create_named_link("o", "r", "s")
        assert str(error.value) == (
            "Cannot create (o: r s): the pair already belongs to (q: r s), "
            "and doublets are unique, so clink would rename that link"
        )

        # Updating to (m m) with m missing would merge the link into the new point m
        with pytest.raises(ValueError, match=r"m does not exist, so clink would create the point \(m: m m\) and merge the link into it"):
            link_db.update_link("q", "m", "m")
        assert link_db.read_link("q") == {"id": "q", "source": "r", "target": "s"}
        assert link_db.read_link("m") is None

    @EMULATOR_ONLY
    def test_writes_type_markers_once_and_creates_instances_of_them(self, link_db):
        markers = link_db.ensure_types()
        assert markers == link_db.types
        assert link_db.ensure_types(force=True) == link_db.types
        assert by_id(link_db.read_all_links()) == by_id(link_db.types)

        home = link_db.create_instance("menu-item", "home")
        assert home == {"id": "home", "source": "menu-item", "target": "home"}
        link_db.create_instance("user", "alice")
        assert link_db.get_instances("menu-item") == [home]
        with pytest.raises(ValueError, match=r"missing type marker\(s\) widget"):
            link_db.create_instance("widget", "w")

        # Deleting a marker deletes its instances; the marker comes back on demand
        assert link_db.delete_link("menu-item") is True
        assert link_db.get_instances("menu-item") == []
        assert link_db.create_instance("menu-item", "about") == {"id": "about", "source": "menu-item", "target": "about"}

    def test_reports_type_markers_that_conflict_with_stored_links(self, link_db):
        link_db.create_named_link("user", "person", "user")
        with pytest.raises(ValueError, match=r"conflict with the database: Link name user is already used by \(user: person user\)"):
            link_db.ensure_types()

    def test_checks_the_type_markers_again_after_an_update_or_a_delete_changes_one(self, link_db):
        link_db.ensure_types()

        # An update that turns the `user` marker into something else
        link_db.update_link("user", "menu-item", "user")
        with pytest.raises(ValueError, match="conflict with the database"):
            link_db.ensure_types()
        with pytest.raises(ValueError, match="conflict with the database"):
            link_db.create_instance("user", "alice")
        link_db.update_link("user", "type", "user")
        link_db.create_instance("user", "alice")

        # A delete that removes the marker along with a link it refers to
        link_db.create_instance("menu-item", "home")
        link_db.execute_query("(((user: $s $t)) ((user: home user)))")
        assert link_db.delete_link("home") is True
        assert link_db.read_link("user") is None
        link_db.ensure_types()
        assert link_db.read_link("user") == {"id": "user", "source": "type", "target": "user"}

    def test_stores_menu_items_under_content_names(self, link_db):
        name = link_db.store_menu_item({"label": "Home", "to": "/"})
        assert name == content_name("menu-item", {"label": "Home", "to": "/"})
        assert link_db.get_all_menu_items() == [{"id": name, "source": "menu-item", "target": name}]

        # Only menu items are deleted: deleting a type marker would cascade to
        # every instance of it
        link_db.ensure_types()
        before = by_id(link_db.read_all_links())
        for other in ["user", "menu-item", "type", "missing"]:
            assert link_db.delete_menu_item(other) is False, other
        assert by_id(link_db.read_all_links()) == before

        assert link_db.delete_menu_item(name) is True
        assert link_db.get_all_menu_items() == []
        assert link_db.read_link("menu-item") == {"id": "menu-item", "source": "type", "target": "menu-item"}

    def test_round_trips_names_with_digits_spaces_quotes_and_other_scripts(self, link_db):
        names = ["42", "a b", "it's", "Главное", "item_7", "*"]
        for name in names:
            assert link_db.create_named_link(name, "thing", name) == {"id": name, "source": "thing", "target": name}
        for name in names:
            assert link_db.read_link(name) == {"id": name, "source": "thing", "target": name}
        assert by_id(link_db.find_links(source="thing")) == by_id(
            [{"id": name, "source": "thing", "target": name} for name in names + ["thing"]]
        )
        # The name "42" is not the address 42
        assert all(type(link["id"]) is str for link in link_db.find_links(source="thing"))

    def test_updates_and_deletes_the_link_named_star_and_nothing_else(self, link_db):
        # Unquoted, clink reads * as "any link", which matches every link
        link_db.ensure_types()
        link_db.create_instance("user", "alice")
        assert link_db.create_instance("user", "*") == {"id": "*", "source": "user", "target": "*"}
        assert link_db.update_link("*", "alice", "*") == {"id": "*", "source": "alice", "target": "*"}
        assert link_db.delete_link("*") is True
        assert link_db.read_link("*") is None
        assert by_id(link_db.read_all_links()) == by_id(
            link_db.types + [{"id": "alice", "source": "user", "target": "alice"}]
        )

    def test_clears_the_database_type_markers_included(self, link_db):
        link_db.ensure_types()
        link_db.create_instance("menu-item", "home")
        assert link_db.clear_database() is True
        assert link_db.read_all_links() == []
        link_db.ensure_types()
        assert by_id(link_db.read_all_links()) == by_id(link_db.types)


class TestEmulatedQueries:
    def test_reads_with_the_universal_form_and_writes_names_not_numbers(self):
        db = MemoryLinkDB()
        db.ensure_types()
        db.create_instance("menu-item", "home")
        db.create_link("home", "about")
        queries = [entry["query"] for entry in db.clink.queries]
        assert READ_ALL_QUERY == "((($i: $s $t)) (($i: $s $t)))"
        assert READ_ALL_QUERY in queries
        assert ("() ((type: type type) (menu-item: type menu-item) (user: type user) "
                "(token: type token) (password: type password) (sequence: type sequence))") in queries
        assert "() ((home: menu-item home))" in queries
        assert "() ((home about))" in queries
        for query in queries:
            assert not any(char.isdigit() for char in query), f"no addresses in {query}"

    def test_passes_auto_create_only_to_create_and_update(self):
        db = MemoryLinkDB()
        link = db.create_link("a", "b")
        db.update_link(link["id"], "a", "c")
        db.delete_link(link["id"])
        flagged = [entry["query"] for entry in db.clink.queries if entry["auto_create_missing_references"]]
        assert flagged == ["() ((a b))", f"((({link['id']}: $s $t)) (({link['id']}: a c)))"]

        strict = MemoryLinkDB(auto_create_missing_references=False)
        with pytest.raises(RuntimeError, match="does not exist"):
            strict.create_link("a", "b")
        assert strict.clink.queries[0]["auto_create_missing_references"] is False

    def test_turns_the_address_of_a_named_link_into_its_name(self):
        db = MemoryLinkDB()
        home = db.create_named_link("home", "menu-item", "home")
        home_address = db.clink.names["home"]
        marker_address = db.clink.names["menu-item"]
        assert db.read_link(home_address) == home

        relation = db.create_link(home_address, "settings")
        assert (relation["source"], relation["target"]) == ("home", "settings")

        # (zz: <menu-item> <home>) would rename (home: menu-item home) to zz
        with pytest.raises(ValueError, match=r"the pair already belongs to \(home: menu-item home\)"):
            db.create_named_link("zz", marker_address, home_address)
        assert db.read_link("home") == home

        assert db.update_link(relation["id"], home_address, home_address) == {
            "id": relation["id"], "source": "home", "target": "home"
        }

    def test_only_asks_clink_to_update_or_delete_links_that_exist(self):
        db = MemoryLinkDB()
        db.create_link("a", "b")
        sent = len(db.clink.queries)
        db.update_link("missing", "x", "y")
        db.delete_link("missing")
        later = [entry["query"] for entry in db.clink.queries[sent:]]
        assert later == ["(((missing: $s $t)) ((missing: $s $t)))"] * 2

    def test_resets_the_database_with_remove_database(self):
        db = MemoryLinkDB()
        db.ensure_types()
        db.remove_database()
        assert db.read_all_links() == []
        # The markers are written again after a reset
        db.ensure_types()
        assert by_id(db.read_all_links()) == by_id(db.types)


class FakeRun:
    """Stands in for subprocess.run and records the commands."""

    def __init__(self, stdout="", stderr="", error=None):
        self.stdout, self.stderr, self.error = stdout, stderr, error
        self.calls = []

    def __call__(self, command, **kwargs):
        self.calls.append((command, kwargs))
        if self.error is not None:
            raise self.error
        return subprocess.CompletedProcess(command, 0, stdout=self.stdout, stderr=self.stderr)


class TestExecuteQuery:
    """execute_query with subprocess.run replaced, so no process is started."""

    def test_builds_the_clink_command_with_every_flag(self, monkeypatch, temp_dir):
        fake = FakeRun(stdout="  (a: b c)\n\n")
        monkeypatch.setattr(subprocess, "run", fake)
        db = LinkDBService(temp_dir / "db.links", clink_path="my-clink")
        output = db.execute_query("() ((a: b c))", before=True, changes=True, after=True,
                                  trace=True, auto_create_missing_references=True)
        assert output == "(a: b c)"
        [(command, kwargs)] = fake.calls
        assert command == ["my-clink", "() ((a: b c))", "--db", str(temp_dir / "db.links"),
                           "--before", "--changes", "--after", "--trace",
                           "--auto-create-missing-references"]
        assert kwargs["capture_output"] is True
        assert kwargs["text"] is True
        assert kwargs["encoding"] == "utf-8"
        assert kwargs["check"] is True
        tools = os.path.join(os.path.expanduser("~"), ".dotnet", "tools")
        assert kwargs["env"]["PATH"].split(os.pathsep)[0] == tools

    def test_sends_no_flags_by_default(self, monkeypatch, temp_dir):
        fake = FakeRun()
        monkeypatch.setattr(subprocess, "run", fake)
        LinkDBService(temp_dir / "db.links").execute_query(READ_ALL_QUERY)
        [(command, _)] = fake.calls
        assert command == ["clink", READ_ALL_QUERY, "--db", str(temp_dir / "db.links")]

    def test_service_methods_send_name_queries_with_the_right_flags(self, monkeypatch, temp_dir):
        fake = FakeRun(stdout="() ((home: menu-item home))")
        monkeypatch.setattr(subprocess, "run", fake)
        db = LinkDBService(temp_dir / "db.links")
        assert db.create_links([{"id": "home", "source": "menu-item", "target": "home"}], existing=[]) == [
            {"id": "home", "source": "menu-item", "target": "home"}
        ]
        [(command, _)] = fake.calls
        assert command[1] == "() ((home: menu-item home))"
        assert command[4:] == ["--changes", "--auto-create-missing-references"]

        fake.calls.clear()
        fake.stdout = "(home: menu-item home)\n(7: home about)"
        assert db.read_all_links()[1] == {"id": 7, "source": "home", "target": "about"}
        [(command, _)] = fake.calls
        assert command[1] == READ_ALL_QUERY
        assert command[4:] == ["--after"]

    def test_logs_stderr_as_a_warning(self, monkeypatch, temp_dir, caplog):
        monkeypatch.setattr(subprocess, "run", FakeRun(stdout="(a: a a)", stderr="slow disk"))
        with caplog.at_level(logging.WARNING):
            output = LinkDBService(temp_dir / "db.links").execute_query(READ_ALL_QUERY, after=True)
        assert output == "(a: a a)"
        assert "slow disk" in caplog.text

    def test_reports_a_missing_clink_with_an_install_hint(self, monkeypatch, temp_dir):
        monkeypatch.setattr(subprocess, "run", FakeRun(error=FileNotFoundError("clink")))
        db = LinkDBService(temp_dir / "db.links")
        with pytest.raises(RuntimeError, match="LinkDB not available: clink command not found"):
            db.read_all_links()

    @pytest.mark.parametrize(
        ("stdout", "stderr", "detail"),
        [
            ("ignored", "Parse error at 1:4\n", "Parse error at 1:4"),
            ("Unhandled exception\n", "", "Unhandled exception"),
            ("", "", "returned non-zero exit status 3"),
        ],
    )
    def test_reports_clink_failures_with_clink_output(self, monkeypatch, temp_dir, stdout, stderr, detail):
        error = subprocess.CalledProcessError(3, ["clink"], output=stdout, stderr=stderr)
        monkeypatch.setattr(subprocess, "run", FakeRun(error=error))
        db = LinkDBService(temp_dir / "db.links")
        with pytest.raises(RuntimeError, match="LinkDB query failed: ") as raised:
            db.execute_query("(((")
        assert detail in str(raised.value)
        if stderr:
            assert stdout not in str(raised.value)


class TestWithoutClink:
    def test_loads_its_type_markers_when_it_is_constructed(self, temp_dir):
        db = LinkDBService(temp_dir / "unused.links")
        assert [link["id"] for link in db.types] == ["type", "menu-item", "user", "token", "password", "sequence"]
        with pytest.raises(ValueError, match=r"missing type marker\(s\) widget"):
            db.require_types(["menu-item", "widget"])
        assert not (temp_dir / "unused.links").exists()

    def test_defaults_to_data_linkdb_links(self):
        assert Path(LinkDBService().db_path).parts[-2:] == ("data", "linkdb.links")


@pytest.mark.integration
class TestClinkFiles:
    def test_rejects_with_an_install_hint_when_the_executable_is_missing(self, temp_dir):
        db = LinkDBService(temp_dir / "db.links", clink_path=str(temp_dir / "no-such-clink"))
        with pytest.raises(RuntimeError, match="LinkDB not available: clink command not found"):
            db.read_all_links()

    def test_keeps_links_and_names_in_separate_files_and_removes_both(self, temp_dir):
        db = LinkDBService(temp_dir / "menu.links")
        db.create_instance("menu-item", "home")
        links, _lock, names = database_files(db.db_path)
        assert Path(links).exists()
        assert Path(names).name == "menu.names.links"
        assert Path(names).exists()
        db.remove_database()
        for file in database_files(db.db_path):
            assert not Path(file).exists(), f"{file} removed"
        # A new database does not inherit the old names
        assert db.read_all_links() == []

    def test_reports_clink_errors_with_clinks_message(self, temp_dir):
        db = LinkDBService(temp_dir / "db.links")
        with pytest.raises(RuntimeError, match=r"LinkDB query failed: .*Parse error"):
            db.execute_query("(((")
