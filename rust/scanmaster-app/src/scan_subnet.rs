//! Real HTTP-based eSCL subnet sweep - port of C#'s `EsclSubnetProbe.cs`.
//! Last-resort discovery for when mDNS is blocked (Windows firewall,
//! separate VLAN, sleeping scanner) but the user knows the scanner is
//! "somewhere on the local network": brute-forces every IPv4 host on
//! every active local `/24` interface, probing common eSCL ports for
//! `/eSCL/ScannerCapabilities`. Slow but reliable, matching C#'s own
//! documented tradeoff.
//!
//! Real full multi-NIC subnet enumeration via the `if_addrs` crate (not
//! a single-primary-interface approximation) - matches C#'s own
//! `NetworkInterface.GetAllNetworkInterfaces()` walk. Only RFC1918/
//! link-local ranges are scanned, never the public Internet, matching
//! C#'s own explicit scope comment.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) struct DiscoveredEscl {
    pub(crate) name: String,
    pub(crate) base_url: String,
}

fn is_private_ipv4(o: [u8; 4]) -> bool {
    o[0] == 10
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 169 && o[1] == 254)
}

/// Every distinct `/24` (as `[a, b, c]`) this machine has an active,
/// non-loopback private IPv4 address on.
fn local_ipv4_subnets() -> Vec<[u8; 3]> {
    let mut subnets = std::collections::HashSet::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if iface.is_loopback() {
                continue;
            }
            if let std::net::IpAddr::V4(ip) = iface.ip() {
                let o = ip.octets();
                if is_private_ipv4(o) {
                    subnets.insert([o[0], o[1], o[2]]);
                }
            }
        }
    }
    subnets.into_iter().collect()
}

/// Real, minimal `<pwg:MakeAndModel>` extraction from a `ScannerCapabilities`
/// response body - direct port of C#'s `TryParseMakeAndModel`, using the
/// same `quick-xml` streaming reader `scan_escl.rs` already depends on.
fn parse_make_and_model(xml: &str) -> Option<String> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut in_tag = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.local_name().as_ref() == b"MakeAndModel" => in_tag = true,
            Ok(Event::Text(t)) if in_tag => {
                return quick_xml::escape::unescape(&String::from_utf8_lossy(&t)).ok().map(|s| s.into_owned());
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == b"MakeAndModel" => in_tag = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

/// Sweeps every local `/24` for eSCL scanners with bounded (32-way)
/// concurrency via a plain thread pool (no async runtime, matching this
/// codebase's established `ureq`-based synchronous style). `log` is
/// called from worker threads - callers post it across to the UI thread
/// themselves (matching every other background-probe caller in this
/// dialog).
pub(crate) fn sweep(per_host_timeout: Duration, log: impl Fn(String) + Send + Sync + 'static, cancel: Arc<AtomicBool>) -> Vec<DiscoveredEscl> {
    let subnets = local_ipv4_subnets();
    if subnets.is_empty() {
        log("[sweep] no local IPv4 subnets found.".to_string());
        return Vec::new();
    }
    log(format!("[sweep] scanning {} subnet(s): {}", subnets.len(),
        subnets.iter().map(|s| format!("{}.{}.{}.0/24", s[0], s[1], s[2])).collect::<Vec<_>>().join(", ")));

    let mut candidates: Vec<(&'static str, [u8; 4], u16)> = Vec::new();
    for s in &subnets {
        for host in 1u8..=254 {
            let ip = [s[0], s[1], s[2], host];
            candidates.push(("http", ip, 80));
            candidates.push(("http", ip, 8080));
            candidates.push(("https", ip, 443));
            candidates.push(("https", ip, 8443));
        }
    }
    let total_hosts = subnets.len() * 254;
    let queue = Arc::new(Mutex::new(candidates));
    let found: Arc<Mutex<Vec<DiscoveredEscl>>> = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::new(log);

    const N_WORKERS: usize = 32;
    std::thread::scope(|scope| {
        for _ in 0..N_WORKERS {
            let queue = Arc::clone(&queue);
            let found = Arc::clone(&found);
            let cancel = Arc::clone(&cancel);
            let log = Arc::clone(&log);
            scope.spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some((scheme, ip, port)) = queue.lock().unwrap().pop() else { break };
                    let ip_str = format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
                    let url = format!("{scheme}://{ip_str}:{port}/eSCL/ScannerCapabilities");
                    let agent: ureq::Agent = ureq::Agent::config_builder()
                        .timeout_global(Some(per_host_timeout))
                        .build()
                        .into();
                    let Ok(mut resp) = agent.get(&url).call() else { continue };
                    if resp.status().as_u16() >= 300 {
                        continue;
                    }
                    let mut body = String::new();
                    if resp.body_mut().as_reader().read_to_string(&mut body).is_err() || body.trim().is_empty() {
                        continue;
                    }
                    let name = parse_make_and_model(&body).unwrap_or_else(|| ip_str.clone());
                    let base_url = format!("{scheme}://{ip_str}:{port}/eSCL/");
                    log(format!("[sweep] FOUND '{name}' at {base_url}"));
                    found.lock().unwrap().push(DiscoveredEscl { name, base_url });
                }
            });
        }
    });

    let found = Arc::try_unwrap(found).map(|m| m.into_inner().unwrap()).unwrap_or_default();
    log(format!("[sweep] done; {} device(s) found across {total_hosts} host(s)", found.len()));
    found
}
