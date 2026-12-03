"""AuthStorageService tests (issue #28; mirrors js/tests/auth-storage.test.js).

Users, tokens and passwords are named instances of the ``user``, ``token`` and
``password`` markers from types.lino; ``(tokenId userId)`` and
``(passwordId userId)`` say who owns what.

The shared scenarios run against the in-memory clink emulator and against a
real clink 5.x in a temporary database (``-m integration``); those marked
EMULATOR_ONLY run on the emulator only, see tests/clink_support.py.
"""

import os
import re

import pytest

from clink_support import EMULATOR_ONLY
from fake_clink import MemoryLinkDB
from links_client.services.auth_storage_service import (
    PASSWORD_TYPE,
    TOKEN_TYPE,
    USER_TYPE,
    AuthStorageService,
)

ALICE = {"username": "alice", "email": "alice@example.com", "profile": {"firstName": "Alice", "role": "admin"}}
BOB = {"username": "bob", "email": "bob@example.com", "profile": {"firstName": "Bob", "role": "user"}}


def links_of(links, entity_id):
    """Links of an entity: its instance link and the relations it takes part in."""
    return [link for link in links if entity_id in (link["id"], link["source"], link["target"])]


@pytest.fixture
def data_dir(temp_dir):
    return temp_dir / "auth-data"


@pytest.fixture
def auth(link_db, data_dir):
    return AuthStorageService(link_db, data_dir=data_dir)


@pytest.fixture
def memory_auth(data_dir):
    return AuthStorageService(MemoryLinkDB(), data_dir=data_dir)


class TestSharedScenarios:
    @EMULATOR_ONLY
    def test_stores_users_passwords_and_tokens_as_named_instances_owned_by_users(self, auth, link_db):
        user1 = auth.create_user(ALICE)
        user2 = auth.create_user(BOB)
        assert re.fullmatch(r"user_\d+", user1["userId"])
        assert user1["userId"] != user2["userId"]
        assert user1["username"] == "alice"
        assert re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z", user1["createdAt"])
        assert link_db.read_link(user1["userId"]) == {
            "id": user1["userId"], "source": USER_TYPE, "target": user1["userId"]}
        assert auth.get_user(user1["userId"]) == user1
        assert sorted(user["username"] for user in auth.get_all_users()) == ["alice", "bob"]
        assert auth.find_user_by_username("alice")["userId"] == user1["userId"]
        assert auth.find_user_by_email("bob@example.com")["userId"] == user2["userId"]
        assert auth.find_user_by_username("nobody") is None

        updated = auth.update_user(user1["userId"], {"userId": "user_1", "profile": {"firstName": "Alicia"}})
        assert updated["userId"] == user1["userId"]
        assert auth.get_user(user1["userId"])["profile"]["firstName"] == "Alicia"
        with pytest.raises(ValueError, match="User user_0 not found"):
            auth.update_user("user_0", {})

        # A user has one password; setting another replaces it
        first = auth.set_password(user1["userId"], {"hash": "h1", "salt": "s1", "algorithm": "pbkdf2"})
        assert re.fullmatch(r"pwd_\d+", first["passwordId"])
        second = auth.set_password(user1["userId"], {"hash": "h2", "salt": "s2", "algorithm": "pbkdf2"})
        assert [pwd["passwordId"] for pwd in auth.get_user_passwords(user1["userId"])] == [second["passwordId"]]
        assert auth.get_user_password(user1["userId"])["hash"] == "h2"
        assert link_db.read_link(first["passwordId"]) is None
        assert auth.get_user_password(user2["userId"]) is None

        token1 = auth.create_token(user1["userId"], {"apiKey": "key-1", "permissions": ["read"]})
        token2 = auth.create_token(user1["userId"], {"apiKey": "key-2", "permissions": ["write"]})
        token3 = auth.create_token(user2["userId"], {"apiKey": "key-3", "permissions": []})
        assert re.fullmatch(r"token_\d+", token1["tokenId"])
        assert token1["userId"] == user1["userId"]
        assert auth.get_token(token1["tokenId"]) == token1

        links = link_db.read_all_links()
        token_links = sorted((link["source"], link["target"]) for link in links_of(links, token1["tokenId"]))
        assert token_links == sorted([(TOKEN_TYPE, token1["tokenId"]), (token1["tokenId"], user1["userId"])])
        assert any(link["source"] == second["passwordId"] and link["target"] == user1["userId"] for link in links)
        assert sorted(token["apiKey"] for token in auth.get_user_tokens(user1["userId"])) == ["key-1", "key-2"]
        assert [token["apiKey"] for token in auth.get_user_tokens(user2["userId"])] == ["key-3"]
        assert auth.find_token_by_api_key("key-2")["tokenId"] == token2["tokenId"]
        assert auth.find_token_by_api_key("key-0") is None

        assert auth.get_statistics() == {
            "totalLinks": len(links),
            "users": {"links": 2, "files": 2},
            "tokens": {"links": 3, "files": 3},
            "passwords": {"links": 1, "files": 1},
        }

        assert auth.delete_token(token2["tokenId"]) is True
        assert [token["apiKey"] for token in auth.get_user_tokens(user1["userId"])] == ["key-1"]
        assert auth.get_token(token2["tokenId"]) is None

        # Deleting a user deletes its tokens and passwords, and nothing of other users
        assert auth.delete_user(user1["userId"]) is True
        assert auth.get_user(user1["userId"]) is None
        assert auth.get_user_tokens(user1["userId"]) == []
        assert auth.get_user_password(user1["userId"]) is None
        left = link_db.read_all_links()
        for entity_id in [user1["userId"], token1["tokenId"], second["passwordId"]]:
            assert links_of(left, entity_id) == []
        assert [token["tokenId"] for token in auth.get_user_tokens(user2["userId"])] == [token3["tokenId"]]
        stats = auth.get_statistics()
        assert [stats["users"], stats["tokens"], stats["passwords"]] == [
            {"links": 1, "files": 1}, {"links": 1, "files": 1}, {"links": 0, "files": 0}]

    @EMULATOR_ONLY
    def test_refuses_tokens_and_passwords_of_users_that_do_not_exist_and_leaves_no_files(self, auth, link_db):
        with pytest.raises(ValueError, match="User user_0 not found"):
            auth.create_token("user_0", {"apiKey": "orphan"})
        with pytest.raises(ValueError, match="User user_0 not found"):
            auth.set_password("user_0", {"hash": "x"})
        # A token is not a user, even though it is a named link
        user = auth.create_user(ALICE)
        token = auth.create_token(user["userId"], {"apiKey": "key"})
        with pytest.raises(ValueError, match="not found"):
            auth.create_token(token["tokenId"], {"apiKey": "nested"})

        stats = auth.get_statistics()
        assert [stats["users"]["files"], stats["tokens"]["files"], stats["passwords"]["files"]] == [1, 1, 0]
        assert [link["id"] for link in link_db.read_all_links() if link["source"] == TOKEN_TYPE] == [token["tokenId"]]
        assert auth.delete_user("user_0") is False
        assert len(auth.get_all_users()) == 1

    def test_deletes_only_instances_of_the_type_never_type_markers(self, auth, link_db):
        user = auth.create_user(ALICE)
        token = auth.create_token(user["userId"], {"apiKey": "key"})
        password = auth.set_password(user["userId"], {"hash": "h", "salt": "s"})
        before = link_db.read_all_links()

        # Deleting a marker would cascade to every instance (and `type` to every marker)
        attempts = [
            (auth.delete_user, [USER_TYPE, "type", token["tokenId"]]),
            (auth.delete_token, [TOKEN_TYPE, "type", user["userId"]]),
            (auth.delete_password, [PASSWORD_TYPE, "type", user["userId"]]),
        ]
        for method, names in attempts:
            for name in names:
                assert method(name) is False, f"{method.__name__}({name})"
        assert link_db.read_all_links() == before
        assert auth.get_user(user["userId"]) == user
        assert auth.get_token(token["tokenId"]) == token

        assert auth.delete_password(password["passwordId"]) is True
        assert auth.get_user_password(user["userId"]) is None


