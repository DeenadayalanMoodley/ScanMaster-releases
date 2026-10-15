//! Trust for network scanners that use a self-signed certificate (audit F18).
//!
//! A scanner on the local network almost always presents a certificate no authority has
//! signed, so it cannot be checked the usual way. Accepting any certificate (what was done
//! before) lets anyone on the network pose as the scanner. This does what SSH does instead:
//!
//! * the first time a scanner is used, its certificate's fingerprint (SHA-256) is shown and
//!   the user decides whether to trust it;
//! * a trusted scanner's fingerprint is remembered, and only that certificate is accepted
//!   from then on (the handshake's signature is checked too, so the certificate cannot just
//!   be copied by someone who does not have its key);
//! * a certificate that differs from the remembered one is refused and the user is told.
//!
//! Only `https` to a local address goes through here; other addresses are checked normally,
//! and `http` has no certificate. Nothing here talks to the user: a refused connection leaves
//! the details in [`take_pending`], and the window that was waiting asks.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::{ClientConfig, ClientConnection, SignatureScheme, StreamOwned, ALL_VERSIONS};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport, TransportAdapter,
};
use ureq::Error;

/// Preference holding the trusted certificates, one `host:port=fingerprint` per line.
const PINS_KEY: &str = "scan.escl_pins";

/// A refused certificate, waiting for the user to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCertificate {
    /// `host:port` of the scanner.
    pub host_port: String,
    /// SHA-256 of the certificate it presented, lower-case hex.
    pub fingerprint: String,
    /// The fingerprint trusted before, when the scanner's certificate has changed.
    pub changed_from: Option<String>,
}

static PENDING: Mutex<Option<PendingCertificate>> = Mutex::new(None);
/// Pins used instead of the preferences database (tests).
static PINS_OVERRIDE: Mutex<Option<BTreeMap<String, String>>> = Mutex::new(None);

/// The certificate that was last refused, if the user has not been told yet.
pub fn take_pending() -> Option<PendingCertificate> {
    PENDING.lock().ok().and_then(|mut p| p.take())
}

pub fn peek_pending(host_port: &str) -> Option<PendingCertificate> {
    PENDING.lock().ok().and_then(|p| p.clone()).filter(|c| c.host_port == host_port)
}

fn record_pending(c: PendingCertificate) {
    if let Ok(mut p) = PENDING.lock() {
        *p = Some(c);
    }
}

/// The key a scanner is remembered by: `host:port`, an IPv6 address in brackets.
pub fn host_port(host: &str, port: u16) -> String {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }.to_ascii_lowercase()
}

/// The same key for a request address, if it is an https one.
pub fn host_port_of_url(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    if uri.scheme_str()?.to_ascii_lowercase() != "https" {
        return None;
    }
    Some(host_port(uri.host()?, uri.port_u16().unwrap_or(443)))
}

/// `AB:CD:..` for reading out and comparing by eye.
pub fn display_fingerprint(hex: &str) -> String {
    hex.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).to_ascii_uppercase()).collect::<Vec<_>>().join(":")
}

