#!/usr/bin/env python3
"""Basic LinkDB operations with name-first references.

This example shows how to:

- Load the type markers from types.lino into a database
- Create named instances such as ``(home: menu-item home)``
- Create anonymous relations between names, including a self-loop
- Read, update and delete links (deletes cascade in clink)

Needs clink 5.x (``dotnet tool install --global clink``). The database lives in
a temporary directory that is removed at the end.
"""

import sys
import tempfile
from pathlib import Path

# Import links_client from this checkout
sys.path.insert(0, str(Path(__file__).parent.parent))

from links_client import LinkDBService, format_link


def show(links):
    return " ".join(format_link(link) for link in links)


def main():
    print("=== Basic LinkDB Example ===\n")

    with tempfile.TemporaryDirectory(prefix="links-client-example-") as directory:
        linkdb = LinkDBService(Path(directory) / "example.links")

        # Type markers come from types.lino: (type: type type), (menu-item: type menu-item), ...
        print("1. Loading the type markers...")
        print(f"   {show(linkdb.ensure_types())}\n")

        # Instances of a marker are named links (name: type name)
        print("2. Creating two menu items...")
        home = linkdb.create_instance("menu-item", "home")
        about = linkdb.create_instance("menu-item", "about")
        print(f"   {show([home, about])}\n")

        # Anonymous links get an address from clink; their references stay names
        print("3. Placing about under home, and home under itself (a self-loop is legal data)...")
        placement = linkdb.create_link("about", "home")
        loop = linkdb.create_link("home", "home")
        print(f"   {show([placement, loop])}\n")

        print("4. Finding the links that point at home...")
        print(f"   {show(linkdb.find_links(target='home'))}\n")

        print(f"5. Turning link {placement['id']} around...")
        updated = linkdb.update_link(placement["id"], "home", "about")
        print(f"   {format_link(updated)}\n")

        # clink would silently rename that link, so the client refuses the request
        print("6. Trying to give the pair (type menu-item) a second name...")
        try:
            linkdb.create_named_link("menu-item-2", "type", "menu-item")
        except ValueError as error:
            print(f"   Refused: {error}\n")

        # Deleting a link deletes every link that refers to it
        print("7. Deleting home...")
        linkdb.delete_link("home")
        print(f"   Left: {show(linkdb.read_all_links())}")


if __name__ == "__main__":
    main()
