"""Run the real clink directly, without LinkDBService, in integration tests."""

import os
import subprocess
from pathlib import Path

import pytest

from links_client.references import parse_links
from links_client.services.link_db_service import READ_ALL_QUERY

READ_ALL = READ_ALL_QUERY


def run_clink(db_path, query, *flags):
    """Run one clink query on ``db_path`` and return its stdout."""
    env = os.environ.copy()
    env["PATH"] = os.pathsep.join([str(Path.home() / ".dotnet" / "tools"), env.get("PATH", "")])
    command = ["clink", query, "--db", str(db_path), *flags]
    result = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", env=env, timeout=120)
    if result.returncode != 0:
        raise RuntimeError(f"clink {query!r} failed: {result.stderr or result.stdout}")
    return result.stdout


def stored_links(db_path):
    """All links of the database as clink prints them, read without the library."""
    return parse_links(run_clink(db_path, READ_ALL, "--after"))


#: Run a scenario that is shared with the JavaScript suite on the emulator only.
#: The JavaScript suite runs these on clink too; here clink's side is covered by
#: test_direct_linkdb.py and test_integration.py, which keeps the integration
#: run short (every clink call starts a .NET process).
EMULATOR_ONLY = pytest.mark.parametrize("link_db", ["memory"], indirect=True)