fn parse_pins(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
        .filter(|(k, v)| !k.is_empty() && v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect()
}

fn format_pins(pins: &BTreeMap<String, String>) -> String {
    pins.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

fn load_pins() -> BTreeMap<String, String> {
    if let Some(p) = PINS_OVERRIDE.lock().ok().and_then(|p| p.clone()) {
        return p;
    }
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(PINS_KEY)).map(|t| parse_pins(&t)).unwrap_or_default()
}

fn save_pins(pins: &BTreeMap<String, String>) -> Result<(), String> {
    if let Ok(mut o) = PINS_OVERRIDE.lock() {
        if o.is_some() {
            *o = Some(pins.clone());
            return Ok(());
        }
    }
    let db = crate::preferences_db_for_dialogs().ok_or("The settings are not available.")?;
    db.set_setting(PINS_KEY, &format_pins(pins)).map_err(|e| e.to_string())
}

/// The fingerprint trusted for a scanner, if any.
pub fn pinned(host_port: &str) -> Option<String> {
    load_pins().get(&host_port.to_ascii_lowercase()).cloned()
}

/// Remembers `fingerprint` as the scanner's certificate.
pub fn trust(host_port: &str, fingerprint: &str) -> Result<(), String> {
    let mut pins = load_pins();
    pins.insert(host_port.to_ascii_lowercase(), fingerprint.to_ascii_lowercase());
    save_pins(&pins)
}

/// The words for a refused certificate, for an error message.
pub fn describe(c: &PendingCertificate) -> String {
    match &c.changed_from {
        None => format!(
            "The scanner at {} uses a certificate Scan Master has not seen before (fingerprint {}). If you recognise this scanner, trust it and try again.",
            c.host_port,
            display_fingerprint(&c.fingerprint)
        ),
        Some(old) => format!(
            "The certificate of the scanner at {} has changed since you trusted it (it was {}, it is now {}). This can be a different device, or someone on your network pretending to be the scanner.",
            c.host_port,
            display_fingerprint(old),
            display_fingerprint(&c.fingerprint)
        ),
    }
}

/// If a scanner's certificate was just refused, asks the user whether to trust it (the default
/// answer is No) and remembers it on Yes. Returns whether a certificate was trusted now, so the
/// caller can say "try again". Call from the window that was waiting on the scanner.
pub fn offer_trust(owner: windows::Win32::Foundation::HWND) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO};
    let Some(c) = take_pending() else { return false };
    let (title, text) = match &c.changed_from {
        None => (
            "Trust this scanner?",
            format!(
                "Scan Master has not seen the certificate of the scanner at {} before.\n\nFingerprint: {}\n\nIf you recognise this scanner, choose Yes to trust it. Choose No if you do not.",
                c.host_port,
                display_fingerprint(&c.fingerprint)
            ),
        ),
        Some(old) => (
            "The scanner's certificate has changed",
            format!(
                "The certificate of the scanner at {} is not the one you trusted.\n\nTrusted before: {}\nNow presented: {}\n\nThis can happen if the scanner was reset or replaced. It can also mean someone on your network is pretending to be the scanner. Trust the new certificate only if you know why it changed.\n\nTrust the new certificate?",
                c.host_port,
                display_fingerprint(old),
                display_fingerprint(&c.fingerprint)
            ),
        ),
    };
    let text_w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let answer = unsafe { MessageBoxW(Some(owner), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) };
    if answer != IDYES {
        return false;
    }
    match trust(&c.host_port, &c.fingerprint) {
        Ok(()) => {
            scanmaster_core::logging::log_info("Scan", &format!("trusted the certificate of {} ({})", c.host_port, c.fingerprint));
            true
        }
        Err(e) => {
            scanmaster_core::logging::log_warn("Scan", &format!("could not remember the certificate of {}: {e}", c.host_port));
            false
        }
    }
}

/// Accepts exactly one certificate: the one remembered for this scanner.
#[derive(Debug)]
struct PinVerifier {
    host_port: String,
    pinned: Option<String>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fingerprint = scanmaster_core::download_verify::sha256_hex_bytes(end_entity.as_ref());
        match &self.pinned {
            Some(p) if *p == fingerprint => Ok(ServerCertVerified::assertion()),
            other => {
                record_pending(PendingCertificate { host_port: self.host_port.clone(), fingerprint, changed_from: other.clone() });
                Err(rustls::Error::General(if other.is_some() { "the scanner's certificate has changed" } else { "the scanner's certificate is not trusted yet" }.to_string()))
            }
        }
    }

    // The signature over the handshake is checked for real: without it a copied certificate
    // would pass without its owner's key.
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &rustls::DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Wraps a connection in TLS that accepts only the remembered certificate of that scanner.
#[derive(Default)]
pub struct PinnedTlsConnector;

impl fmt::Debug for PinnedTlsConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedTlsConnector").finish()
    }
}

impl<In: Transport> Connector<In> for PinnedTlsConnector {
    type Out = Either<In, PinnedTransport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, Error> {
        let Some(transport) = chained else {
            return Err(Error::Tls("the secure connection needs a connection to wrap"));
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let authority = details.uri.authority().ok_or(Error::Tls("the scanner's address has no host"))?;
        let host = authority.host().trim_start_matches('[').trim_end_matches(']').to_string();
        let port = authority.port_u16().unwrap_or(443);
        let host_port = host_port(&host, port);

        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = Arc::new(PinVerifier { host_port: host_port.clone(), pinned: pinned(&host_port), provider: provider.clone() });
        let mut config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(ALL_VERSIONS)
            .map_err(|_| Error::Tls("no usable TLS version"))?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        config.enable_sni = false; // an address, not a name, is what a scanner is reached by
        let name = ServerName::try_from(host).map_err(|_| Error::Tls("the scanner's address is not valid"))?;
        let conn = ClientConnection::new(Arc::new(config), name)?;
        let stream = StreamOwned { conn, sock: TransportAdapter::new(transport.boxed()) };
        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
        Ok(Some(Either::B(PinnedTransport { buffers, stream })))
    }
}

pub struct PinnedTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for PinnedTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedTransport").finish()
    }
}

