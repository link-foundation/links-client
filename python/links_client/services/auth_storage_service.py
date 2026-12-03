"""AuthStorageService - Service for storing authentication data using link-cli"""

import hashlib
import json
import secrets
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Dict, List, Optional, Union
from urllib.parse import quote

from links_client.services.link_db_service import LinkDBService
from links_client.utils.logger import get_logger

logger = get_logger(__name__)

# Data directory for storing authentication data
DATA_DIR = Path(__file__).parent.parent.parent.parent / "data" / "auth-data"

#: Type markers of the stored entities, defined in types.lino.
USER_TYPE = "user"
TOKEN_TYPE = "token"
PASSWORD_TYPE = "password"


def _same(a: Any, b: Any) -> bool:
    return type(a) is type(b) and a == b


def _now() -> str:
    """Current time in UTC, formatted like JavaScript's ``toISOString()``."""
    return datetime.now(timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


class AuthStorageService:
    """AuthStorageService - Store authentication data using link-cli

    Architecture:
    - Link-cli stores entities and relationships between them
    - File system stores the actual data (JSON files)
    - Links are named after the entities they stand for

    Link schemas (names, not numbers; the markers come from types.lino):
    1. Users: ``(user_42: user user_42)`` - an instance of the ``user`` marker
    2. Tokens: ``(token_7: token token_7)`` and ``(token_7 user_42)`` - token belongs to user
    3. Passwords: ``(pwd_9: password pwd_9)`` and ``(pwd_9 user_42)`` - password belongs to user

    File storage:
    - data/auth-data/users/{userId}.json - user profile data
    - data/auth-data/tokens/{tokenId}.json - token data
    - data/auth-data/passwords/{passwordId}.json - hashed password data
    """

    def __init__(
        self,
        link_db: Optional[LinkDBService] = None,
        *,
        data_dir: Optional[Union[str, Path]] = None,
        db_path: Optional[Union[str, Path]] = None,
        types_path: Optional[Union[str, Path]] = None,
    ):
        """
        Args:
            link_db: Link database to use
            data_dir: Directory for auth.links and the JSON files
            db_path: Database file, defaults to {data_dir}/auth.links
            types_path: .lino file with the type markers
        """
        self.data_dir = Path(data_dir) if data_dir is not None else DATA_DIR
        self.users_dir = self.data_dir / "users"
        self.tokens_dir = self.data_dir / "tokens"
        self.passwords_dir = self.data_dir / "passwords"
        self.link_db = link_db or LinkDBService(
            db_path if db_path is not None else self.data_dir / "auth.links",
            types_path=types_path,
        )
        self.link_db.require_types([USER_TYPE, TOKEN_TYPE, PASSWORD_TYPE])
        self._ensure_data_directories()

    def _ensure_data_directories(self) -> None:
        """Ensure all data directories exist"""
        for directory in (self.data_dir, self.users_dir, self.tokens_dir, self.passwords_dir):
            directory.mkdir(parents=True, exist_ok=True)

    def generate_id(self, content: Dict[str, Any], prefix: str = "") -> str:
        """Generate a unique ID, used as the link name.

        Random bytes keep two equal requests in the same millisecond apart:
        creating a named link that already exists is a no-op, so they would
        share one entity otherwise.

        Args:
            content: Content object
            prefix: ID prefix (e.g., 'user', 'token', 'pwd')
        """
        content_str = (json.dumps(content, sort_keys=True, default=str)
                       + str(time.time()) + secrets.token_hex(8))
        numeric_id = int(hashlib.sha256(content_str.encode("utf-8")).hexdigest()[:12], 16)
        return f"{prefix}_{numeric_id}" if prefix else str(numeric_id)

    def _data_file(self, directory: Path, item_id: str) -> Path:
        # Ids can come from requests: keep them inside the data directory
        return directory / f"{quote(str(item_id), safe='-_.!~*()' + chr(39))}.json"

    def save_data(self, directory: Path, item_id: str, data: Dict[str, Any]) -> None:
        """Save data to file"""
        directory.mkdir(parents=True, exist_ok=True)
        with open(self._data_file(directory, item_id), "w", encoding="utf-8") as file:
            json.dump(data, file, indent=2, ensure_ascii=False)

    def load_data(self, directory: Path, item_id: str) -> Optional[Dict[str, Any]]:
        """Load data from file; None if there is none."""
        try:
            with open(self._data_file(directory, item_id), "r", encoding="utf-8") as file:
                return json.load(file)
        except FileNotFoundError:
            return None

    def _remove_file(self, directory: Path, item_id: str, kind: str) -> None:
        try:
            self._data_file(directory, item_id).unlink()
            logger.info("%s deleted: %s", kind, item_id)
        except OSError as error:
            logger.warning("Failed to delete %s data file: %s, error=%s", kind, item_id, error)

    def _store_entity(self, type_name: str, entity_id: str, owner: Optional[str] = None) -> None:
        """Store an instance ``(id: type id)`` and, when owned, the relation ``(id owner)``."""
        self.link_db.ensure_types()
        if owner is not None:
            user = self.link_db.read_link(owner)
            if not user or not _same(user["source"], USER_TYPE) or not _same(user["target"], owner):
                raise ValueError(f"User {owner} not found")
        links: List[Dict[str, Any]] = [{"id": entity_id, "source": type_name, "target": entity_id}]
        if owner is not None:
            links.append({"source": entity_id, "target": owner})
        self.link_db.create_links(links)

    def _is_instance(self, type_name: str, entity_id: Any) -> bool:
        """Whether ``entity_id`` is an instance ``(id: type id)`` of ``type_name``."""
        link = self.link_db.read_link(entity_id)
        return bool(link) and _same(link["source"], type_name) and _same(link["target"], entity_id)

    def _delete_entity(self, type_name: str, entity_id: str) -> bool:
        """Delete an instance of ``type_name`` and the relations that refer to it.

        Returns False and deletes nothing when ``entity_id`` is not an instance
        of ``type_name``: clink deletes cascade, so deleting a type marker such
        as ``user`` would delete every user, and ``type`` every marker.
        """
        if not self._is_instance(type_name, entity_id):
            return False
        # clink deletes the links that refer to a deleted link; sweep any left over
        self.link_db.delete_link(entity_id)
        leftovers = [
            link for link in self.link_db.read_all_links()
            if _same(link["source"], entity_id) or _same(link["target"], entity_id)
        ]
        for link in leftovers:
            self.link_db.delete_link(link["id"])
        return True

    def _owned_by(self, type_name: str, owner: str) -> List[str]:
        """Names of the instances of ``type_name`` that belong to ``owner``."""
        links = self.link_db.read_all_links()
        instances = {link["id"] for link in self.link_db.get_instances(type_name, links)}
        return [
            link["source"] for link in links
            if _same(link["target"], owner) and link["source"] in instances
            and not _same(link["id"], link["source"])
        ]

    def _create_entity(
        self, type_name: str, prefix: str, directory: Path, kind: str,
        data: Dict[str, Any], owner: Optional[str] = None,
    ) -> Dict[str, Any]:
        entity_id = self.generate_id(data, prefix)
        stored = {**data, kind: entity_id}
        if owner is not None:
            stored["userId"] = owner
        stored["createdAt"] = _now()
        self.save_data(directory, entity_id, stored)
        try:
            self._store_entity(type_name, entity_id, owner)
            logger.info("%s created in link database: %s", type_name, entity_id)
        except Exception as error:
            logger.error("Failed to create %s link: %s, error=%s", type_name, entity_id, error)
            self._remove_file(directory, entity_id, kind)
            raise
        return stored

    # ==================== USER OPERATIONS ====================

    def create_user(self, user_data: Dict[str, Any]) -> Dict[str, Any]:
        """Create a new user, ``(userId: user userId)``.

        Args:
            user_data: User data (username, email, profile, etc.)

        Returns:
            Created user with ``userId``
        """
        return self._create_entity(USER_TYPE, "user", self.users_dir, "userId", user_data)

    def get_user(self, user_id: str) -> Optional[Dict[str, Any]]:
        """Get user by ID"""
        return self.load_data(self.users_dir, user_id)

    def get_all_users(self) -> List[Dict[str, Any]]:
        """Get all users: one entry per ``user`` instance in the link database"""
        users = []
        for link in self.link_db.get_instances(USER_TYPE):
            user_data = self.load_data(self.users_dir, link["id"])
            if user_data:
                users.append(user_data)
        return users

    def update_user(self, user_id: str, updates: Dict[str, Any]) -> Dict[str, Any]:
        """Update user data"""
        existing_user = self.get_user(user_id)
        if not existing_user:
            raise ValueError(f"User {user_id} not found")
        updated_user = {
            **existing_user,
            **updates,
            "userId": user_id,  # Preserve userId
            "updatedAt": _now(),
        }
        self.save_data(self.users_dir, user_id, updated_user)
        logger.info("User updated: %s", user_id)
        return updated_user

    def delete_user(self, user_id: str) -> bool:
        """Delete user and all associated data (tokens, passwords).

        Returns False and deletes nothing when ``user_id`` is not a user.
        """
        if not self._is_instance(USER_TYPE, user_id):
            return False
        for token in self.get_user_tokens(user_id):
            self.delete_token(token["tokenId"])
        for password in self.get_user_passwords(user_id):
            self.delete_password(password["passwordId"])
        self._delete_entity(USER_TYPE, user_id)
        self._remove_file(self.users_dir, user_id, "userId")
        return True

    # ==================== TOKEN OPERATIONS ====================

    def create_token(self, user_id: str, token_data: Dict[str, Any]) -> Dict[str, Any]:
        """Create a new token for a user: ``(tokenId: token tokenId)`` and ``(tokenId userId)``.

        Args:
            user_id: User ID
            token_data: Token data (apiKey, permissions, expiresAt, etc.)

        Returns:
            Created token with ``tokenId``
        """
        return self._create_entity(TOKEN_TYPE, "token", self.tokens_dir, "tokenId",
                                   token_data, user_id)

    def get_token(self, token_id: str) -> Optional[Dict[str, Any]]:
        """Get token by ID"""
        return self.load_data(self.tokens_dir, token_id)

    def get_user_tokens(self, user_id: str) -> List[Dict[str, Any]]:
        """Get all tokens for a user: tokens linked to the user by ``(tokenId userId)``"""
        tokens = []
        for token_id in self._owned_by(TOKEN_TYPE, user_id):
            token_data = self.load_data(self.tokens_dir, token_id)
            if token_data:
                tokens.append(token_data)
        return tokens

    def delete_token(self, token_id: str) -> bool:
        """Delete a token; False (nothing deleted) when ``token_id`` is not a token"""
        if not self._delete_entity(TOKEN_TYPE, token_id):
            return False
        self._remove_file(self.tokens_dir, token_id, "tokenId")
        return True

    # ==================== PASSWORD OPERATIONS ====================

    def set_password(self, user_id: str, password_data: Dict[str, Any]) -> Dict[str, Any]:
        """Create or replace the password of a user:
        ``(passwordId: password passwordId)`` and ``(passwordId userId)``.

        Args:
            user_id: User ID
            password_data: Password data (hash, salt, algorithm)

        Returns:
            Created password with ``passwordId``
        """
        for password in self.get_user_passwords(user_id):
            self.delete_password(password["passwordId"])
        return self._create_entity(PASSWORD_TYPE, "pwd", self.passwords_dir, "passwordId",
                                   password_data, user_id)

    def get_user_password(self, user_id: str) -> Optional[Dict[str, Any]]:
        """Get the password of a user (there should only be one)"""
        passwords = self.get_user_passwords(user_id)
        return passwords[0] if passwords else None

    def get_user_passwords(self, user_id: str) -> List[Dict[str, Any]]:
        """Get all passwords for a user (for migration/history)"""
        passwords = []
        for password_id in self._owned_by(PASSWORD_TYPE, user_id):
            password_data = self.load_data(self.passwords_dir, password_id)
            if password_data:
                passwords.append(password_data)
        return passwords

    def delete_password(self, password_id: str) -> bool:
        """Delete a password; False (nothing deleted) when ``password_id`` is not a password"""
        if not self._delete_entity(PASSWORD_TYPE, password_id):
            return False
        self._remove_file(self.passwords_dir, password_id, "passwordId")
        return True

    # ==================== STATISTICS & UTILITIES ====================

    def get_statistics(self) -> Dict[str, Any]:
        """Get statistics about stored authentication data"""
        all_links = self.link_db.read_all_links()

        def count(type_name: str) -> int:
            return len(self.link_db.get_instances(type_name, all_links))

        def json_files(directory: Path) -> int:
            return len(list(directory.glob("*.json"))) if directory.exists() else 0

        return {
            "totalLinks": len(all_links),
            "users": {"links": count(USER_TYPE), "files": json_files(self.users_dir)},
            "tokens": {"links": count(TOKEN_TYPE), "files": json_files(self.tokens_dir)},
            "passwords": {"links": count(PASSWORD_TYPE), "files": json_files(self.passwords_dir)},
        }

    def clear_all_auth_data(self) -> bool:
        """Clear all authentication data (DANGEROUS - use with caution)"""
        logger.warning("Clearing ALL authentication data - this is irreversible!")
        self.link_db.clear_database()
        for directory in (self.users_dir, self.tokens_dir, self.passwords_dir):
            try:
                for file_path in directory.glob("*.json"):
                    file_path.unlink()
                logger.info("Cleared auth data directory: %s", directory)
            except OSError as error:
                logger.warning("Failed to clear auth data directory %s: %s", directory, error)
        return True

    def find_user_by_username(self, username: str) -> Optional[Dict[str, Any]]:
        """Find user by username (requires scanning all users)"""
        return next((user for user in self.get_all_users() if user.get("username") == username), None)

    def find_user_by_email(self, email: str) -> Optional[Dict[str, Any]]:
        """Find user by email (requires scanning all users)"""
        return next((user for user in self.get_all_users() if user.get("email") == email), None)

    def find_token_by_api_key(self, api_key: str) -> Optional[Dict[str, Any]]:
        """Find token by API key (requires scanning all tokens)"""
        try:
            for link in self.link_db.get_instances(TOKEN_TYPE):
                token_data = self.load_data(self.tokens_dir, link["id"])
                if token_data and token_data.get("apiKey") == api_key:
                    return token_data
        except Exception as error:
            logger.warning("Error searching for token by API key: %s", error)
        return None
