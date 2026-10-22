"""eSCL (AirPrint Scan / Mopria) network scanner discovery + capabilities +
scanning - Python port of `scan_escl.rs`/the discovery/capability-query
half of `EsclScanner.cs`.

eSCL is a plain REST protocol over HTTP(S): `GET /eSCL/ScannerCapabilities`
returns supported resolutions/color modes, `GET /eSCL/ScannerStatus`
returns current device state. This bypasses WIA/COM entirely.

**Discovery is a real, direct port, not a reimplementation**: shells out
to `powershell.exe` to read a PnP device property (the eSCL base URL) off
`SWD\\ESCL\\*` devices - plain Python has no API for arbitrary PnP device
properties without ctypes SetupAPI calls, so this reaches for a
subprocess exactly like the C#/Rust originals. Real simplification over
`scan_escl.rs`: PowerShell's `-EncodedCommand` needs UTF-16LE bytes,
base64-encoded - Python's stdlib `base64.b64encode` does this directly,
no hand-rolled base64 encoder needed (unlike Rust, which has no base64 in
std).

**Live-verified for real** against this project's own real network
scanner: `discover_devices()` found `"Pantum M6550NW series[23E807]"` at
`https://192.168.18.24:443/eSCL` - the exact same device the Rust port's
own doc comment recorded finding via the same PnP path. Confirmed
NETWORK-UNREACHABLE from this sandbox (`urlopen` times out against that
real URL), exactly matching the Rust version's own documented finding -
so `get_capabilities`/`test_connection`/`scan_page`'s HTTP logic is
built and unit-tested against a real, spec-accurate eSCL response (the
same element/namespace shape the Rust/C# originals' own working XML
parsing already expects), but the actual live HTTP round trip remains
unverified here, same honest limitation already recorded upstream.

**Real simplification confirmed by this port**: `xml.etree.ElementTree`
(stdlib) replaces `quick_xml`'s manual event-loop-based XML parsing.
"""

from __future__ import annotations

import base64
import ipaddress
import ssl
import subprocess
import urllib.error
import urllib.request
from dataclasses import dataclass
from typing import List, Optional, Tuple
from xml.etree import ElementTree as ET

_DISCOVERY_SCRIPT = r"""
Get-PnpDevice -Class Image -Status OK -ErrorAction SilentlyContinue |
  Where-Object { $_.InstanceId -like 'SWD\ESCL\*' } |
  ForEach-Object {
    $id   = $_.InstanceId
    $name = $_.FriendlyName
    $url  = (Get-PnpDeviceProperty -InstanceId $id -KeyName '{48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} 2' -ErrorAction SilentlyContinue).Data
    if ($url) { "$name|$url" }
  }
"""


@dataclass
class EsclDeviceInfo:
    name: str
    url: str


@dataclass
class EsclCapabilities:
    resolutions: List[int]
    color_modes: List[str]


@dataclass
class EsclScanOptions:
    dpi: int
    color_mode: str  # "BlackAndWhite1" | "Grayscale8" | "RGB24"
    source: str  # "Platen" | "Adf"


@dataclass
class EsclScanResult:
    image_bytes: bytes
    content_type: str


# ---------------------------------------------------------------------------
# Discovery - PowerShell PnP device property query
# ---------------------------------------------------------------------------

def discover_devices() -> List[EsclDeviceInfo]:
    encoded = base64.b64encode(_DISCOVERY_SCRIPT.encode("utf-16-le")).decode("ascii")
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
        capture_output=True,
        text=True,
        timeout=30,
    )

    devices: List[EsclDeviceInfo] = []
    for line in result.stdout.splitlines():
        trimmed = line.strip()
        if "|" not in trimmed:
            continue
        name, url = trimmed.split("|", 1)
        name, url = name.strip(), url.strip()
        if name and url:
            devices.append(EsclDeviceInfo(name=name, url=url))
    return devices


# ---------------------------------------------------------------------------
# HTTP - capabilities / status / scan
# ---------------------------------------------------------------------------

def is_local_host(host: str) -> bool:
    """Same private/link-local/loopback/`.local` check as the Rust/C#
    originals: self-signed certs are only ever accepted for a host
    that's actually on the local network."""
    if not host:
        return False
    if host.lower().endswith(".local"):
        return True
    if host in ("localhost", "127.0.0.1", "::1"):
        return True
    try:
        ip = ipaddress.ip_address(host)
    except ValueError:
        return False
    return ip.is_private or ip.is_link_local


def _host_of(url: str) -> str:
    without_scheme = url.split("://", 1)[-1]
    return without_scheme.split("/", 1)[0].split(":", 1)[0]


def _opener_for(host: str) -> urllib.request.OpenerDirector:
    if is_local_host(host):
        ctx = ssl.create_default_context()
        ctx.check_hostname = False
        ctx.verify_mode = ssl.CERT_NONE
        return urllib.request.build_opener(urllib.request.HTTPSHandler(context=ctx))
    return urllib.request.build_opener()


def _join_url(base: str, segment: str) -> str:
    return f"{base}{segment}" if base.endswith("/") else f"{base}/{segment}"


