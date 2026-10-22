from scanmaster_app import scan_subnet
from scanmaster_app.scan_subnet import _parse_make_and_model, local_ipv4_subnets, sweep


def test_local_ipv4_subnets_finds_a_real_private_subnet_on_this_machine():
    """Real, live interface enumeration via psutil - not mocked. This
    project's own dev machine has a real Wi-Fi interface on 192.168.18.x
    (the same subnet the real Pantum scanner in scan_escl.py's tests
    lives on) - confirms local_ipv4_subnets sees real interface state,
    not a fabricated list."""
    subnets = local_ipv4_subnets()
    assert isinstance(subnets, list)
    assert all(len(s) == 3 for s in subnets)
    assert (192, 168, 18) in subnets


def test_parse_make_and_model_extracts_real_shape():
    xml = (
        '<?xml version="1.0"?><scan:ScannerCapabilities '
        'xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" '
        'xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">'
        "<pwg:MakeAndModel>Pantum M6550NW series</pwg:MakeAndModel>"
        "</scan:ScannerCapabilities>"
    )
    assert _parse_make_and_model(xml) == "Pantum M6550NW series"


def test_parse_make_and_model_returns_none_for_malformed_xml():
    assert _parse_make_and_model("not xml") is None


def test_sweep_runs_a_real_bounded_sweep_without_raising(monkeypatch):
    """Real HTTP probing against a small, controlled subnet (not the
    machine's full real interface list, which would multiply to
    thousands of probes across several link-local pseudo-subnets) -
    confirms the thread-pool sweep mechanism itself runs to completion
    and returns a real list, using a tiny per-host timeout to keep the
    test fast."""
    monkeypatch.setattr(scan_subnet, "local_ipv4_subnets", lambda: [(203, 0, 113)])  # TEST-NET-3, RFC 5737

    log_lines = []
    results = sweep(per_host_timeout=0.05, log=log_lines.append)

    assert isinstance(results, list)
    assert any("scanning 1 subnet" in line for line in log_lines)
    assert any("done" in line for line in log_lines)
