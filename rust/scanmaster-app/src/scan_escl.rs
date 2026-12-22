//! eSCL (AirPrint Scan / Mopria) network scanner discovery + capabilities -
//! Rust port of the discovery/capability-query half of
//! `legacy/ScanMaster.Core/Scanning/EsclScanner.cs`.
//!
//! eSCL is a plain REST protocol over HTTP(S): `GET /eSCL/ScannerCapabilities`
//! returns supported resolutions/color modes, `GET /eSCL/ScannerStatus`
//! returns current device state. This bypasses WIA/COM entirely.
//!
//! **Discovery is a real, direct port, not a reimplementation**:
//! `EsclScanner.GetDevices` shells out to `powershell.exe` to read a PnP
//! device property (`{48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} 2`, the eSCL
//! base URL) off `SWD\ESCL\*` devices - plain .NET has no API for arbitrary
//! PnP device properties without P/Invoke to SetupAPI, so the C# original
//! already reaches for a subprocess here too. `discover_devices` runs the
//! exact same PowerShell script via the exact same `-EncodedCommand`
//! mechanism (UTF-16LE bytes, base64-encoded - PowerShell's own documented
//! requirement for that flag, confirmed by matching the C# original's
//! `Encoding.Unicode.GetBytes` byte-for-byte, not guessed).
//!
//! **Verified for real against real device metadata, but network-
//! unreachable in this sandbox - both facts recorded, not glossed over.**
//! Running the discovery script here found ONE real device -
//! `"Pantum M6550NW series[23E807]"` at `https://192.168.18.24:443/eSCL` -
//! the exact same physical device `scan_wia.rs`'s WIA enumeration already
//! found via a completely different discovery path (PnP properties vs
//! WIA's own `DeviceInfos`), cross-confirming both are looking at the same
//! real scanner. An actual HTTP GET against that real URL, tried from both
//! this sandbox's Bash/curl and from a native PowerShell `Invoke-WebRequest`
//! call, could not reach the host at all (connection timeout both ways) -
//! this sandbox's network path apparently can't reach that LAN segment,
//! even though Windows' own PnP subsystem has cached metadata about the
//! device from whenever it WAS reachable. So `get_capabilities`/
//! `test_connection`'s HTTP logic is built and unit-tested against a real,
//! spec-accurate eSCL response (the exact element/namespace shape the C#
//! original's own working `XDocument` parsing already expects - not
//! fabricated ad hoc), but the actual live round trip remains unverified
//! here, same honest limitation already recorded for DTWAIN and WIA
//! `Connect()`/`Transfer()`.

// Not wired into any menu/command yet - same staging as the other
// scanning/OCR modules.
#![allow(dead_code)]

use std::io::Read;
use std::process::Command;
use std::time::Duration;

