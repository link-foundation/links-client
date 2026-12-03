#!/usr/bin/env python3
"""MenuStorageService: menus as graphs of named items.

Each item is ``(menu-item-<hash>: menu-item menu-item-<hash>)`` and
``(child parent)`` places it under a parent. An item may have several parents
or be part of a cycle; reading and deleting follow each item once, and an item
listed again is marked with ``&`` here (``_ref: True``).

Needs clink 5.x. The database and item files live in a temporary directory.
"""

import sys
import tempfile
from pathlib import Path

# Import links_client from this checkout
sys.path.insert(0, str(Path(__file__).parent.parent))

from links_client import MenuStorageService


def show(items, indent="   "):
    """Print items, marking items that were already listed above with ``&``."""
    for item in items:
        print(f"{indent}- {'&' if item.get('_ref') else ''}{item['label']}")
        show(item.get("items", []), indent + "  ")


def main():
    print("=== MenuStorageService Example ===\n")

    with tempfile.TemporaryDirectory(prefix="links-client-menu-") as directory:
        menu_storage = MenuStorageService(
            db_path=Path(directory) / "menu.links",
            data_dir=Path(directory) / "menu-items",
        )

        menu = [
            {
                "label": "Dashboard",
                "icon": "pi pi-home",
                "to": "/dashboard",
                "items": [
                    {"label": "Analytics", "icon": "pi pi-chart-bar", "to": "/dashboard/analytics"},
                    {"label": "Reports", "icon": "pi pi-file", "to": "/dashboard/reports"},
                ],
            },
            {
                "label": "Settings",
                "icon": "pi pi-cog",
                "to": "/settings",
                "items": [{"label": "Profile", "icon": "pi pi-user", "to": "/settings/profile"}],
            },
        ]

        print("1. Storing the menu...")
        dashboard, settings = menu_storage.store_menu_structure(menu)
        print(f"   Root items: {dashboard}, {settings}\n")

        # An item may have several parents, and menus may contain cycles
        print("2. Adding Reports under Settings, and Settings under its own child Profile...")
        reports = menu[0]["items"][1]
        profile = menu[1]["items"][0]
        menu_storage.store_menu_item(reports, settings)
        menu_storage.store_menu_item({"label": "Settings", "icon": "pi pi-cog", "to": "/settings"},
                                     menu_storage.generate_item_id(profile))
        print("   Reports has two parents; Settings -> Profile -> Settings is a cycle\n")

        print("3. Reading the menu back...")
        show(menu_storage.get_menu_structure())
        print()

        print("4. Statistics:", menu_storage.get_statistics())

        # Deleting follows the cycle once and removes everything below Settings
        print("\n5. Deleting Settings (Profile and Reports are below it)...")
        menu_storage.delete_menu_item(settings)
        show(menu_storage.get_menu_structure())

        print("\nExample completed successfully!")


if __name__ == "__main__":
    main()
