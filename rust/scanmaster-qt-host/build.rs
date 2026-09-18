// Points cargo at the pre-built ScanMaster.Editor.QtHost import lib.
// The shim is built out-of-band by native/qt_host/build.ps1 - we do
// NOT run cmake from cargo here (Qt configure is slow and needs the
// MSVC env). Set QT_HOST_LIB_DIR to override the default location.
use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=QT_HOST_LIB_DIR");

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // Default: <workspace>/../native/qt_host/build (matches build.ps1).
    let default_dir = manifest
        .parent()               // rust/
        .and_then(|p| p.parent()) // ScanMaster/
        .map(|p| p.join("native").join("qt_host").join("build"))
        .expect("cannot resolve workspace root");

    let lib_dir = env::var("QT_HOST_LIB_DIR")
        .map(PathBuf::from)
        .unwrap_or(default_dir);

    // libloading path — we don't link at compile time. The DLL name is
    // reported to the Rust layer via SHIM_DLL_NAME below.
    println!("cargo:rustc-env=SMQH_DEFAULT_LIB_DIR={}", lib_dir.display());
}
