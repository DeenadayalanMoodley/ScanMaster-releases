"""Scanner abstraction layer - Python port of the discovery/dispatch
half of `scanner.rs`/`IScannerDevice.cs`: a protocol-agnostic interface
over WIA, eSCL, and TWAIN so callers (the real Writer "Scan" menu) don't
need to know which backend a given source came from.

Deliberately scoped for this first slice to discovery + a single-source
scan dispatch - no dialog/picker UI yet (that's real Writer-dialog work,
following this project's own phased-porting discipline of one real
slice at a time). mDNS/subnet-sweep discovery (`scan_mdns.py`/
`scan_subnet.py`) are not wired into `discover_all_sources` here either:
PnP-based eSCL discovery (`scan_escl.discover_devices`) already found
this project's own real network scanner reliably and near-instantly,
while mDNS/subnet sweep are real, live-verified-working mechanisms but
slower/last-resort by design - a natural follow-up if PnP discovery
alone proves insufficient in practice, not assumed necessary up front.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import List, Optional

DEFAULT_DPI = 300
DEFAULT_COLOR_MODE = "grayscale"


class ScannerProtocol:
    WIA = "wia"
    ESCL = "escl"
    TWAIN = "twain"


@dataclass
class ScannerSource:
    protocol: str
    source_id: str  # WIA device_id / eSCL base_url / TWAIN source name
    name: str
    wia_prog_id: str = "WIA.DeviceManager"  # only meaningful when protocol == WIA


@dataclass
class ScanOptions:
    dpi: int = DEFAULT_DPI
    color_mode: str = DEFAULT_COLOR_MODE
    duplex: bool = False
    brightness: int = 0
    contrast: int = 0


class NoScannerFoundError(Exception):
    pass


def discover_all_sources() -> List[ScannerSource]:
    """Tries every real backend in turn, collecting whatever each one
    finds. Each backend's own discovery function already reports "no
    devices" as a real, valid empty result rather than raising - a
    backend genuinely failing to even start (e.g. TWAIN with no DSM
    installed, WIA ProgID not registered) is caught here so one broken
    backend can't prevent the others from being tried."""
    sources: List[ScannerSource] = []

    from scanmaster_app import scan_wia

    # Real, dual-ProgID design carried forward from scan_wia.rs's own doc
    # comment: "WIA.DeviceManager" (WIA 1.0) and "WIA.DeviceManager2"
    # (WIA 2.0) are separate, independently-registered automation
    # objects - a machine may have only one of the two, so both are
    # tried, each failure isolated so one missing ProgID doesn't block
    # the other from being checked.
    for prog_id in ("WIA.DeviceManager2", "WIA.DeviceManager"):
        try:
            for device in scan_wia.get_devices(prog_id):
                sources.append(
                    ScannerSource(protocol=ScannerProtocol.WIA, source_id=device.device_id, name=device.name, wia_prog_id=prog_id)
                )
        except Exception:  # noqa: BLE001 - one backend's failure must not block the others
            pass

    try:
        from scanmaster_app import scan_escl

        for device in scan_escl.discover_devices():
            sources.append(ScannerSource(protocol=ScannerProtocol.ESCL, source_id=device.url, name=device.name))
    except Exception:  # noqa: BLE001
        pass

    try:
        from scanmaster_app import scan_twain

        for twain_source in scan_twain.enumerate_sources():
            sources.append(ScannerSource(protocol=ScannerProtocol.TWAIN, source_id=twain_source.name, name=twain_source.name))
    except Exception:  # noqa: BLE001
        pass

    return sources


def scan_page(source: ScannerSource, options: Optional[ScanOptions] = None) -> bytes:
    """Scans one page from `source`, returning raw image bytes (format
    depends on the backend: BMP for WIA/TWAIN, whatever the eSCL device
    returns - typically JPEG - for eSCL)."""
    options = options or ScanOptions()

    if source.protocol == ScannerProtocol.WIA:
        from scanmaster_app import scan_wia

        result = scan_wia.scan_page(
            source.wia_prog_id,
            source.source_id,
            dpi=options.dpi,
            color_mode={"color": scan_wia.WiaColorMode.COLOR, "bw": scan_wia.WiaColorMode.BW}.get(
                options.color_mode, scan_wia.WiaColorMode.GRAYSCALE
            ),
            brightness=options.brightness,
            contrast=options.contrast,
        )
        return result.image_bytes

    if source.protocol == ScannerProtocol.ESCL:
        from scanmaster_app import scan_escl

        escl_options = scan_escl.EsclScanOptions(dpi=options.dpi, color_mode=options.color_mode, source="Platen")
        result = scan_escl.scan_page(source.source_id, escl_options)
        return result.image_bytes

    if source.protocol == ScannerProtocol.TWAIN:
        from scanmaster_app import scan_twain

        twain_options = scan_twain.ScanOptions(dpi=options.dpi, color_mode=options.color_mode, duplex=options.duplex)
        return scan_twain.scan_page(source.source_id, twain_options)

    raise ValueError(f"unknown scanner protocol: {source.protocol!r}")


def scan_first_available(options: Optional[ScanOptions] = None) -> bytes:
    """Convenience for the simplest real Writer menu flow (no picker
    dialog yet): discover every source, scan the first one found.
    Raises `NoScannerFoundError` with a clear message if none exist -
    a real, honest outcome on a machine with no reachable scanner, not
    a silent no-op."""
    sources = discover_all_sources()
    if not sources:
        raise NoScannerFoundError(
            "No scanner was found. Checked WIA, eSCL (network scanners), and TWAIN. "
            "Make sure a scanner is connected/powered on and try again."
        )
    return scan_page(sources[0], options)
