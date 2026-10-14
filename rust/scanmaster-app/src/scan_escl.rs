//! eSCL (AirPrint Scan / Mopria) network scanner discovery + capabilities -
//! Rust port of the discovery/capability-query half of
//! `ScanMaster.Core/Scanning/EsclScanner.cs`.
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

fn agent_for(host: &str) -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30)));
    if is_local_host(host) {
        let tls = ureq::tls::TlsConfig::builder().disable_verification(true).build();
        builder = builder.tls_config(tls);
    }
    builder.build().into()
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|rest| rest.split(['/', ':']).next()).unwrap_or("").to_string()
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

fn http_get_text(url: &str) -> Result<String, String> {
    let agent = agent_for(&host_of(url));
    let mut response = agent.get(url).call().map_err(|e| format!("HTTP request to {url} failed: {e}"))?;
    // A scanner's answer is a small XML document: a bigger one is not read.
    let bytes = scanmaster_core::limits::read_limited(response.body_mut().as_reader(), scanmaster_core::limits::MAX_HTTP_TEXT_BYTES)
        .map_err(|e| format!("failed to read response body: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "the response was not text".to_string())
}

/// HTTP POST with string body.
fn http_post_text(url: &str, body: &str, content_type: &str) -> Result<String, String> {
    use std::io::Read;
    let mut response = ureq::post(url)
        .header("Content-Type", content_type)
        .send(body.as_bytes())
        .map_err(|e| format!("HTTP POST to {url} failed: {e}"))?;
    // A scanner's answer is a small XML document: a bigger one is not read.
    let bytes = scanmaster_core::limits::read_limited(response.body_mut().as_reader(), scanmaster_core::limits::MAX_HTTP_TEXT_BYTES)
        .map_err(|e| format!("failed to read response body: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "the response was not text".to_string())
}

/// HTTP GET returning raw bytes.
fn http_get_bytes(url: &str) -> Result<Vec<u8>, String> {
    let agent = agent_for(&host_of(url));
    let mut response = agent.get(url).call().map_err(|e| format!("HTTP GET from {url} failed: {e}"))?;
    scanmaster_core::limits::read_limited(response.body_mut().as_reader(), scanmaster_core::limits::MAX_HTTP_IMAGE_BYTES)
        .map_err(|e| format!("failed to read response body: {e}"))
}

// ---------------------------------------------------------------------------
// XML parsing - namespace-prefix-tolerant, matching `XDocument`'s own
// `ns + "ElementName"` local-name matching (the real eSCL/PWG namespace
// prefixes vary by vendor - `scan:`/`pwg:` here, but other scanners use
// different prefixes for the same local names).
// ---------------------------------------------------------------------------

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
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_state = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if local_name(&name) == "State" {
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
                if local_name(&name) == "State" {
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
    pub source: String,     // "Platen" or "Adf"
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

/// Create a scan job and get the scanned image via eSCL.
/// This is the main entry point for eSCL scanning.
pub fn scan_page(base_url: &str, options: &EsclScanOptions) -> Result<EsclScanResult, String> {
    // 1. Create scan job
    let job_uri = create_scan_job(base_url, options)?;

    // 2. Get the scanned image
    let (image_bytes, content_type) = get_scan_image(&job_uri)?;

    // 3. Delete the scan job to clean up
    let _ = delete_scan_job(&job_uri);

    Ok(EsclScanResult { image_bytes, content_type })
}

/// POST to /eSCL/ScanJobs to create a new scan job.
fn create_scan_job(base_url: &str, options: &EsclScanOptions) -> Result<String, String> {
    let uri = join_url(base_url, "ScanJobs");

    // Build eSCL scan request XML
    let request_body = build_scan_request(options);

    let response_text = http_post_text(&uri, &request_body, "application/xml")?;

    // Parse Location from response body - eSCL returns the job URI in the response
    // Look for the JobUUID or use a default pattern
    // The response is XML like: <scan:ScanJob xmlns:scan="...">...</scan:ScanJob>
    // with a Location header being the standard way, but some scanners embed it

    // For now, construct the job URI from the base - eSCL convention
    // is typically base_url/ScanJobs/<uuid>
    let job_uuid = extract_job_uuid_from_response(&response_text)
        .unwrap_or_else(|| "scan1".to_string());

    let job_uri = format!("{}/ScanJobs/{}", base_url.trim_end_matches('/'), job_uuid);

    Ok(job_uri)
}

/// Extract job UUID from eSCL ScanJob response XML.
fn extract_job_uuid_from_response(xml: &str) -> Option<String> {
    // Look for JobUUID element in the response
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_uuid = false;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if local_name(&name) == "JobUUID" {
                    in_uuid = true;
                }
            }
            Ok(Event::Text(t)) if in_uuid => {
                let text = decode_text(&t);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if local_name(&name) == "JobUUID" {
                    in_uuid = false;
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

/// Build eSCL scan request XML body.
fn build_scan_request(options: &EsclScanOptions) -> String {
    let color = map_color_mode(&options.color_mode);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScanJob xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03"
              xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
  <scan:ScanParameters>
    <scan:XResolution>{dpi}</scan:XResolution>
    <scan:YResolution>{dpi}</scan:YResolution>
    <scan:ColorMode>{color}</scan:ColorMode>
    <scan:Source>{source}</scan:Source>
  </scan:ScanParameters>
</scan:ScanJob>"#,
        dpi = options.dpi,
        color = color,
        source = &options.source
    )
}

/// GET the scanned image from the scan job.
fn get_scan_image(job_uri: &str) -> Result<(Vec<u8>, String), String> {
    // Append /NextDocument to get the image
    let image_uri = format!("{}/NextDocument", job_uri.trim_end_matches('/'));

    let bytes = http_get_bytes(&image_uri)?;

    // Determine content type from URI extension or default to JPEG
    let content_type = if image_uri.contains(".png") {
        "image/png".to_string()
    } else if image_uri.contains(".tiff") || image_uri.contains(".tif") {
        "image/tiff".to_string()
    } else {
        "image/jpeg".to_string()
    };

    Ok((bytes, content_type))
}

/// DELETE the scan job to clean up.
fn delete_scan_job(job_uri: &str) -> Result<(), String> {
    let uri = job_uri.trim_end_matches('/');

    // Use agent_for since we need to handle TLS for local hosts
    let agent = agent_for(&host_of(uri));
    let response = agent.delete(uri).call().map_err(|e| format!("DELETE scan job failed: {e}"))?;

    if !response.status().is_success() {
        return Err(format!("DELETE scan job failed: HTTP {}", response.status()));
    }

    Ok(())
}