class TestEmulatedOnly:
    def test_gives_equal_requests_at_the_same_time_different_names(self, memory_auth, monkeypatch):
        monkeypatch.setattr("links_client.services.auth_storage_service.time.time", lambda: 1700000000.0)
        first = memory_auth.create_user(ALICE)
        second = memory_auth.create_user(ALICE)
        assert first["userId"] != second["userId"]
        assert len(memory_auth.get_all_users()) == 2

    def test_removes_the_data_file_of_a_user_whose_link_is_refused(self, memory_auth, data_dir):
        memory_auth.generate_id = lambda content, prefix="": "clash"
        db = memory_auth.link_db
        db.ensure_types()
        db.create_named_link("clash", USER_TYPE, TOKEN_TYPE)
        with pytest.raises(ValueError, match="clash"):
            memory_auth.create_user(ALICE)
        assert os.listdir(data_dir / "users") == []

    def test_keeps_data_files_of_names_from_requests_inside_the_data_directory(self, memory_auth, data_dir):
        assert memory_auth.get_user("../../etc/passwd") is None
        memory_auth.save_data(memory_auth.users_dir, "../escape", {"ok": True})
        assert os.listdir(memory_auth.users_dir) == ["..%2Fescape.json"]
        assert sorted(os.listdir(data_dir)) == ["passwords", "tokens", "users"]

    def test_clears_links_and_data_files(self, memory_auth):
        user = memory_auth.create_user(ALICE)
        memory_auth.create_token(user["userId"], {"apiKey": "key"})
        memory_auth.set_password(user["userId"], {"hash": "h"})
        assert memory_auth.clear_all_auth_data() is True
        assert memory_auth.link_db.read_all_links() == []
        stats = memory_auth.get_statistics()
        assert [stats["totalLinks"], stats["users"]["files"], stats["tokens"]["files"],
                stats["passwords"]["files"]] == [0, 0, 0, 0]

    def test_requires_the_user_token_and_password_markers_in_the_types_file(self, temp_dir):
        types_path = temp_dir / "types.lino"
        types_path.write_text(
            f"type: type type\n{USER_TYPE}: type {USER_TYPE}\n{TOKEN_TYPE}: type {TOKEN_TYPE}\n",
            encoding="utf-8")
        with pytest.raises(ValueError, match=PASSWORD_TYPE):
            AuthStorageService(MemoryLinkDB(types_path=types_path), data_dir=temp_dir / "auth")
