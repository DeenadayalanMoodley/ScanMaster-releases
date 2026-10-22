import pytest

from scanmaster_app.scanner import (
    NoScannerFoundError,
    ScannerProtocol,
    ScannerSource,
    discover_all_sources,
    scan_first_available,
    scan_page,
)


def test_discover_all_sources_runs_every_real_backend_without_raising():
    """Real, live discovery across all three backends - not mocked.
    Whatever this dev machine actually has (or doesn't have) is a valid
    result; the point is no single backend's absence/failure crashes
    the overall discovery."""
    sources = discover_all_sources()
    assert isinstance(sources, list)
    for s in sources:
        assert s.protocol in (ScannerProtocol.WIA, ScannerProtocol.ESCL, ScannerProtocol.TWAIN)
        assert s.source_id
        assert s.name


def test_scan_first_available_raises_a_clear_error_when_nothing_is_reachable(monkeypatch):
    import scanmaster_app.scanner as scanner_module

    monkeypatch.setattr(scanner_module, "discover_all_sources", lambda: [])
    with pytest.raises(NoScannerFoundError, match="No scanner was found"):
        scan_first_available()


def test_scan_page_dispatches_to_the_matching_backend_by_protocol(monkeypatch):
    import scanmaster_app.scan_escl as scan_escl_module
    import scanmaster_app.scanner as scanner_module

    calls = []
    monkeypatch.setattr(
        scan_escl_module,
        "scan_page",
        lambda base_url, options: calls.append((base_url, options)) or scan_escl_module.EsclScanResult(image_bytes=b"fake-jpeg", content_type="image/jpeg"),
    )

    source = ScannerSource(protocol=ScannerProtocol.ESCL, source_id="https://192.168.18.24/eSCL", name="Test Scanner")
    result = scan_page(source)

    assert result == b"fake-jpeg"
    assert calls[0][0] == "https://192.168.18.24/eSCL"


def test_scan_page_rejects_an_unknown_protocol():
    source = ScannerSource(protocol="carrier-pigeon", source_id="x", name="x")
    with pytest.raises(ValueError, match="unknown scanner protocol"):
        scan_page(source)
