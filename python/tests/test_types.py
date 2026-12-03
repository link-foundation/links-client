"""Type markers are data in types.lino, not constants in code (issue #28)."""

from pathlib import Path

import pytest

from fake_clink import MemoryLinkDB
from links_client.api.recursive_links import RecursiveLinks
from links_client.services.auth_storage_service import AuthStorageService
from links_client.services.link_db_service import LinkDBService
from links_client.services.menu_storage_service import MenuStorageService
from links_client.types import DEFAULT_TYPES_PATH, load_types, parse_types, require_types

JS_TYPES_PATH = Path(__file__).resolve().parents[2] / "js" / "src" / "types.lino"
DEFAULT_MARKERS = ["type", "menu-item", "user", "token", "password", "sequence"]


def write_types(directory, text, name="types.lino"):
    path = Path(directory) / name
    path.write_text(text, encoding="utf-8")
    return path


class TestTypesFile:
    def test_loads_the_packaged_markers_in_the_bootstrap_style(self):
        types = load_types()
        assert types[0] == {"id": "type", "source": "type", "target": "type"}
        for name in ["menu-item", "user", "token", "password", "sequence"]:
            assert {"id": name, "source": "type", "target": name} in types
        assert [link["id"] for link in types] == DEFAULT_MARKERS
        assert DEFAULT_TYPES_PATH.name == "types.lino"
        assert DEFAULT_TYPES_PATH.parent.name == "links_client"

    def test_packaged_file_is_byte_identical_to_the_javascript_one(self):
        if not JS_TYPES_PATH.exists():
            pytest.skip("js/src/types.lino is not part of this checkout")
        assert DEFAULT_TYPES_PATH.read_bytes() == JS_TYPES_PATH.read_bytes()

    def test_loads_markers_from_another_file(self, temp_dir):
        path = write_types(temp_dir, "type: type type\n\nwidget: type widget\n")
        assert [link["id"] for link in load_types(path)] == ["type", "widget"]
        assert [link["id"] for link in load_types(str(path))] == ["type", "widget"]
        with pytest.raises(ValueError, match=r"missing type marker\(s\) menu-item"):
            require_types(load_types(path), ["menu-item"], str(path))

    def test_markers_may_use_parentheses_and_names_with_digits_or_spaces(self):
        types = parse_types("(type: type type)\n('42': type '42')\n('my type': type 'my type')\n")
        assert types == [
            {"id": "type", "source": "type", "target": "type"},
            {"id": "42", "source": "type", "target": "42"},
            {"id": "my type", "source": "type", "target": "my type"},
        ]

    def test_require_types_names_every_missing_marker(self):
        with pytest.raises(ValueError, match=r"^origin.lino: missing type marker\(s\) a, b$"):
            require_types(load_types(), ["menu-item", "a", "b"], "origin.lino")
        require_types(load_types(), DEFAULT_MARKERS)

    @pytest.mark.parametrize("text", ["type type\n", "a: b c d\n", "a: (b c) d\n", "a: b\n", "(a b)\n"])
    def test_rejects_entries_that_are_not_named_doublets(self, text):
        with pytest.raises(ValueError, match="must be a doublet"):
            parse_types(text, "bad.lino")

    def test_rejects_names_clink_would_read_as_variables(self):
        with pytest.raises(TypeError, match="must not start with"):
            parse_types("$x: type $x\n")

    def test_a_missing_file_is_an_error(self, temp_dir):
        with pytest.raises(FileNotFoundError):
            load_types(temp_dir / "missing.lino")


class TestServicesUseTheTypesFile:
    def test_link_db_service_reads_a_custom_file(self, temp_dir):
        path = write_types(temp_dir, "type: type type\nwidget: type widget\n")
        db = MemoryLinkDB(types_path=path)
        assert db.types_path == str(path)
        assert [link["id"] for link in db.types] == ["type", "widget"]
        assert db.create_instance("widget", "w1") == {"id": "w1", "source": "widget", "target": "w1"}
        # Only the markers from the file are written
        assert sorted(link["id"] for link in db.read_all_links()) == ["type", "w1", "widget"]
        with pytest.raises(ValueError, match=r"missing type marker\(s\) menu-item"):
            db.store_menu_item({"label": "Home"})

    def test_a_malformed_file_is_rejected_when_the_service_is_built(self, temp_dir):
        path = write_types(temp_dir, "type: type type\nbroken\n")
        with pytest.raises(ValueError, match="must be a doublet"):
            LinkDBService(temp_dir / "db.links", types_path=path)
        with pytest.raises(FileNotFoundError):
            LinkDBService(temp_dir / "db.links", types_path=temp_dir / "missing.lino")

    def test_services_refuse_a_file_without_their_markers(self, temp_dir):
        path = write_types(temp_dir, "type: type type\nuser: type user\n")
        with pytest.raises(ValueError, match=r"missing type marker\(s\) menu-item"):
            MenuStorageService(MemoryLinkDB(types_path=path), data_dir=temp_dir / "menu")
        with pytest.raises(ValueError, match=r"missing type marker\(s\) token, password"):
            AuthStorageService(MemoryLinkDB(types_path=path), data_dir=temp_dir / "auth")
        with pytest.raises(ValueError, match=r"missing type marker\(s\) menu-item"):
            MenuStorageService(db_path=temp_dir / "menu.links", types_path=path, data_dir=temp_dir / "menu")
        recursive = RecursiveLinks(link_db=MemoryLinkDB(types_path=path))
        with pytest.raises(ValueError, match=r"missing type marker\(s\) sequence"):
            recursive.create_sequence(["a", "b", "c"], "S")


class TestEnsureTypes:
    def test_writes_all_markers_in_one_query_and_then_none(self):
        db = MemoryLinkDB()
        db.ensure_types()
        writes = [entry["query"] for entry in db.clink.queries if entry["query"].startswith("() ")]
        assert len(writes) == 1
        sent = len(db.clink.queries)
        assert db.ensure_types() == db.types
        assert len(db.clink.queries) == sent

    def test_is_idempotent_across_instances_and_with_force(self):
        db = MemoryLinkDB()
        db.ensure_types()
        assert db.ensure_types(force=True) == db.types
        # Another service over the same database finds the markers in place
        other = MemoryLinkDB()
        other.clink = db.clink
        assert other.ensure_types() == db.types
        links = db.read_all_links()
        assert len(links) == len(db.types)
        assert sorted(link["id"] for link in links) == sorted(DEFAULT_MARKERS)

    def test_deleting_a_marker_makes_ensure_types_write_it_again(self):
        db = MemoryLinkDB()
        db.ensure_types()
        assert db.delete_link("token") is True
        assert db.read_link("token") is None
        db.ensure_types()
        assert db.read_link("token") == {"id": "token", "source": "type", "target": "token"}

    def test_reports_markers_that_conflict_with_stored_links(self, temp_dir):
        db = MemoryLinkDB()
        db.create_named_link("token", "jwt", "token")
        with pytest.raises(ValueError, match=r"Type markers from .*types\.lino conflict with the database"):
            db.ensure_types()
        # Nothing was written
        assert sorted(link["id"] for link in db.read_all_links()) == ["jwt", "token"]