impl Transport for PinnedTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_round_trip_and_ignore_damaged_lines() {
        let fp = "ab".repeat(32);
        let mut pins = BTreeMap::new();
        pins.insert("192.168.1.5:443".to_string(), fp.clone());
        let text = format!("{}garbage\nnofingerprint=abc\n=\n", format_pins(&pins));
        assert_eq!(parse_pins(&text), pins);
    }

    #[test]
    fn a_fingerprint_is_shown_in_pairs() {
        assert_eq!(display_fingerprint("abcdef01"), "AB:CD:EF:01");
    }

    // Two self-signed certificates for a scanner called "scanner-a.test" / "scanner-b.test"
    // (made once with openssl, valid for 100 years) and their keys, as base64 DER.
    const CERT_A: &str = "MIIBVzCB/aADAgECAhRI0Y+Rcxn+dET3hqkrCk6WP5sPADAKBggqhkjOPQQDAjAZMRcwFQYDVQQDDA5zY2FubmVyLWEudGVzdDAgFw0yNjEwMTUxODM2MDFaGA8yMTI2MDkyMTE4MzYwMVowGTEXMBUGA1UEAwwOc2Nhbm5lci1hLnRlc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASA/7KBHHCXuVauh+ck5g0uzQNFg70CupdqUIqWUII4sfBYyjL9rJ+M6Ouwheq/rP8jQSLCCZL388DUt1VRvp7toyEwHzAdBgNVHQ4EFgQUjzpHve+fm9/1NQGB3MkiKSp9YOAwCgYIKoZIzj0EAwIDSQAwRgIhAIMIF8f9rPlkAtwqU0xj1XnNV39FYgYCxTdncZrAQ9FrAiEAg14Zhz2hP3P7BsArAb6q5FvYwL93fxL1bycPL+WUfmo=";
    const KEY_A: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgkLagOTaeyOZH94toyDxuiiLlsD4W7tiwmgWh4Rs06jOhRANCAASA/7KBHHCXuVauh+ck5g0uzQNFg70CupdqUIqWUII4sfBYyjL9rJ+M6Ouwheq/rP8jQSLCCZL388DUt1VRvp7t";
    const CERT_B: &str = "MIIBVjCB/aADAgECAhQOIe3HKtj8KO7XsDZFxHf8kuv6JjAKBggqhkjOPQQDAjAZMRcwFQYDVQQDDA5zY2FubmVyLWIudGVzdDAgFw0yNjEwMTUxODM2MDFaGA8yMTI2MDkyMTE4MzYwMVowGTEXMBUGA1UEAwwOc2Nhbm5lci1iLnRlc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAT2uBasanEk/rpGgH6x+SO4pZbM9eaOr/V8MhVAkH4D8BWiUKBas2IAtcVUPfn1/GWkipDAMcHWCFQit2q72KfkoyEwHzAdBgNVHQ4EFgQUkWzF8vFlR7togmVOQCmgRH78WG8wCgYIKoZIzj0EAwIDSAAwRQIgL4vrnR0WyUdI9telTdywYWDJKGcCeyCYFH45+moZr44CIQC9GviiS1iAtsVda975NHX/o5RT0O9yhuhkOUNlzoIqlw==";
    const KEY_B: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgNgNrJIpSFO86z2PnGFS3A4OE4+Hc1CvF0q3XpZvkoiehRANCAAT2uBasanEk/rpGgH6x+SO4pZbM9eaOr/V8MhVAkH4D8BWiUKBas2IAtcVUPfn1/GWkipDAMcHWCFQit2q72Kfk";
    const STATUS_XML: &str = r#"<?xml version="1.0"?><scan:ScannerStatus xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm"><pwg:State>Idle</pwg:State></scan:ScannerStatus>"#;

    /// Tests share the process-wide pins, so they take turns.
    static TURN: Mutex<()> = Mutex::new(());

    fn der(b64: &str) -> Vec<u8> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(b64).unwrap()
    }

    /// An https scanner on this computer presenting the given certificate; answers every request
    /// with the status document. Returns its eSCL address and the certificate's fingerprint.
    fn https_scanner(cert: &str, key: &str) -> (String, String) {
        use rustls::pki_types::PrivatePkcs8KeyDer;
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(provider)
                .with_protocol_versions(ALL_VERSIONS)
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![CertificateDer::from(der(cert))], PrivatePkcs8KeyDer::from(der(key)).into())
                .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let mut idle = 0;
            while idle < 100 {
                match listener.accept() {
                    Ok((sock, _)) => {
                        idle = 0;
                        sock.set_nonblocking(false).unwrap();
                        sock.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
                        let Ok(conn) = rustls::ServerConnection::new(config.clone()) else { continue };
                        let mut stream = StreamOwned::new(conn, sock);
                        let mut data = Vec::new();
                        let mut buf = [0u8; 2048];
                        while !data.windows(4).any(|w| w == b"

") {
                            match stream.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => data.extend_from_slice(&buf[..n]),
                            }
                        }
                        let reply = format!("HTTP/1.1 200 OK
Content-Type: text/xml
Content-Length: {}
Connection: close

{STATUS_XML}", STATUS_XML.len());
                        let _ = stream.write_all(reply.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(_) => {
                        idle += 1;
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            }
        });
        (format!("https://127.0.0.1:{port}/eSCL"), scanmaster_core::download_verify::sha256_hex_bytes(&der(cert)))
    }

    fn with_empty_pins() -> std::sync::MutexGuard<'static, ()> {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        *PINS_OVERRIDE.lock().unwrap() = Some(BTreeMap::new());
        let _ = take_pending();
        turn
    }

    fn host_port_of(base: &str) -> String {
        host_port_of_url(base).unwrap()
    }

    /// F18: a scanner nobody has trusted is refused, and the user is given what they need to decide.
    #[test]
    fn a_scanner_that_has_not_been_trusted_is_refused_with_its_fingerprint() {
        let _turn = with_empty_pins();
        let (base, fingerprint) = https_scanner(CERT_A, KEY_A);
        let (ok, message) = crate::scan_escl::test_connection(&base).unwrap();
        assert!(!ok);
        assert!(message.contains("not seen before"), "{message}");
        assert!(message.contains(&display_fingerprint(&fingerprint)), "{message}");
        let pending = take_pending().expect("the refusal is left for the window to ask about");
        assert_eq!(pending, PendingCertificate { host_port: host_port_of(&base), fingerprint, changed_from: None });
    }

    /// F18: once trusted, that certificate - and only it - is accepted.
    #[test]
    fn a_trusted_scanner_connects() {
        let _turn = with_empty_pins();
        let (base, fingerprint) = https_scanner(CERT_A, KEY_A);
        trust(&host_port_of(&base), &fingerprint).unwrap();
        let (ok, message) = crate::scan_escl::test_connection(&base).unwrap();
        assert!(ok, "{message}");
        assert!(take_pending().is_none());
    }

    /// F18: a different certificate from the one trusted is refused and reported as a change.
    #[test]
    fn a_scanner_whose_certificate_changed_is_refused() {
        let _turn = with_empty_pins();
        let (base, fingerprint_b) = https_scanner(CERT_B, KEY_B);
        let trusted_a = scanmaster_core::download_verify::sha256_hex_bytes(&der(CERT_A));
        trust(&host_port_of(&base), &trusted_a).unwrap();
        let (ok, message) = crate::scan_escl::test_connection(&base).unwrap();
        assert!(!ok);
        assert!(message.contains("has changed"), "{message}");
        let pending = take_pending().unwrap();
        assert_eq!(pending.changed_from.as_deref(), Some(trusted_a.as_str()));
        assert_eq!(pending.fingerprint, fingerprint_b);
    }

    /// Trusting one scanner says nothing about another on the same address and a different port.
    #[test]
    fn trust_belongs_to_one_host_and_port() {
        let _turn = with_empty_pins();
        let (base1, fp1) = https_scanner(CERT_A, KEY_A);
        let (base2, _fp2) = https_scanner(CERT_A, KEY_A);
        trust(&host_port_of(&base1), &fp1).unwrap();
        assert!(crate::scan_escl::test_connection(&base1).unwrap().0);
        assert!(!crate::scan_escl::test_connection(&base2).unwrap().0, "the second scanner was never trusted");
    }
}