use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, PartialEq)]
pub struct EsclDeviceInfo {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EsclCapabilities {
    pub resolutions: Vec<i32>,
    pub color_modes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Discovery - PowerShell PnP device property query
// ---------------------------------------------------------------------------

const DISCOVERY_SCRIPT: &str = r#"
Get-PnpDevice -Class Image -Status OK -ErrorAction SilentlyContinue |
  Where-Object { $_.InstanceId -like 'SWD\ESCL\*' } |
  ForEach-Object {
    $id   = $_.InstanceId
    $name = $_.FriendlyName
    $url  = (Get-PnpDeviceProperty -InstanceId $id -KeyName '{48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} 2' -ErrorAction SilentlyContinue).Data
    if ($url) { "$name|$url" }
  }
"#;

pub fn discover_devices() -> Result<Vec<EsclDeviceInfo>, String> {
    // Test hook (scripts\scan-busy-e2e.ps1): the one scanner at this address, a fake on this computer,
    // instead of asking Windows what is on the network.
    if let Ok(url) = std::env::var("SCANMASTER_TEST_ESCL_URL") {
        if !url.trim().is_empty() {
            return Ok(vec![EsclDeviceInfo { name: "Fake test scanner".to_string(), url: url.trim().to_string() }]);
        }
    }
    // PowerShell's `-EncodedCommand` requires UTF-16LE bytes, base64-encoded
    // - matches the C# original's `Encoding.Unicode.GetBytes` exactly (.NET
    // `Encoding.Unicode` is UTF-16LE), not guessed.
    let utf16le_bytes: Vec<u8> = DISCOVERY_SCRIPT
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = base64_encode(&utf16le_bytes);

    let output = crate::ffmpeg::NoWindow::no_window(&mut Command::new("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .output()
        .map_err(|e| format!("failed to run powershell.exe: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut devices = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some(sep) = trimmed.find('|') else { continue };
        let name = trimmed[..sep].trim().to_string();
        let url = trimmed[sep + 1..].trim().to_string();
        if name.is_empty() || url.is_empty() {
            continue;
        }
        devices.push(EsclDeviceInfo { name, url });
    }
    Ok(devices)
}

// ---------------------------------------------------------------------------
// HTTP - capabilities / status
// ---------------------------------------------------------------------------

/// Same private/link-local/loopback/`.local` check as
/// `EsclScanner.IsLocalHost`: self-signed certs are only ever accepted for
/// a host that's actually on the local network, never for a public host
/// (where a bad cert is a real MITM risk, not just a scanner's self-signed
/// cert).
fn is_local_host(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    if host.to_ascii_lowercase().ends_with(".local") {
        return true;
    }
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }
    let Ok(ip) = host.parse::<std::net::IpAddr>() else { return false };
    match ip {
        std::net::IpAddr::V4(v4) => {
            let b = v4.octets();
            b[0] == 10
                || (b[0] == 172 && (16..=31).contains(&b[1]))
                || (b[0] == 192 && b[1] == 168)
                || (b[0] == 169 && b[1] == 254)
        }
        std::net::IpAddr::V6(v6) => {
            let seg = v6.segments();
            (seg[0] & 0xffc0) == 0xfe80 || (seg[0] & 0xfe00) == 0xfc00
        }
    }
}

/// One agent for every request, whatever the method. A scanner on this network is reached over
/// https only with the certificate the user trusted for it (`escl_trust`; they come self-signed,
/// so it cannot be checked the usual way); a host that is not on this network is checked
/// normally. Redirects are not followed: a scanner has no reason to send a
/// request somewhere else, and following one would let it point the program at another host.
fn agent_for(host: &str) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .max_redirects(0)
        .build();
    if is_local_host(host) {
        // A scanner on this network: https is accepted only for the certificate the user trusted
        // for that scanner (`escl_trust`), not for any certificate at all.
        use ureq::unversioned::transport::{Connector, TcpConnector};
        let connector = ().chain(TcpConnector::default()).chain(crate::escl_trust::PinnedTlsConnector);
        return ureq::Agent::with_parts(config, connector, ureq::unversioned::resolver::DefaultResolver::default());
    }
    config.into()
}

/// The host of `url`, without the brackets of an IPv6 address (`[fe80::1]` is `fe80::1`); empty
/// when `url` is not an address.
fn host_of(url: &str) -> String {
    url.parse::<ureq::http::Uri>()
        .ok()
        .and_then(|u| u.host().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_string()))
        .unwrap_or_default()
}

/// Scheme, host and port of `url` (the default port filled in), or `None` if it is not an
/// http(s) address: what two addresses must share to be on the same scanner.
fn origin_of(url: &str) -> Option<(String, String, u16)> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let host = uri.host()?.to_ascii_lowercase();
    let port = uri.port_u16().unwrap_or(if scheme == "https" { 443 } else { 80 });
    Some((scheme, host, port))
}

pub fn get_capabilities(base_url: &str) -> Result<EsclCapabilities, String> {
    let uri = join_url(base_url, "ScannerCapabilities");
    let xml = http_get_text(&uri)?;
    Ok(parse_capabilities(&xml))
}

pub fn test_connection(base_url: &str) -> Result<(bool, String), String> {
    let uri = join_url(base_url, "ScannerStatus");
    match http_get_text(&uri) {
        Ok(xml) => {
            let state = parse_state(&xml).unwrap_or_else(|| "Unknown".to_string());
            Ok((true, format!("Connected - scanner is {state}.")))
        }
        Err(e) => Ok((false, e)),
    }
}

fn join_url(base: &str, segment: &str) -> String {
    if base.ends_with('/') {
        format!("{base}{segment}")
    } else {
        format!("{base}/{segment}")
    }
}

/// What a scanner answered: the status, the headers that matter and the body (cut off at a
/// limit, so a device that never stops cannot fill memory).
struct HttpReply {
    status: u16,
    location: Option<String>,
    content_type: Option<String>,
    body: Vec<u8>,
}

fn request(method: &str, url: &str, body: Option<(&[u8], &str)>, max_body: u64) -> Result<HttpReply, String> {
    if origin_of(url).is_none() {
        return Err(format!("{url} is not an http or https address"));
    }
    let agent = agent_for(&host_of(url));
    let outcome = match (method, body) {
        ("GET", _) => agent.get(url).call(),
        ("DELETE", _) => agent.delete(url).call(),
        ("POST", Some((bytes, content_type))) => agent.post(url).header("Content-Type", content_type).send(bytes),
        _ => return Err(format!("unsupported request {method}")),
    };
    let mut response = outcome.map_err(|e| {
        // A certificate that was refused is not a network fault: say what it is.
        if let Some(pending) = crate::escl_trust::host_port_of_url(url).and_then(|hp| crate::escl_trust::peek_pending(&hp)) {
            return crate::escl_trust::describe(&pending);
        }
        format!("HTTP {method} to {url} failed: {e}")
    })?;
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let reply_location = header("location");
    let reply_type = header("content-type").map(|t| t.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    let status = response.status().as_u16();
    let body = scanmaster_core::limits::read_limited(response.body_mut().as_reader(), max_body).map_err(|e| format!("failed to read response body: {e}"))?;
    Ok(HttpReply { status, location: reply_location, content_type: reply_type, body })
}

fn http_get_text(url: &str) -> Result<String, String> {
    let reply = request("GET", url, None, scanmaster_core::limits::MAX_HTTP_TEXT_BYTES)?;
    if !(200..300).contains(&reply.status) {
        return Err(format!("the scanner answered HTTP {} to {url}", reply.status));
    }
    String::from_utf8(reply.body).map_err(|_| "the scanner's answer was not text".to_string())
}

fn local_name(qname: &str) -> &str {
    qname.rsplit(':').next().unwrap_or(qname)
}

fn decode_text(t: &quick_xml::events::BytesText) -> String {
    t.decode()
        .ok()
        .and_then(|c| quick_xml::escape::unescape(&c).ok().map(|s| s.into_owned()))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn parse_capabilities(xml: &str) -> EsclCapabilities {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut resolutions = Vec::new();
    let mut color_modes = Vec::new();
    let mut in_discrete_resolution = false;
    let mut in_x_resolution = false;
    let mut in_color_mode = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match local_name(&name) {
                    "DiscreteResolution" => in_discrete_resolution = true,
                    "XResolution" if in_discrete_resolution => in_x_resolution = true,
                    "ColorMode" => in_color_mode = true,
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match local_name(&name) {
                    "DiscreteResolution" => in_discrete_resolution = false,
                    "XResolution" => in_x_resolution = false,
                    "ColorMode" => in_color_mode = false,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                let text = decode_text(&t);
                if text.is_empty() {
                    continue;
                }
                if in_x_resolution {
                    if let Ok(dpi) = text.parse::<i32>() {
                        if dpi > 0 && !resolutions.contains(&dpi) {
                            resolutions.push(dpi);
                        }
                    }
                } else if in_color_mode && !color_modes.contains(&text) {
                    color_modes.push(text);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    resolutions.sort_unstable();
    EsclCapabilities { resolutions, color_modes }
}

fn parse_state(xml: &str) -> Option<String> {
    element_text(xml, "State")
}

/// The text of the first element with this local name.
fn element_text(xml: &str, wanted: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_state = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if local_name(&name) == wanted {
                    in_state = true;
                }
            }
            Ok(Event::Text(t)) if in_state => {
                let text = decode_text(&t);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if local_name(&name) == wanted {
                    in_state = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

// ---------------------------------------------------------------------------
// Tiny base64 encoder - avoids pulling in the `base64` crate's dependency
// tree for PowerShell's `-EncodedCommand` alone (the `base64` crate is
// already a workspace dependency elsewhere for unrelated reasons, but this
// keeps the module self-contained and the encode/decode contract obvious).
// ---------------------------------------------------------------------------

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied();
        let b2 = chunk.get(2).copied();

        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1.unwrap_or(0) >> 4)) as usize] as char);
        out.push(match b1 {
            Some(b1) => ALPHABET[(((b1 & 0x0f) << 2) | (b2.unwrap_or(0) >> 6)) as usize] as char,
            None => '=',
        });
        out.push(match b2 {
            Some(b2) => ALPHABET[(b2 & 0x3f) as usize] as char,
            None => '=',
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encode_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn is_local_host_accepts_private_ranges_and_dot_local_rejects_public() {
        assert!(is_local_host("192.168.18.24"));
        assert!(is_local_host("10.0.0.5"));
        assert!(is_local_host("172.20.1.1"));
        assert!(is_local_host("printer.local"));
        assert!(is_local_host("127.0.0.1"));
        assert!(!is_local_host("8.8.8.8"));
        assert!(!is_local_host("example.com"));
    }

    // Real, spec-accurate eSCL ScannerCapabilities shape - the same
    // element/namespace-prefix structure `EsclScanner.cs`'s own working
    // `XDocument` parsing already expects (`scan:`/`pwg:` prefixes,
    // `http://schemas.hp.com/imaging/escl/2011/05/03` default namespace),
    // not fabricated ad hoc. The live device this was cross-checked against
    // (`scan_wia.rs`'s discovered "Pantum M6550NW series") is real, but
    // unreachable from this sandbox's network path - see this module's own
    // doc comment.
    const SAMPLE_CAPABILITIES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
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
</scan:ScannerCapabilities>"#;

    const SAMPLE_STATUS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerStatus xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03"
                     xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <pwg:Version>2.0</pwg:Version>
  <pwg:State>Idle</pwg:State>
</scan:ScannerStatus>"#;

    #[test]
    fn parse_capabilities_extracts_resolutions_and_color_modes_across_namespace_prefixes() {
        let caps = parse_capabilities(SAMPLE_CAPABILITIES_XML);
        assert_eq!(caps.resolutions, vec![75, 300, 600]);
        assert_eq!(caps.color_modes, vec!["BlackAndWhite1", "Grayscale8", "RGB24"]);
    }

    #[test]
    fn parse_state_extracts_state_text_regardless_of_namespace_prefix() {
        assert_eq!(parse_state(SAMPLE_STATUS_XML), Some("Idle".to_string()));
    }
}

// ============================================================================
// eSCL scanning - HTTP POST/GET/DELETE for scan jobs
// ============================================================================

/// Scan options for eSCL
#[derive(Debug, Clone)]
pub struct EsclScanOptions {
    pub dpi: i32,
    pub color_mode: String, // "BlackAndWhite1", "Grayscale8", "RGB24"
    pub source: String,     // "Platen" or "Feeder"
    /// Both sides of each sheet (only with the feeder).
    pub duplex: bool,
}

/// Result of an eSCL scan - raw image bytes
pub struct EsclScanResult {
    pub image_bytes: Vec<u8>,
    pub content_type: String,
}

/// Map color mode to eSCL format
fn map_color_mode(mode: &str) -> &'static str {
    match mode {
        "bw" | "blackandwhite" | "BlackAndWhite1" => "BlackAndWhite1",
        "grayscale" | "gray" | "Grayscale8" => "Grayscale8",
        "color" | "RGB24" => "RGB24",
        _ => "Grayscale8",
    }
}

/// Scans one page: creates the job, fetches its next document, and always deletes the job,
/// also when the fetch failed (a job left behind keeps the scanner busy).
pub fn scan_page(base_url: &str, options: &EsclScanOptions) -> Result<EsclScanResult, String> {
    let job_uri = create_scan_job(base_url, options)?;
    let result = get_scan_image(&job_uri);
    let _ = delete_scan_job(&job_uri);
    result.map(|(image_bytes, content_type)| EsclScanResult { image_bytes, content_type })
}

/// Scans from the feeder in ONE job: the pages come out of `NextDocument` one after another until
/// the scanner answers 404 (no more). Stops early at `max_pages` or when `cancel` is set, and always
/// deletes the job. An error before the first page is an error. After it, the scanner saying it has
/// no more pages (or that the feeder is empty) is the end; a jam, an open cover or a lost
/// connection is a failure that says how many pages were kept.
pub fn scan_job_pages(base_url: &str, options: &EsclScanOptions, max_pages: usize, cancel: &std::sync::atomic::AtomicBool, on_page: &mut dyn FnMut(Vec<u8>)) -> Result<usize, String> {
    let job_uri = create_scan_job(base_url, options)?;
    let mut count = 0;
    let mut busy = 0;
    let outcome = loop {
        if count >= max_pages || cancel.load(std::sync::atomic::Ordering::SeqCst) {
            break Ok(count);
        }
        match get_scan_image(&job_uri) {
            Ok((bytes, _type)) => {
                on_page(bytes);
                count += 1;
                busy = 0;
            }
            // "Busy" from a running job means the next sheet is not ready yet.
            Err(e) if e == PAGE_NOT_READY && busy < BUSY_WAITS_SECONDS.len() => {
                wait_unless_cancelled(BUSY_WAITS_SECONDS[busy], cancel);
                busy += 1;
            }
            Err(e) => {
                let state = adf_state(base_url);
                let fault = state.as_deref().ok().and_then(adf_fault);
                if count == 0 {
                    break Err(fault.map(str::to_string).unwrap_or(e));
                }
                let empty = state.is_ok_and(|s| s == "ScannerAdfEmpty");
                break match fault {
                    Some(words) => Err(crate::scanner::stopped_after(count, words)),
                    None if e == NO_MORE_PAGES || empty => Ok(count),
                    None => Err(crate::scanner::stopped_after(count, &e)),
                };
            }
        }
    };
    let _ = delete_scan_job(&job_uri);
    outcome
}

const NO_MORE_PAGES: &str = "The scanner has no more pages.";
// Not the "busy" of a scanner that is in use (that one is waited for before a scan starts): this is
// a running job whose next sheet is not ready, waited for here.
const PAGE_NOT_READY: &str = "The scanner did not have the next page ready.";
const BUSY_WAITS_SECONDS: [u64; 6] = [1, 2, 3, 3, 3, 3];

fn wait_unless_cancelled(seconds: u64, cancel: &std::sync::atomic::AtomicBool) {
    for _ in 0..seconds * 10 {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The document feeder's state from `ScannerStatus`; empty when the scanner does not give one.
fn adf_state(base_url: &str) -> Result<String, String> {
    let xml = http_get_text(&join_url(base_url, "ScannerStatus"))?;
    Ok(element_text(&xml, "AdfState").unwrap_or_default())
}

/// The feeder states that mean something went wrong, in words.
fn adf_fault(state: &str) -> Option<&'static str> {
    Some(match state {
        "ScannerAdfJam" => "Paper is jammed in the document feeder.",
        "ScannerAdfMispick" => "The document feeder could not pick up a sheet.",
        "ScannerAdfHatchOpen" | "ScannerAdfDoorOpen" => "The document feeder cover is open.",
        "ScannerAdfMultipickDetected" | "ScannerAdfDoublepickDetected" => "The document feeder took two sheets at once.",
        _ => return None,
    })
}

/// Where the scanner says the new job is: the `Location` of its reply, resolved against the
/// scanner's own address. An address on another host is refused: the scanner chooses this value,
/// and it must not be able to send the program somewhere else.
fn resolve_job_location(base_url: &str, location: &str) -> Result<String, String> {
    let location = location.trim();
    if location.is_empty() {
        return Err("The scanner did not say where the scan job is.".to_string());
    }
    let base_origin = origin_of(base_url).ok_or("the scanner's address is not an http or https address")?;
    let (scheme, host, port) = &base_origin;
    let authority = {
        let uri: ureq::http::Uri = base_url.parse().map_err(|_| "the scanner's address cannot be read".to_string())?;
        uri.authority().map(|a| a.as_str().to_string()).unwrap_or_else(|| format!("{host}:{port}"))
    };
    let resolved = if location.contains("://") {
        location.to_string()
    } else if location.starts_with('/') {
        format!("{scheme}://{authority}{location}")
    } else {
        format!("{}/{location}", base_url.trim_end_matches('/'))
    };
    if origin_of(&resolved).as_ref() != Some(&base_origin) {
        return Err(format!("The scanner pointed the scan job at another address ({resolved}); it was not used."));
    }
    Ok(resolved.trim_end_matches('/').to_string())
}

/// POST to the scanner's `ScanJobs` to create a job; the job's address is the reply's `Location`.
fn create_scan_job(base_url: &str, options: &EsclScanOptions) -> Result<String, String> {
    let uri = join_url(base_url, "ScanJobs");
    let body = build_scan_request(options);
    let reply = request("POST", &uri, Some((body.as_bytes(), "text/xml")), scanmaster_core::limits::MAX_HTTP_TEXT_BYTES)?;
    match reply.status {
        201 | 200 | 202 => {}
        503 => return Err("The scanner is busy. Wait for it to finish and try again.".to_string()),
        409 => return Err("The scanner is not ready (it may be in use, out of paper, or have its cover open).".to_string()),
        400 | 415 | 422 => return Err(format!("The scanner would not accept the scan settings (HTTP {}).", reply.status)),
        other => return Err(format!("The scanner refused the scan job (HTTP {other}).")),
    }
    let location = reply.location.ok_or("The scanner accepted the scan but did not say where the job is.")?;
    resolve_job_location(base_url, &location)
}

/// The scan settings, in the shape eSCL asks for: `ScanSettings`, with `Feeder` (not `Adf`) as the
/// automatic document feeder's input source.
fn build_scan_request(options: &EsclScanOptions) -> String {
    let color = map_color_mode(&options.color_mode);
    let source = match options.source.to_ascii_lowercase().as_str() {
        "adf" | "feeder" => "Feeder",
        _ => "Platen",
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScanSettings xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <pwg:Version>2.0</pwg:Version>
  <scan:ColorMode>{color}</scan:ColorMode>
  <scan:XResolution>{dpi}</scan:XResolution>
  <scan:YResolution>{dpi}</scan:YResolution>
  <pwg:InputSource>{source}</pwg:InputSource>
  <pwg:DocumentFormat>image/jpeg</pwg:DocumentFormat>{duplex}
</scan:ScanSettings>"#,
        dpi = options.dpi,
        duplex = if source == "Feeder" && options.duplex { "\n  <scan:Duplex>true</scan:Duplex>" } else { "" },
    )
}

/// GET the next scanned page of the job. Its type is what the scanner says in `Content-Type` (or,
/// failing that, what the bytes are), not a guess from the address.
fn get_scan_image(job_uri: &str) -> Result<(Vec<u8>, String), String> {
    let image_uri = format!("{}/NextDocument", job_uri.trim_end_matches('/'));
    let reply = request("GET", &image_uri, None, scanmaster_core::limits::MAX_HTTP_IMAGE_BYTES)?;
    match reply.status {
        200 => {}
        404 => return Err(NO_MORE_PAGES.to_string()),
        503 => return Err(PAGE_NOT_READY.to_string()),
        other => return Err(format!("The scanner would not give the page (HTTP {other}).")),
    }
    if reply.body.is_empty() {
        return Err("The scanner sent an empty page.".to_string());
    }
    let content_type = match reply.content_type.as_deref() {
        Some(t) if t.starts_with("image/") || t == "application/pdf" => t.to_string(),
        _ => sniff_image_type(&reply.body).to_string(),
    };
    Ok((reply.body, content_type))
}

/// The type of an image from its first bytes.
fn sniff_image_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[b'I', b'I', 42, 0]) || bytes.starts_with(&[b'M', b'M', 0, 42]) {
        "image/tiff"
    } else if bytes.starts_with(b"%PDF") {
        "application/pdf"
    } else {
        "image/jpeg"
    }
}

/// DELETE the scan job to clean up.
fn delete_scan_job(job_uri: &str) -> Result<(), String> {
    let reply = request("DELETE", job_uri.trim_end_matches('/'), None, 64 * 1024)?;
    if (200..300).contains(&reply.status) {
        Ok(())
    } else {
        Err(format!("DELETE scan job failed: HTTP {}", reply.status))
    }
}

#[cfg(test)]
mod acquisition_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// One request the fake scanner received: the method, the path and the body.
    type Seen = Arc<Mutex<Vec<(String, String, String)>>>;

    /// A scanner on this computer. `respond` is given the method and path and returns the status,
    /// extra header lines and the body.
    fn fake_scanner(respond: impl Fn(&str, &str) -> (u16, String, Vec<u8>) + Send + 'static) -> (String, Seen, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}/eSCL", listener.local_addr().unwrap().port());
        listener.set_nonblocking(false).unwrap();
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let seen_in_thread = seen.clone();
        let handle = std::thread::spawn(move || {
            // Serves until a quiet moment: the test's requests come one after another.
            listener.set_nonblocking(true).unwrap();
            let mut idle = 0;
            while idle < 60 {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        idle = 0;
                        stream.set_nonblocking(false).unwrap();
                        let mut data = Vec::new();
                        let mut buf = [0u8; 4096];
                        let header_end = loop {
                            let n = stream.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                break None;
                            }
                            data.extend_from_slice(&buf[..n]);
                            if let Some(p) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                                break Some(p + 4);
                            }
                        };
                        let Some(header_end) = header_end else { continue };
                        let head = String::from_utf8_lossy(&data[..header_end]).to_string();
                        let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        while data.len() < header_end + length {
                            let n = stream.read(&mut buf).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            data.extend_from_slice(&buf[..n]);
                        }
                        let mut first = head.lines().next().unwrap_or("").split(' ');
                        let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                        let body = String::from_utf8_lossy(&data[header_end..]).to_string();
                        seen_in_thread.lock().unwrap().push((method.clone(), path.clone(), body));
                        let (status, extra, reply_body) = respond(&method, &path);
                        let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n", reply_body.len());
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&reply_body);
                    }
                    Err(_) => {
                        idle += 1;
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        });
        (base, seen, handle)
    }

