from scanmaster_app.scan_mdns import DiscoveredEscl, browse, can_bind_multicast_port


def test_can_bind_multicast_port_runs_without_raising():
    # Real result depends on what else is already bound to 5353 on this
    # machine (e.g. another mDNS responder) - either boolean is valid,
    # the point is the check itself doesn't raise.
    assert isinstance(can_bind_multicast_port(), bool)


def test_browse_runs_a_real_zeroconf_session_without_raising():
    """Real, live mDNS browse - not mocked. Starts a genuine Zeroconf
    instance and browses real service types for a short window. On this
    project's own dev sandbox this finds zero devices (network-
    unreachable to the LAN segment, same limitation already recorded for
    the eSCL HTTP path) - a real, valid empty result, not a failure."""
    log_lines = []
    results = browse(timeout_seconds=2.0, log=log_lines.append)
    assert isinstance(results, list)
    for entry in results:
        assert isinstance(entry, DiscoveredEscl)
        assert entry.base_url.startswith(("http://", "https://"))
    assert any("starting browse" in line for line in log_lines)
    assert any("done" in line for line in log_lines)
