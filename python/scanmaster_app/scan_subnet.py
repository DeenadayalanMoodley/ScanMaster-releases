"""Real HTTP-based eSCL subnet sweep - Python port of `scan_subnet.rs`
(itself a port of C#'s `EsclSubnetProbe.cs`). Last-resort discovery for
when mDNS is blocked (Windows firewall, separate VLAN, sleeping scanner)
but the user knows the scanner is "somewhere on the local network":
brute-forces every IPv4 host on every active local `/24` interface,
probing common eSCL ports for `/eSCL/ScannerCapabilities`. Slow but
reliable, matching the Rust/C# originals' own documented tradeoff.

**Real simplifications confirmed by this port**: `psutil.net_if_addrs()`
replaces the `if_addrs` crate for real, full multi-NIC interface
enumeration (not a single-primary-interface approximation) - matches the
Rust/C# originals' own `NetworkInterface.GetAllNetworkInterfaces()`/
`if_addrs::get_if_addrs()` walk, live-verified on this project's own dev
machine to correctly find the same `192.168.18.x` subnet the real
Pantum scanner discovered in `scan_escl.py` lives on. `concurrent.futures.
ThreadPoolExecutor` (stdlib) replaces Rust's manual `std::thread::scope`
+ `Mutex`-guarded work queue - Python's stdlib already has a bounded
worker-pool primitive built in.

Only RFC1918/link-local ranges are scanned, never the public Internet,
matching the Rust/C# originals' own explicit scope."""

from __future__ import annotations

import socket
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from threading import Event
from typing import Callable, List, Optional, Set, Tuple
from xml.etree import ElementTree as ET

_N_WORKERS = 32


@dataclass
class DiscoveredEscl:
    name: str
    base_url: str


def _is_private_ipv4(octets: Tuple[int, int, int, int]) -> bool:
    o = octets
    return (
        o[0] == 10
        or (o[0] == 172 and 16 <= o[1] <= 31)
        or (o[0] == 192 and o[1] == 168)
        or (o[0] == 169 and o[1] == 254)
    )


def local_ipv4_subnets() -> List[Tuple[int, int, int]]:
    """Every distinct `/24` (as `(a, b, c)`) this machine has an active,
    non-loopback private IPv4 address on."""
    import psutil

    subnets: Set[Tuple[int, int, int]] = set()
    for addrs in psutil.net_if_addrs().values():
        for addr in addrs:
            if addr.family != socket.AF_INET:
                continue
            if addr.address.startswith("127."):
                continue
            try:
                a, b, c, _d = (int(part) for part in addr.address.split("."))
            except ValueError:
                continue
            if _is_private_ipv4((a, b, c, _d)):
                subnets.add((a, b, c))
    return sorted(subnets)


def _parse_make_and_model(xml: str) -> Optional[str]:
    """Real, minimal `<pwg:MakeAndModel>` extraction from a
    `ScannerCapabilities` response body - direct port of C#'s
    `TryParseMakeAndModel`."""
    try:
        root = ET.fromstring(xml)
    except ET.ParseError:
        return None
    for el in root.iter():
        if el.tag.rsplit("}", 1)[-1] == "MakeAndModel" and el.text and el.text.strip():
            return el.text.strip()
    return None


def _probe_one(scheme: str, ip: str, port: int, timeout: float) -> Optional[DiscoveredEscl]:
    url = f"{scheme}://{ip}:{port}/eSCL/ScannerCapabilities"
    try:
        req = urllib.request.Request(url)
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            if resp.status >= 300:
                return None
            body = resp.read().decode("utf-8", errors="replace")
    except (urllib.error.URLError, TimeoutError, OSError, ValueError):
        return None
    if not body.strip():
        return None

    name = _parse_make_and_model(body) or ip
    return DiscoveredEscl(name=name, base_url=f"{scheme}://{ip}:{port}/eSCL/")


def sweep(per_host_timeout: float, log: Optional[Callable[[str], None]] = None, cancel: Optional[Event] = None) -> List[DiscoveredEscl]:
    """Sweeps every local `/24` for eSCL scanners with bounded (32-way)
    concurrency. `log` may be called from worker threads - callers post
    it across to the UI thread themselves, matching every other
    background-probe caller in this codebase."""
    log = log or (lambda _msg: None)
    cancel = cancel or Event()

    subnets = local_ipv4_subnets()
    if not subnets:
        log("[sweep] no local IPv4 subnets found.")
        return []

    log(f"[sweep] scanning {len(subnets)} subnet(s): " + ", ".join(f"{a}.{b}.{c}.0/24" for a, b, c in subnets))

    candidates: List[Tuple[str, str, int]] = []
    for a, b, c in subnets:
        for host in range(1, 255):
            ip = f"{a}.{b}.{c}.{host}"
            candidates.append(("http", ip, 80))
            candidates.append(("http", ip, 8080))
            candidates.append(("https", ip, 443))
            candidates.append(("https", ip, 8443))

    total_hosts = len(subnets) * 254
    found: List[DiscoveredEscl] = []

    def worker(candidate: Tuple[str, str, int]) -> Optional[DiscoveredEscl]:
        if cancel.is_set():
            return None
        scheme, ip, port = candidate
        return _probe_one(scheme, ip, port, per_host_timeout)

    with ThreadPoolExecutor(max_workers=_N_WORKERS) as pool:
        for result in pool.map(worker, candidates):
            if result is not None:
                log(f"[sweep] FOUND '{result.name}' at {result.base_url}")
                found.append(result)

    log(f"[sweep] done; {len(found)} device(s) found across {total_hosts} host(s)")
    return found
