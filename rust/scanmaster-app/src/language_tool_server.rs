//! Manages a bundled, offline LanguageTool HTTP server (the engine
//! LibreOffice uses) - direct port of
//! `ScanMaster.Core/Grammar/LanguageToolServer.cs`. Launches
//! `tools/jre/bin/java.exe` on `tools/languagetool/languagetool-server.jar`,
//! waits for readiness, reuses the running instance, and kills it on
//! shutdown. Degrades gracefully (`ensure_started` returns `false`) when
//! the bundle or Java is missing. Real subprocess management + real HTTP
//! probing, so this lives in `scanmaster-app` alongside `pandoc.rs`/
//! `chm.rs`'s "shell out to a real external tool" modules.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct LanguageToolServer {
    home_dir: PathBuf,
    proc: Option<Child>,
    port: u16,
}

impl LanguageToolServer {
    pub fn new(home_dir: &Path) -> Self {
        Self { home_dir: home_dir.to_path_buf(), proc: None, port: 0 }
    }

    pub fn java_exe(&self) -> PathBuf {
        self.home_dir.join("tools").join("jre").join("bin").join("java.exe")
    }

    pub fn server_jar(&self) -> PathBuf {
        self.home_dir.join("tools").join("languagetool").join("languagetool-server.jar")
    }

    /// True when the bundled JRE and LanguageTool server jar are present.
    pub fn is_installed(&self) -> bool {
        self.java_exe().is_file() && self.server_jar().is_file()
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v2/check", self.port)
    }

    /// Starts the local server (or reuses a healthy one) and returns `true`
    /// once it answers requests. Returns `false` if the bundle is missing
    /// or it won't start within 40 seconds - direct port of
    /// `EnsureStartedAsync`, synchronous rather than `async`/`await`,
    /// matching this session's non-async `ureq`-based module convention.
    pub fn ensure_started(&mut self, port: u16) -> bool {
        if !self.is_installed() {
            return false;
        }

        if self.port == port {
            if let Some(proc) = &mut self.proc {
                if matches!(proc.try_wait(), Ok(None)) && is_ready(port) {
                    return true;
                }
            }
        }

        self.shutdown();
        self.port = port;

        let server_jar = self.server_jar();
        let Some(working_dir) = server_jar.parent() else { return false };

        let mut cmd = Command::new(self.java_exe());
        crate::ffmpeg::NoWindow::no_window(&mut cmd);
        cmd.arg("-cp")
            .arg(&server_jar)
            .arg("org.languagetool.server.HTTPServer")
            .arg("--port")
            .arg(port.to_string())
            .arg("--allow-origin")
            .arg("*")
            .current_dir(working_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => return false,
        };
        self.proc = Some(child);

        let deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < deadline {
            if let Some(proc) = &mut self.proc {
                if matches!(proc.try_wait(), Ok(Some(_))) {
                    return false; // process already exited
                }
            }
            if is_ready(port) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        false
    }

    pub fn shutdown(&mut self) {
        if let Some(mut proc) = self.proc.take() {
            let _ = proc.kill();
            let _ = proc.wait();
        }
    }
}

impl Drop for LanguageToolServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn is_ready(port: u16) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3))).build().into();
    agent.get(format!("http://127.0.0.1:{port}/v2/languages")).call().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_installed_is_false_when_the_bundle_is_missing() {
        let dir = std::env::temp_dir().join(format!("scanmaster_lt_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let server = LanguageToolServer::new(&dir);
        assert!(!server.is_installed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_started_returns_false_immediately_when_not_installed() {
        let dir = std::env::temp_dir().join(format!("scanmaster_lt_not_installed_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut server = LanguageToolServer::new(&dir);
        assert!(!server.ensure_started(59123));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn java_exe_and_server_jar_paths_match_the_real_expected_layout() {
        let home = Path::new("C:\\ScanMaster");
        let server = LanguageToolServer::new(home);
        assert_eq!(server.java_exe(), home.join("tools").join("jre").join("bin").join("java.exe"));
        assert_eq!(server.server_jar(), home.join("tools").join("languagetool").join("languagetool-server.jar"));
    }

    #[test]
    fn url_reflects_the_started_port() {
        let dir = std::env::temp_dir();
        let mut server = LanguageToolServer::new(&dir);
        server.port = 12345;
        assert_eq!(server.url(), "http://127.0.0.1:12345/v2/check");
    }
}
