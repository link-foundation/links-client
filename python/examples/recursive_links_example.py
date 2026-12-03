#!/usr/bin/env python3
"""The RecursiveLinks API: nested lists and dicts as links.

- Lists with two elements are doublets ``(source target)``.
- Longer lists become explicit sequences, ``(colors: sequence colors)``
  followed by ``(colors.1: colors red)``, ``(colors.2: colors.1 green)``, ...
- Strings are names and integers are addresses.

The notation helpers run without clink; storing needs clink 5.x and uses a
database in a temporary directory.
"""

import json
import sys
import tempfile
from pathlib import Path

# Import links_client from this checkout
sys.path.insert(0, str(Path(__file__).parent.parent))

from links_client import RecursiveLinks, format_link


def main():
    print("=== RecursiveLinks API Example ===\n")

    with tempfile.TemporaryDirectory(prefix="links-client-recursive-") as directory:
        recursive_links = RecursiveLinks(str(Path(directory) / "recursive.links"))

        print("--- Links Notation ---")
        nested = {"colors": ["red", "green", "blue"], "pair": ["red", "blue"]}
        notation = recursive_links.to_links_notation(nested)
        print(f"{json.dumps(nested)} -> {notation}")
        print(f"{notation} -> {json.dumps(recursive_links.parse_links_notation(notation))}")
        # Unquoted digits are addresses; quoted ones are names
        quoted = "(('1': 1 2))"
        print(f"{quoted} -> {json.dumps(recursive_links.parse_links_notation(quoted))}")

        print("\n--- Storing Nested Dicts ---")
        print("Created:", recursive_links.create_from_nested_dict(nested))
        print("colors holds", recursive_links.read_sequence("colors"))

        print("\n--- Storing Nested Lists ---")
        # The inner doublet is created first; the outer one refers to its address
        print("Created:", recursive_links.create_from_nested_list([["red", "green"], [["red", "green"], "blue"]]))

        print("\n--- Reading Cycles ---")
        # A self-loop and a two-cycle are legal data and read back without looping
        links = recursive_links.get_links()
        links.create(["loop", "loop", "loop"])
        links.create(["ping", "pong", "red"])
        links.update(["pong"], ["ping", "blue"])
        for reference in ("loop", "ping", "colors"):
            print(f"{reference} -> {json.dumps(recursive_links.read_as_nested(reference))}")

        print("\n--- Stored Links ---")
        print("\n".join(format_link(link) for link in recursive_links.db.read_all_links()))

    print("\n=== Example Complete ===")


if __name__ == "__main__":
    main()
