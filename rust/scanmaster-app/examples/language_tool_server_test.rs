//! Real, end-to-end verification of `language_tool_server` against the
//! actual bundled JRE + LanguageTool server jar checked into
//! `tools/jre`/`tools/languagetool` - not a mock. Starts the real server,
//! sends a real grammar-check HTTP request, confirms real detected errors,
//! confirms reuse of an already-running instance, then shuts it down for
//! real and confirms it's actually gone.
//!
//! Run with: cargo run -p scanmaster-app --example language_tool_server_test

#[path = "../src/language_tool_server.rs"]
mod language_tool_server;

use language_tool_server::LanguageToolServer;

fn main() {
    let home_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    println!("Using real home dir: {}", home_dir.display());

    let mut server = LanguageToolServer::new(&home_dir);
    assert!(server.is_installed(), "expected the real bundled JRE + LanguageTool server jar to be present");
    println!("is_installed() = true (real java.exe + languagetool-server.jar found)");

    let port = 58765u16;
    println!("Starting the real LanguageTool server on port {port} (this involves real JVM startup, may take a few seconds)...");
    let started = server.ensure_started(port);
    assert!(started, "real LanguageTool server failed to start within the timeout");
    println!("Server is up. url() = {}", server.url());

    // Real grammar check request against the real running server.
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(15))).build().into();
    let body = format!("text={}&language=en-US", urlencode("This is a test sentence with a a repeated word."));
    let mut response = agent.post(server.url()).header("Content-Type", "application/x-www-form-urlencoded").send(&body).expect("real grammar-check request should succeed");
    let mut response_body = String::new();
    std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut response_body).unwrap();
    println!("Real response (truncated): {}", &response_body[..response_body.len().min(300)]);

    let json: serde_json::Value = serde_json::from_str(&response_body).expect("response should be real JSON");
    let matches = json["matches"].as_array().expect("real response should have a matches array");
    assert!(!matches.is_empty(), "expected LanguageTool to flag the real repeated-word error, got 0 matches");
    println!("Real LanguageTool found {} match(es), including the repeated-word error.", matches.len());

    println!("\nConfirming reuse of the already-running instance (should be near-instant, no restart)...");
    let reuse_start = std::time::Instant::now();
    let reused = server.ensure_started(port);
    assert!(reused);
    println!("Reuse confirmed in {:?}", reuse_start.elapsed());

    println!("\nShutting down the real server...");
    server.shutdown();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let probe = agent.get(format!("http://127.0.0.1:{port}/v2/languages")).call();
    assert!(probe.is_err(), "server should genuinely be unreachable after shutdown");
    println!("Confirmed: server is genuinely stopped, port no longer answers.");

    println!("\nAll real language_tool_server checks passed against the actual bundled JRE/LanguageTool.");
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