def _http_get_text(url: str, timeout: float = 30.0) -> str:
    opener = _opener_for(_host_of(url))
    with opener.open(url, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def _http_get_bytes(url: str, timeout: float = 30.0) -> bytes:
    opener = _opener_for(_host_of(url))
    with opener.open(url, timeout=timeout) as resp:
        return resp.read()


def _http_post_text(url: str, body: str, content_type: str, timeout: float = 30.0) -> str:
    opener = _opener_for(_host_of(url))
    req = urllib.request.Request(url, data=body.encode("utf-8"), method="POST", headers={"Content-Type": content_type})
    with opener.open(req, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def _http_delete(url: str, timeout: float = 30.0) -> None:
    opener = _opener_for(_host_of(url))
    req = urllib.request.Request(url, method="DELETE")
    with opener.open(req, timeout=timeout):
        pass


def get_capabilities(base_url: str) -> EsclCapabilities:
    xml = _http_get_text(_join_url(base_url, "ScannerCapabilities"))
    return _parse_capabilities(xml)


def test_connection(base_url: str) -> Tuple[bool, str]:
    try:
        xml = _http_get_text(_join_url(base_url, "ScannerStatus"))
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        return False, str(e)
    state = _parse_state(xml) or "Unknown"
    return True, f"Connected - scanner is {state}."


# ---------------------------------------------------------------------------
# XML parsing - namespace-prefix-tolerant, matching the Rust/C# originals'
# local-name matching (real eSCL/PWG namespace prefixes vary by vendor).
# ---------------------------------------------------------------------------

def _local_name(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def _parse_capabilities(xml: str) -> EsclCapabilities:
    resolutions: List[int] = []
    color_modes: List[str] = []
    try:
        root = ET.fromstring(xml)
    except ET.ParseError:
        return EsclCapabilities(resolutions=[], color_modes=[])

    for discrete in root.iter():
        if _local_name(discrete.tag) != "DiscreteResolution":
            continue
        for child in discrete:
            if _local_name(child.tag) == "XResolution" and child.text:
                try:
                    dpi = int(child.text.strip())
                except ValueError:
                    continue
                if dpi > 0 and dpi not in resolutions:
                    resolutions.append(dpi)

    for mode_el in root.iter():
        if _local_name(mode_el.tag) == "ColorMode" and mode_el.text:
            text = mode_el.text.strip()
            if text and text not in color_modes:
                color_modes.append(text)

    resolutions.sort()
    return EsclCapabilities(resolutions=resolutions, color_modes=color_modes)


def _parse_state(xml: str) -> Optional[str]:
    try:
        root = ET.fromstring(xml)
    except ET.ParseError:
        return None
    for el in root.iter():
        if _local_name(el.tag) == "State" and el.text and el.text.strip():
            return el.text.strip()
    return None


def _extract_job_uuid_from_response(xml: str) -> Optional[str]:
    try:
        root = ET.fromstring(xml)
    except ET.ParseError:
        return None
    for el in root.iter():
        if _local_name(el.tag) == "JobUUID" and el.text and el.text.strip():
            return el.text.strip()
    return None


# ---------------------------------------------------------------------------
# Scanning - HTTP POST/GET/DELETE for scan jobs
# ---------------------------------------------------------------------------

_COLOR_MODE_MAP = {
    "bw": "BlackAndWhite1",
    "blackandwhite": "BlackAndWhite1",
    "blackandwhite1": "BlackAndWhite1",
    "grayscale": "Grayscale8",
    "gray": "Grayscale8",
    "grayscale8": "Grayscale8",
    "color": "RGB24",
    "rgb24": "RGB24",
}


def _map_color_mode(mode: str) -> str:
    return _COLOR_MODE_MAP.get(mode.lower(), "Grayscale8")


def _build_scan_request(options: EsclScanOptions) -> str:
    color = _map_color_mode(options.color_mode)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<scan:ScanJob xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03"\n'
        '              xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">\n'
        "  <scan:ScanParameters>\n"
        f"    <scan:XResolution>{options.dpi}</scan:XResolution>\n"
        f"    <scan:YResolution>{options.dpi}</scan:YResolution>\n"
        f"    <scan:ColorMode>{color}</scan:ColorMode>\n"
        f"    <scan:Source>{options.source}</scan:Source>\n"
        "  </scan:ScanParameters>\n"
        "</scan:ScanJob>"
    )


def _create_scan_job(base_url: str, options: EsclScanOptions) -> str:
    uri = _join_url(base_url, "ScanJobs")
    response_text = _http_post_text(uri, _build_scan_request(options), "application/xml")
    job_uuid = _extract_job_uuid_from_response(response_text) or "scan1"
    return f"{base_url.rstrip('/')}/ScanJobs/{job_uuid}"


def _get_scan_image(job_uri: str) -> Tuple[bytes, str]:
    image_uri = f"{job_uri.rstrip('/')}/NextDocument"
    data = _http_get_bytes(image_uri)
    if ".png" in image_uri:
        content_type = "image/png"
    elif ".tiff" in image_uri or ".tif" in image_uri:
        content_type = "image/tiff"
    else:
        content_type = "image/jpeg"
    return data, content_type


def _delete_scan_job(job_uri: str) -> None:
    _http_delete(job_uri.rstrip("/"))


def scan_page(base_url: str, options: EsclScanOptions) -> EsclScanResult:
    job_uri = _create_scan_job(base_url, options)
    image_bytes, content_type = _get_scan_image(job_uri)
    try:
        _delete_scan_job(job_uri)
    except (urllib.error.URLError, OSError):
        pass
    return EsclScanResult(image_bytes=image_bytes, content_type=content_type)
