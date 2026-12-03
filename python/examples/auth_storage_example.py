#!/usr/bin/env python3
"""AuthStorageService: users, tokens and passwords as named links.

Each entity is an instance of a marker from types.lino, such as
``(user_…: user user_…)``, and ``(token_… user_…)`` says who owns a token.

Needs clink 5.x. The database and data files live in a temporary directory.
"""

import sys
import tempfile
from pathlib import Path

# Import links_client from this checkout
sys.path.insert(0, str(Path(__file__).parent.parent))

from links_client import AuthStorageService, format_link


def show(links):
    return " ".join(format_link(link) for link in links)


def main():
    print("=== AuthStorageService Example ===\n")

    with tempfile.TemporaryDirectory(prefix="links-client-auth-") as directory:
        auth_storage = AuthStorageService(data_dir=directory)

        print("1. Creating a user...")
        user = auth_storage.create_user({
            "username": "alice",
            "email": "alice@example.com",
            "profile": {"firstName": "Alice", "lastName": "Smith"},
        })
        print(f"   {user['userId']} ({user['username']})\n")

        print("2. Setting a password...")
        password = auth_storage.set_password(user["userId"], {
            "hash": "hashed_password_here",
            "salt": "random_salt_here",
            "algorithm": "pbkdf2-sha512",
            "iterations": 100000,
        })
        print(f"   {password['passwordId']}\n")

        print("3. Creating an API token...")
        token = auth_storage.create_token(user["userId"], {
            "apiKey": "api_key_12345",
            "permissions": ["read", "write"],
        })
        print(f"   {token['tokenId']}\n")

        print("4. Finding the user by the API key...")
        owner = auth_storage.find_token_by_api_key("api_key_12345")
        print(f"   {owner['userId']}\n")

        print("5. Stored links:")
        for link in auth_storage.link_db.read_all_links():
            print(f"   {format_link(link)}")

        print("\n6. Statistics:", auth_storage.get_statistics())

        print("\n7. Deleting the user deletes its token and password links too...")
        auth_storage.delete_user(user["userId"])
        print(f"   Links left: {show(auth_storage.link_db.read_all_links())}")

        print("\nExample completed successfully!")


if __name__ == "__main__":
    main()
