#!/usr/bin/env python3
"""The ILinks flat API with name-first references.

Restrictions are ``[id]``, ``[source, target]`` or ``[id, source, target]``;
``ANY`` is a variable (``$any``) that matches every reference, and ``NULL`` is
address 0, which clink reads as "no link".

Needs clink 5.x. The database lives in a temporary directory.
"""

import sys
import tempfile
from pathlib import Path

# Import links_client from this checkout
sys.path.insert(0, str(Path(__file__).parent.parent))

from links_client import ILinks, format_link


def main():
    print("=== ILinks Flat API Example ===\n")

    with tempfile.TemporaryDirectory(prefix="links-client-ilinks-") as directory:
        links = ILinks(str(Path(directory) / "ilinks.links"))
        constants = links.get_constants()
        ANY, NULL = constants.ANY, constants.NULL
        print("Constants:", {"ANY": ANY.value, "NULL": NULL.value})

        print("\n--- Creating Links ---")
        # A name in the id position creates a named link; points refer to themselves
        for name in ("alice", "bob", "carol"):
            print(f"Created {links.create([name, name, name])}")
        # Without an id clink assigns an address
        knows = links.create(["alice", "bob"])
        print(f"Created (alice bob) at address {knows}")
        print(f"Created (bob alice) at address {links.create(['bob', 'alice'])}")

        print("\n--- Counting Links ---")
        print(f"All links: {links.count()}")
        print(f"Links from alice: {links.count(['alice', ANY])}")
        print(f"Links with NULL: {links.count([NULL])}")

        print("\n--- Iterating Through Links ---")
        seen = []

        def show(link):
            print(f"  {format_link(link)}")
            seen.append(link)
            return constants.BREAK if len(seen) >= 4 else constants.CONTINUE

        links.each([ANY, ANY, ANY], show)

        print("\n--- Updating Link ---")
        links.update([knows], [ANY, "alice", "carol"],
                     lambda change: print(f"{format_link(change['before'])} -> {format_link(change['after'])}"))
        # update keeps the id; a different name in the id position is refused
        try:
            links.update([knows], ["renamed", "alice", "carol"])
        except ValueError as error:
            print(f"Refused: {error}")

        print("\n--- Deleting Link ---")
        # Deleting bob also deletes (bob alice), which refers to it
        links.delete(["bob"], lambda change: print(f"Deleted {format_link(change['before'])}"))
        left = []
        links.each(None, lambda link: left.append(format_link(link)) or constants.CONTINUE)
        print(f"Left: {' '.join(left)}")

    print("\n=== Example Complete ===")


if __name__ == "__main__":
    main()
