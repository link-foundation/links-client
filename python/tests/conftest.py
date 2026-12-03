"""Keep unit tests independent of clink; integration tests need a real clink 5.x.

Unit tests run against FakeClink (tests/fake_clink.py) and must not start
processes. Tests marked ``integration`` are skipped with a warning when clink
5.x is not installed; CI sets LINKS_CLIENT_REQUIRE_CLINK=1, so a missing or
outdated clink fails there instead.
"""

import os
import shutil
import signal
import subprocess
import tempfile
import threading
from pathlib import Path

import pytest

from links_client.services.link_db_service import LinkDBService

MIN_MAJOR = 5

# Run the real subprocess.run even after the boundary fixture replaced it
_run = subprocess.run


def _detect_clink():
    env = os.environ.copy()
    env["PATH"] = os.pathsep.join([str(Path.home() / ".dotnet" / "tools"), env.get("PATH", "")])
    try:
        result = _run(["clink", "--version"], env=env, check=True,
                      capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError) as error:
        return None, f"clink is not installed ({error})"
    version = result.stdout.strip()
    try:
        major = int(version.split(".")[0])
    except ValueError:
        major = 0
    if major < MIN_MAJOR:
        return None, f"clink {version} is older than {MIN_MAJOR}.0 (2.x corrupts names with digits)"
    return version, None


@pytest.fixture(scope="session")
def clink():
    """The installed clink version; skips (or fails in CI) without clink 5.x."""
    version, reason = _detect_clink()
    if version is None:
        if os.environ.get("LINKS_CLIENT_REQUIRE_CLINK") == "1":
            pytest.fail(f"LINKS_CLIENT_REQUIRE_CLINK=1 but {reason}")
        pytest.skip(f"{reason}: install it with `dotnet tool install --global clink`")
    return version


@pytest.fixture(autouse=True)
def subprocess_boundary(request, monkeypatch):
    if request.node.get_closest_marker("integration"):
        request.getfixturevalue("clink")
    else:
        def unexpected_subprocess(*args, **kwargs):
            pytest.fail("Unit tests must not start clink; use MemoryLinkDB or mark the test as integration")

        monkeypatch.setattr(subprocess, "run", unexpected_subprocess)


@pytest.fixture
def deadline(request):
    """Fail a test that runs too long instead of hanging (cycle tests).

    pytest-timeout is not a dependency, so this uses SIGALRM where it exists:
    10 seconds for unit tests and 120 seconds for integration tests.
    """
    usable = hasattr(signal, "setitimer") and threading.current_thread() is threading.main_thread()
    if not usable:
        yield
        return
    seconds = 120 if request.node.get_closest_marker("integration") else 10

    def expire(signum, frame):
        raise TimeoutError(f"{request.node.name} did not finish within {seconds} seconds")

    previous = signal.signal(signal.SIGALRM, expire)
    signal.setitimer(signal.ITIMER_REAL, seconds)
    try:
        yield
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, previous)


@pytest.fixture
def temp_dir():
    """A fresh temporary directory, removed after the test."""
    directory = tempfile.mkdtemp(prefix="links-client-")
    yield Path(directory)
    shutil.rmtree(directory, ignore_errors=True)


@pytest.fixture(params=["memory", pytest.param("clink", marks=pytest.mark.integration)])
def link_db(request, temp_dir):
    """A LinkDBService over the emulator, and over a real clink in a temporary database."""
    if request.param == "memory":
        from fake_clink import MemoryLinkDB

        return MemoryLinkDB()
    return LinkDBService(temp_dir / "test.links")
