"""
Links Client - Python client library for link-cli (Links Theory database)

This package provides a Python interface to the link-cli (clink) tool for
working with Links Theory databases. Links are referred to by name first
(``menu-item``, ``'1'``); addresses (``int``) are used only for anonymous
links. Type markers are loaded from a links-notation file (types.lino).
"""

from links_client.services.link_db_service import (
    DEFAULT_DB_FILE,
    NULL_ADDRESS,
    LinkDBService,
    check_named_links,
    content_name,
    database_files,
)
from links_client.services.menu_storage_service import (
    MENU_ITEM_TYPE,
    MenuStorageService,
    read_menu_graph,
)
from links_client.services.auth_storage_service import (
    PASSWORD_TYPE,
    TOKEN_TYPE,
    USER_TYPE,
    AuthStorageService,
)
from links_client.references import (
    format_link,
    format_reference,
    is_address,
    is_reference,
    parse_changes,
    parse_links,
)
from links_client.types import DEFAULT_TYPES_PATH, load_types, parse_types, require_types
from links_client.api.ilinks import ILinks, LinkConstants, is_variable
from links_client.api.recursive_links import RecursiveLinks, SEQUENCE_TYPE, sequence_element_name

__version__ = "2.0.0"
__all__ = [
    "LinkDBService",
    "NULL_ADDRESS",
    "DEFAULT_DB_FILE",
    "check_named_links",
    "content_name",
    "database_files",
    "MenuStorageService",
    "MENU_ITEM_TYPE",
    "read_menu_graph",
    "AuthStorageService",
    "USER_TYPE",
    "TOKEN_TYPE",
    "PASSWORD_TYPE",
    "is_address",
    "is_reference",
    "format_reference",
    "format_link",
    "parse_links",
    "parse_changes",
    "DEFAULT_TYPES_PATH",
    "load_types",
    "parse_types",
    "require_types",
    "ILinks",
    "LinkConstants",
    "is_variable",
    "RecursiveLinks",
    "SEQUENCE_TYPE",
    "sequence_element_name",
]
