//! Real mDNS/DNS-SD browse for eSCL-capable network scanners - port of
//! C#'s `EsclMdnsBrowser.cs` (which uses the `Zeroconf` NuGet package)
//! via the `mdns-sd` crate's synchronous `ServiceDaemon`/
//! `Receiver<ServiceEvent>` API - no async runtime needed, matching this
//! codebase's established `ureq`-based synchronous style for every other
//! network module (`update_checker.rs`, `addon_manager.rs`, `scan_escl.rs`).
//!
//! Real, deliberate simplification vs C#, flagged not hidden: C#'s
//! browser additionally probes `ScannerCapabilities` over HTTP for
//! `_ipp._tcp`/`_privet._tcp` hits before trusting them (those service
//! types aren't eSCL-specific, so a responder might not actually be a
//! scanner). This port skips that extra validation round-trip - a
//! false-positive entry here is low-risk (the dialog's own "Test
//! Connection" button immediately reveals it isn't reachable as eSCL),
//! not a correctness gap worth the added complexity in this pass.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent};

pub(crate) struct DiscoveredEscl {
    pub(crate) name: String,
    pub(crate) base_url: String,
}

const ESCL_SERVICE_TYPES: &[&str] = &[
    "_uscan._tcp.local.",
    "_uscans._tcp.local.",
    "_ipp._tcp.local.",
    "_privet._tcp.local.",
];

/// Quick check: can we bind UDP 5353 at all? Used for the diagnostics
/// dialog's backend-status row - direct port of
/// `EsclMdnsBrowser.CanBindMulticastPort`.
pub(crate) fn can_bind_multicast_port() -> bool {
    std::net::UdpSocket::bind(("0.0.0.0", 5353)).is_ok()
}

/// Browse the local network for eSCL-capable scanners for up to
/// `timeout`. Never panics; failures surface via `log` and an empty
/// result, matching C#'s own "never throws" contract for this function.
pub(crate) fn browse(timeout: Duration, mut log: impl FnMut(String), cancel: &AtomicBool) -> Vec<DiscoveredEscl> {
    let mut results = Vec::new();
    log(format!("[mDNS] starting browse, timeout {}s", timeout.as_secs()));

    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            log(format!("[mDNS] FAILED to start mDNS daemon (often the Windows firewall blocks UDP 5353): {e}"));
            return results;
        }
    };

    let mut receivers = Vec::new();
    for &ty in ESCL_SERVICE_TYPES {
        match daemon.browse(ty) {
            Ok(rx) => receivers.push((ty, rx)),
            Err(e) => log(format!("[mDNS] browse({ty}) failed: {e}")),
        }
    }

    let deadline = Instant::now() + timeout;
    let mut seen_urls: HashSet<String> = HashSet::new();
    while Instant::now() < deadline {
        if cancel.load(Ordering::Relaxed) {
            log("[mDNS] cancelled".to_string());
            break;
        }
        let mut any = false;
        for (ty, rx) in &receivers {
            if let Ok(event) = rx.recv_timeout(Duration::from_millis(200)) {
                any = true;
                if let ServiceEvent::ServiceResolved(info) = event {
                    let Some(addr) = info.addresses.iter().find(|a| a.to_ip_addr().is_ipv4()).map(|a| a.to_ip_addr()) else { continue };
                    let is_tls = ty.contains("uscans");
                    let scheme = if is_tls { "https" } else { "http" };
                    let root = info.txt_properties.get_property_val_str("rs")
                        .unwrap_or("eSCL")
                        .trim_matches('/')
                        .to_string();
                    let base_url = format!("{scheme}://{addr}:{}/{root}/", info.port);
                    if seen_urls.insert(base_url.clone()) {
                        let name = info.host.trim_end_matches('.').to_string();
                        log(format!("[mDNS] FOUND '{name}' via {ty} at {base_url}"));
                        results.push(DiscoveredEscl { name, base_url });
                    }
                }
            }
        }
        if !any {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    let _ = daemon.shutdown();
    log(format!("[mDNS] done; {} unique device(s)", results.len()));
    results
}
