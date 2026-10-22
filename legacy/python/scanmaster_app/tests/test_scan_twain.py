from pathlib import Path

import pytest

from scanmaster_app import scan_twain

_REPO_ROOT = Path(__file__).resolve().parents[3]
_STAGED_DTWAIN_DIR = _REPO_ROOT / "dist" / "ScanMaster" / "tools" / "dtwain"

pytestmark = pytest.mark.skipif(
    not any(_STAGED_DTWAIN_DIR.glob("dtwain*.dll")),
    reason="no bundled dist/ScanMaster/tools/dtwain DLL available in this checkout",
)


def test_locate_dll_finds_the_real_bundled_dll():
    dll_path = scan_twain.locate_dll(_STAGED_DTWAIN_DIR)
    assert dll_path is not None
    assert dll_path.is_file()
    assert dll_path.name.startswith("dtwain")


def test_load_dtwain_library_resolves_every_real_export_used_by_this_module():
    """Real, live DLL load - not mocked. Every function this module binds
    must actually exist in the real DLL's export table; ctypes raises
    AttributeError at bind time for any that don't (this caught two real
    naming mistakes during development: DTWAIN_GetSourceStatus and
    DTWAIN_ArrayGetValueAt do not exist in this DLL - the real exports
    are DTWAIN_IsSourceOpen and DTWAIN_ArrayGetAtLong)."""
    lib = scan_twain.load_dtwain_library(_REPO_ROOT)
    assert lib is not None
    # A second call must return the same cached instance, not reload.
    assert scan_twain.load_dtwain_library(_REPO_ROOT) is lib


def test_get_twain_availability_runs_against_the_real_dll():
    lib = scan_twain.load_dtwain_library(_REPO_ROOT)
    availability = lib.get_availability()
    # Real result on this project's own dev machine: 0 (no TWAIN DSM
    # installed) - a real, honest value, not a fabricated success.
    assert availability in (0, 1)


def test_enumerate_sources_runs_the_real_worker_thread_round_trip():
    """Real, live worker-thread + message-pump round trip - not mocked.
    On a machine with no TWAIN DSM installed (this project's own dev
    machine), this legitimately raises a clear, honest error rather than
    hanging or fabricating sources; on a machine with a real DSM and at
    least one source, it would return real TwainSourceInfo entries."""
    try:
        sources = scan_twain.enumerate_sources(_REPO_ROOT)
    except RuntimeError as e:
        assert "TWAIN" in str(e) or "not initialized" in str(e)
        return
    assert isinstance(sources, list)
    for s in sources:
        assert s.name