    fn options(source: &str) -> EsclScanOptions {
        EsclScanOptions { dpi: 300, color_mode: "color".into(), source: source.into(), duplex: false }
    }

    fn job_server() -> impl Fn(&str, &str) -> (u16, String, Vec<u8>) + Send + 'static {
        |method, path| match (method, path) {
            ("POST", "/eSCL/ScanJobs") => (201, "Location: /eSCL/ScanJobs/abc-123\r\n".into(), Vec::new()),
            ("GET", "/eSCL/ScanJobs/abc-123/NextDocument") => (200, "Content-Type: image/png\r\n".into(), vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
            ("DELETE", "/eSCL/ScanJobs/abc-123") => (200, String::new(), Vec::new()),
            _ => (404, String::new(), Vec::new()),
        }
    }

    /// A scanner that is in use answers the new job with 503 ("busy"); asked again a moment later it
    /// takes the job. Run the way the Scan window does, with the wait shortened for the test.
    #[test]
    fn a_busy_network_scanner_is_asked_again_and_then_scans() {
        let posts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = posts.clone();
        let normal = job_server();
        let (base, seen, _server) = fake_scanner(move |method, path| {
            if method == "POST" && counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                return (503, String::new(), Vec::new());
            }
            normal(method, path)
        });
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut told = 0;
        let result = crate::scanner::retry_while_busy(&cancel, Duration::from_secs(5), Duration::from_millis(100), &mut |_, _| told += 1, &mut || scan_page(&base, &options("Platen")));
        assert_eq!(result.unwrap().image_bytes, vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
        assert_eq!(told, 2);
        let posts_seen = seen.lock().unwrap().iter().filter(|(m, _, _)| m == "POST").count();
        assert_eq!(posts_seen, 3, "the job was asked for three times");
    }

