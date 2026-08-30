import threading

import pytest

from scanmaster_core import logging_ as log

# initialize/shutdown mutate module-global state, so tests in this module
# must run serialized - matching the Rust test module's own TEST_LOCK,
# since two tests' initialize() calls could otherwise race each other's
# writer thread/queue.
_TEST_LOCK = threading.Lock()


@pytest.fixture(autouse=True)
def _serialize_tests():
    with _TEST_LOCK:
        yield


def test_level_from_tag_matches_the_rust_csharp_mapping():
    assert log.Level.from_tag("off") == log.Level.OFF
    assert log.Level.from_tag("debug") == log.Level.DEBUG
    assert log.Level.from_tag("iotrace") == log.Level.IO_TRACE
    assert log.Level.from_tag("bogus") == log.Level.INFO
    assert log.Level.from_tag(None) == log.Level.INFO


def test_level_ordering_matches_the_documented_verbosity_ladder():
    assert log.Level.IO_TRACE < log.Level.DEBUG
    assert log.Level.DEBUG < log.Level.INFO
    assert log.Level.INFO < log.Level.WARN
    assert log.Level.WARN < log.Level.ERROR
    assert log.Level.ERROR < log.Level.OFF


def test_initialize_rotates_an_existing_log_to_old_and_writes_real_entries(tmp_path):
    log.set_min_level(log.Level.INFO)

    log.initialize(tmp_path)
    log.log_info("Test", "first session message")
    log.shutdown()

    log_path = tmp_path / "scanmaster.log"
    assert log_path.exists()
    contents = log_path.read_text()
    assert "first session message" in contents
    assert "[Test]" in contents
    assert "INF" in contents

    # Second initialize should rotate the first log to .old.
    log.initialize(tmp_path)
    log.log_info("Test", "second session message")
    log.shutdown()

    old_path = tmp_path / "scanmaster.old"
    assert old_path.exists()
    assert "first session message" in old_path.read_text()

    new_contents = log_path.read_text()
    assert "second session message" in new_contents
    assert "first session message" not in new_contents, "rotation should not leak old entries into the new file"


def test_entries_below_min_level_are_filtered_out(tmp_path):
    log.initialize(tmp_path)
    log.set_min_level(log.Level.WARN)
    log.log_info("Test", "should be filtered")
    log.log_warn("Test", "should appear")
    log.shutdown()
    log.set_min_level(log.Level.INFO)  # restore for other tests

    contents = (tmp_path / "scanmaster.log").read_text()
    assert "should be filtered" not in contents
    assert "should appear" in contents


def test_log_error_with_walks_the_real_error_source_chain(tmp_path):
    log.initialize(tmp_path)
    try:
        try:
            raise ValueError("root cause")
        except ValueError as inner:
            raise RuntimeError("outer failure") from inner
    except RuntimeError as err:
        log.log_error_with("Test", err, "operation failed")
    log.shutdown()

    contents = (tmp_path / "scanmaster.log").read_text()
    assert "operation failed" in contents
    assert "outer failure" in contents
    assert "root cause" in contents
    assert "--- caused by ---" in contents


def test_time_scope_logs_a_real_elapsed_duration_on_exit(tmp_path):
    import time

    log.initialize(tmp_path)
    with log.time_scope("Test", "slow operation", log.Level.INFO):
        time.sleep(0.02)
    log.shutdown()

    contents = (tmp_path / "scanmaster.log").read_text()
    assert "slow operation took" in contents, contents
    assert "ms" in contents
