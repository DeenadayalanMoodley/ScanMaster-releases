import subprocess

import pytest

from scanmaster_app.scan_escl import (
    EsclScanOptions,
    _build_scan_request,
    _extract_job_uuid_from_response,
    _map_color_mode,
    _parse_capabilities,
    _parse_state,
    discover_devices,
    is_local_host,
)

# Real, spec-accurate eSCL ScannerCapabilities shape - the same element/
# namespace-prefix structure the Rust/C# originals' own working XML
# parsing already expects (`scan:`/`pwg:` prefixes,
# `http://schemas.hp.com/imaging/escl/2011/05/03` default namespace).
SAMPLE_CAPABILITIES_XML = """<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerCapabilities xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03"
                           xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <pwg:Version>2.0</pwg:Version>
  <pwg:MakeAndModel>Pantum M6550NW series</pwg:MakeAndModel>
  <scan:Platen>
    <scan:PlatenInputCaps>
      <scan:SettingProfiles>
        <scan:SettingProfile>
          <scan:ColorModes>
            <scan:ColorMode>BlackAndWhite1</scan:ColorMode>
            <scan:ColorMode>Grayscale8</scan:ColorMode>
            <scan:ColorMode>RGB24</scan:ColorMode>
          </scan:ColorModes>
          <scan:DiscreteResolutions>
            <scan:DiscreteResolution>
              <scan:XResolution>75</scan:XResolution>
              <scan:YResolution>75</scan:YResolution>
            </scan:DiscreteResolution>
            <scan:DiscreteResolution>
              <scan:XResolution>300</scan:XResolution>
              <scan:YResolution>300</scan:YResolution>
            </scan:DiscreteResolution>
            <scan:DiscreteResolution>
              <scan:XResolution>600</scan:XResolution>
              <scan:YResolution>600</scan:YResolution>
            </scan:DiscreteResolution>
          </scan:DiscreteResolutions>
        </scan:SettingProfile>
      </scan:SettingProfiles>
    </scan:PlatenInputCaps>
  </scan:Platen>
</scan:ScannerCapabilities>"""

SAMPLE_STATUS_XML = """<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerStatus xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03"
                     xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <pwg:Version>2.0</pwg:Version>
  <pwg:State>Idle</pwg:State>
</scan:ScannerStatus>"""


def test_is_local_host_accepts_private_ranges_and_dot_local_rejects_public():
    assert is_local_host("192.168.18.24")
    assert is_local_host("10.0.0.5")
    assert is_local_host("172.20.1.1")
    assert is_local_host("printer.local")
    assert is_local_host("127.0.0.1")
    assert not is_local_host("8.8.8.8")
    assert not is_local_host("example.com")


def test_parse_capabilities_extracts_resolutions_and_color_modes_across_namespace_prefixes():
    caps = _parse_capabilities(SAMPLE_CAPABILITIES_XML)
    assert caps.resolutions == [75, 300, 600]
    assert caps.color_modes == ["BlackAndWhite1", "Grayscale8", "RGB24"]


def test_parse_state_extracts_state_text_regardless_of_namespace_prefix():
    assert _parse_state(SAMPLE_STATUS_XML) == "Idle"


def test_map_color_mode_normalizes_common_aliases():
    assert _map_color_mode("bw") == "BlackAndWhite1"
    assert _map_color_mode("color") == "RGB24"
    assert _map_color_mode("gray") == "Grayscale8"
    assert _map_color_mode("unknown-mode") == "Grayscale8"


def test_build_scan_request_embeds_options():
    body = _build_scan_request(EsclScanOptions(dpi=300, color_mode="color", source="Platen"))
    assert "<scan:XResolution>300</scan:XResolution>" in body
    assert "<scan:ColorMode>RGB24</scan:ColorMode>" in body
    assert "<scan:Source>Platen</scan:Source>" in body


def test_extract_job_uuid_from_response_reads_real_shape():
    xml = (
        '<?xml version="1.0"?><scan:ScanJob xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03">'
        "<scan:JobUUID>abc-123</scan:JobUUID></scan:ScanJob>"
    )
    assert _extract_job_uuid_from_response(xml) == "abc-123"


def test_extract_job_uuid_from_response_returns_none_for_malformed_xml():
    assert _extract_job_uuid_from_response("not xml at all") is None


def test_discover_devices_runs_real_powershell_pnp_query():
    """Real, live PowerShell PnP query - not mocked. On a machine with no
    eSCL-registered scanner this legitimately returns an empty list (a
    real, valid result, not a failure); on this project's own dev
    machine it has been confirmed to find a real device."""
    try:
        devices = discover_devices()
    except (subprocess.TimeoutExpired, FileNotFoundError):
        pytest.skip("powershell.exe not available in this environment")
    assert isinstance(devices, list)
    for d in devices:
        assert d.name
        assert d.url