    /// Real bug this guards against: the job's address was never read from the scanner's reply; it
    /// was made up (`.../ScanJobs/scan1`) when the reply had no `JobUUID` in its body.
    #[test]
    fn the_job_is_at_the_address_the_scanner_gave_in_location() {
        let (base, seen, _server) = fake_scanner(job_server());
        let result = scan_page(&base, &options("Adf")).unwrap();
        assert_eq!(result.image_bytes, vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
        assert_eq!(result.content_type, "image/png", "the scanner's own Content-Type is used");
        let requests = seen.lock().unwrap().clone();
        let steps: Vec<(&str, &str)> = requests.iter().map(|(m, p, _)| (m.as_str(), p.as_str())).collect();
        assert_eq!(steps, vec![("POST", "/eSCL/ScanJobs"), ("GET", "/eSCL/ScanJobs/abc-123/NextDocument"), ("DELETE", "/eSCL/ScanJobs/abc-123")]);
        let body = &requests[0].2;
        assert!(body.contains("ScanSettings") && body.contains("<pwg:InputSource>Feeder</pwg:InputSource>") && body.contains("<scan:XResolution>300</scan:XResolution>"), "{body}");
    }

    #[test]
    fn the_platen_is_the_default_source_and_adf_means_the_feeder() {
        assert!(build_scan_request(&options("Platen")).contains("<pwg:InputSource>Platen</pwg:InputSource>"));
        assert!(build_scan_request(&options("")).contains("<pwg:InputSource>Platen</pwg:InputSource>"));
        assert!(build_scan_request(&options("Feeder")).contains("<pwg:InputSource>Feeder</pwg:InputSource>"));
        assert!(!build_scan_request(&options("Adf")).contains("Adf"));
    }

    /// A feeder that gives `pages` pages and then answers `status`, with the feeder in `adf`.
    fn feeder(pages: usize, status: u16, adf: &'static str) -> impl Fn(&str, &str) -> (u16, String, Vec<u8>) + Send + 'static {
        let given = std::sync::atomic::AtomicUsize::new(0);
        move |method, path| match (method, path) {
            ("POST", "/eSCL/ScanJobs") => (201, "Location: /eSCL/ScanJobs/f\r\n".into(), Vec::new()),
            ("GET", "/eSCL/ScanJobs/f/NextDocument") => {
                if given.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < pages {
                    (200, "Content-Type: image/png\r\n".into(), vec![0x89, b'P', b'N', b'G'])
                } else {
                    (status, String::new(), Vec::new())
                }
            }
            ("GET", "/eSCL/ScannerStatus") => (200, String::new(), format!("<scan:ScannerStatus xmlns:scan=\"s\" xmlns:pwg=\"p\"><pwg:State>Idle</pwg:State><scan:AdfState>{adf}</scan:AdfState></scan:ScannerStatus>").into_bytes()),
            _ => (200, String::new(), Vec::new()),
        }
    }

    fn run_feeder(pages: usize, status: u16, adf: &'static str) -> Result<usize, String> {
        let (base, _seen, _server) = fake_scanner(feeder(pages, status, adf));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        scan_job_pages(&base, &options("Feeder"), 50, &cancel, &mut |_| {})
    }

    #[test]
    fn a_feeder_that_runs_out_is_the_end_but_a_fault_is_reported() {
        assert_eq!(run_feeder(2, 404, "ScannerAdfEmpty"), Ok(2));
        assert_eq!(run_feeder(2, 404, ""), Ok(2));
        assert_eq!(run_feeder(2, 500, "ScannerAdfEmpty"), Ok(2));
        let jam = run_feeder(2, 404, "ScannerAdfJam").unwrap_err();
        assert!(jam.contains("failed after 2 pages") && jam.contains("jammed") && jam.contains("Those pages are kept"), "{jam}");
        let broken = run_feeder(1, 500, "ScannerAdfLoaded").unwrap_err();
        assert!(broken.contains("failed after 1 page:") && broken.contains("HTTP 500"), "{broken}");
        assert!(run_feeder(0, 409, "ScannerAdfJam").unwrap_err().contains("jammed"));
    }

    #[test]
    fn a_page_that_is_not_ready_is_asked_for_again() {
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let (base, _seen, _server) = fake_scanner(move |method, path| match (method, path) {
            ("POST", "/eSCL/ScanJobs") => (201, "Location: /eSCL/ScanJobs/b\r\n".into(), Vec::new()),
            ("GET", "/eSCL/ScanJobs/b/NextDocument") => match asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 | 2 => (200, "Content-Type: image/png\r\n".into(), vec![0x89, b'P', b'N', b'G']),
                1 => (503, String::new(), Vec::new()),
                _ => (404, String::new(), Vec::new()),
            },
            _ => (200, String::new(), Vec::new()),
        });
        let cancel = std::sync::atomic::AtomicBool::new(false);
        assert_eq!(scan_job_pages(&base, &options("Feeder"), 50, &cancel, &mut |_| {}), Ok(2));
    }

    #[test]
    fn a_scanner_that_points_the_job_at_another_host_is_not_followed() {
        let (base, seen, _server) = fake_scanner(|method, path| match (method, path) {
            ("POST", "/eSCL/ScanJobs") => (201, "Location: http://evil.example/eSCL/ScanJobs/x\r\n".into(), Vec::new()),
            _ => (404, String::new(), Vec::new()),
        });
        let error = scan_page(&base, &options("Platen")).err().expect("must be refused");
        assert!(error.contains("another address"), "{error}");
        assert_eq!(seen.lock().unwrap().len(), 1, "nothing but the POST was sent");
    }

    #[test]
    fn a_reply_without_a_location_is_an_error_not_a_made_up_job() {
        let (base, seen, _server) = fake_scanner(|_, _| (201, String::new(), b"<scan:ScanJob/>".to_vec()));
        let error = scan_page(&base, &options("Platen")).err().expect("must be an error");
        assert!(error.contains("did not say where the job is"), "{error}");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_job_is_deleted_even_when_fetching_the_page_fails() {
        let (base, seen, _server) = fake_scanner(|method, path| match (method, path) {
            ("POST", _) => (201, "Location: /eSCL/ScanJobs/j1\r\n".into(), Vec::new()),
            ("GET", _) => (404, String::new(), Vec::new()),
            _ => (200, String::new(), Vec::new()),
        });
        let error = scan_page(&base, &options("Adf")).err().expect("no page");
        assert!(error.contains("no more pages"), "{error}");
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.last().map(|(m, p, _)| (m.as_str(), p.as_str())), Some(("DELETE", "/eSCL/ScanJobs/j1")));
    }

    #[test]
    fn a_busy_scanner_says_so() {
        let (base, _seen, _server) = fake_scanner(|_, _| (503, String::new(), Vec::new()));
        assert!(scan_page(&base, &options("Platen")).err().unwrap().contains("busy"));
    }

    #[test]
    fn the_type_of_a_page_comes_from_the_header_then_the_bytes() {
        assert_eq!(sniff_image_type(&[0x89, b'P', b'N', b'G']), "image/png");
        assert_eq!(sniff_image_type(b"%PDF-1.4"), "application/pdf");
        assert_eq!(sniff_image_type(&[b'I', b'I', 42, 0]), "image/tiff");
        assert_eq!(sniff_image_type(&[0xFF, 0xD8, 0xFF]), "image/jpeg");
    }

    #[test]
    fn addresses_are_read_with_a_real_parser_including_ipv6() {
        assert_eq!(host_of("https://192.168.1.5:443/eSCL"), "192.168.1.5");
        assert_eq!(host_of("http://[fe80::1]:8080/eSCL"), "fe80::1");
        assert_eq!(host_of("not a url"), "");
        assert!(is_local_host(&host_of("http://[fe80::1]:8080/eSCL")), "a link-local IPv6 scanner is on this network");
        assert_eq!(origin_of("https://Scanner.local/eSCL"), Some(("https".into(), "scanner.local".into(), 443)));
        assert_eq!(origin_of("http://10.0.0.2/eSCL"), Some(("http".into(), "10.0.0.2".into(), 80)));
        assert_eq!(origin_of("ftp://10.0.0.2/"), None);
    }

    #[test]
    fn job_locations_are_resolved_against_the_scanner_and_only_there() {
        let base = "https://10.0.0.2:443/eSCL";
        assert_eq!(resolve_job_location(base, "/eSCL/ScanJobs/1").unwrap(), "https://10.0.0.2:443/eSCL/ScanJobs/1");
        assert_eq!(resolve_job_location(base, "ScanJobs/2/").unwrap(), "https://10.0.0.2:443/eSCL/ScanJobs/2");
        assert_eq!(resolve_job_location(base, "https://10.0.0.2/eSCL/ScanJobs/3").unwrap(), "https://10.0.0.2/eSCL/ScanJobs/3");
        assert!(resolve_job_location(base, "https://10.0.0.99/eSCL/ScanJobs/3").is_err(), "another host");
        assert!(resolve_job_location(base, "http://10.0.0.2/eSCL/ScanJobs/3").is_err(), "another scheme");
        assert!(resolve_job_location(base, "").is_err());
    }

    #[test]
    fn the_feeder_is_one_job_with_every_sheet_and_two_sides_when_asked() {
        let served = Arc::new(Mutex::new(0));
        let counter = served.clone();
        let (base, seen, _server) = fake_scanner(move |method, path| match (method, path) {
            ("POST", "/eSCL/ScanJobs") => (201, "Location: /eSCL/ScanJobs/f1
".into(), Vec::new()),
            ("GET", "/eSCL/ScanJobs/f1/NextDocument") => {
                let mut n = counter.lock().unwrap();
                *n += 1;
                if *n <= 3 { (200, "Content-Type: image/png
".into(), vec![0x89, b'P', b'N', b'G', *n as u8]) } else { (404, String::new(), Vec::new()) }
            }
            _ => (200, String::new(), Vec::new()),
        });
        let mut o = options("Feeder");
        o.duplex = true;
        let mut pages = Vec::new();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let n = scan_job_pages(&base, &o, 50, &cancel, &mut |b| pages.push(b)).unwrap();
        assert_eq!((n, pages.len()), (3, 3));
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.iter().filter(|(m, _, _)| m == "POST").count(), 1, "one job for all sheets");
        assert!(requests[0].2.contains("<scan:Duplex>true</scan:Duplex>"));
        assert_eq!(requests.last().map(|(m, _, _)| m.as_str()), Some("DELETE"));
    }
}
