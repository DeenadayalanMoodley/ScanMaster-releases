//! Signs the files of a release so ScanMaster will install them.
//!
//!   cargo run -p scanmaster-core --example sign_update -- generate <keyfile>
//!       makes a new signing key (refuses to overwrite one) and prints its public
//!       half as the Rust array to put in `update_trust::UPDATE_PUBLIC_KEY`
//!   cargo run -p scanmaster-core --example sign_update -- public <keyfile>
//!       prints the public key of an existing key file
//!   cargo run -p scanmaster-core --example sign_update -- sign-catalog <keyfile> <catalog.json>  (writes <catalog.json>.sig)
//!   cargo run -p scanmaster-core --example sign_update -- verify-catalog <catalog.json>
//!   cargo run -p scanmaster-core --example sign_update -- file-entry <file> <url> [path]  (a catalog entry's file, with its SHA-256)
//!   cargo run -p scanmaster-core --example sign_update -- export-builtin <out.json>
//!   cargo run -p scanmaster-core --example sign_update -- verify <version> <file>...
//!       checks each `<file>.sig` against the public key built into ScanMaster
//!   cargo run -p scanmaster-core --example sign_update -- sign <keyfile> <version> <file>...
//!       writes `<file>.sig` beside each release file; upload them with the release
//!
//! The key file is the private key: keep it out of the repository and back it up.
//! A release signed with a lost key cannot be installed by the updater, and
//! changing the key needs a release signed with the old one.

use scanmaster_core::update_trust::*;
use std::path::Path;

fn print_public(public: &[u8; 32]) {
    println!("pub const UPDATE_PUBLIC_KEY: [u8; 32] = [");
    for chunk in public.chunks(16) {
        let line: Vec<String> = chunk.iter().map(|b| format!("0x{b:02x}")).collect();
        println!("    {},", line.join(", "));
    }
    println!("];");
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("generate") if args.len() == 2 => {
            let path = Path::new(&args[1]);
            if path.exists() {
                return Err(format!("{} already exists; not overwriting a key", path.display()));
            }
            let (seed, public) = generate_key()?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(path, seed).map_err(|e| e.to_string())?;
            println!("Key written to {}. Back it up; keep it private.", path.display());
            print_public(&public);
            Ok(())
        }
        Some("public") if args.len() == 2 => {
            let seed = std::fs::read_to_string(&args[1]).map_err(|e| e.to_string())?;
            print_public(&public_key_of(&seed)?);
            Ok(())
        }
        Some("sign") if args.len() >= 4 => {
            let seed = std::fs::read_to_string(&args[1]).map_err(|e| format!("could not read the key file: {e}"))?;
            let version = &args[2];
            for file in &args[3..] {
                let path = Path::new(file);
                let sha = sha256_of_file(path)?;
                let signature = sign_statement(&seed, &signed_statement(version, &release_file_name(path, version), &sha))?;
                let out = format!("{file}.sig");
                std::fs::write(&out, signature).map_err(|e| e.to_string())?;
                println!("signed {file} -> {out}");
            }
            Ok(())
        }
        Some("verify") if args.len() >= 3 => {
            // Checks `<file>.sig` against the public key built into ScanMaster.
            let version = &args[1];
            for file in &args[2..] {
                let signature = std::fs::read_to_string(format!("{file}.sig")).map_err(|e| format!("no {file}.sig: {e}"))?;
                verify_file(&UPDATE_PUBLIC_KEY, Path::new(file), version, &signature)?;
                println!("ok: {file} is signed by the release key");
            }
            Ok(())
        }
        Some("sign-catalog") if args.len() == 3 => {
            // Writes `<catalog>.sig` for a catalog.json (see `addon_remote`).
            let seed = std::fs::read_to_string(&args[1]).map_err(|e| format!("could not read the key file: {e}"))?;
            let bytes = std::fs::read(&args[2]).map_err(|e| e.to_string())?;
            let signature = scanmaster_core::addon_remote::sign(&seed, &bytes)?;
            let out = format!("{}.sig", args[2]);
            std::fs::write(&out, signature).map_err(|e| e.to_string())?;
            println!("signed {} -> {out}", args[2]);
            Ok(())
        }
        Some("verify-catalog") if args.len() == 2 => {
            let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
            let signature = std::fs::read_to_string(format!("{}.sig", args[1])).map_err(|e| format!("no signature: {e}"))?;
            let catalog = scanmaster_core::addon_remote::parse_verified(&UPDATE_PUBLIC_KEY, &bytes, &signature)?;
            let refused = catalog.addons.iter().filter_map(|a| scanmaster_core::addon_remote::problem_with(a).map(|p| format!("{}: {p}", a.id))).collect::<Vec<_>>();
            if !refused.is_empty() {
                return Err(format!("signed, but entries are not sound:
{}", refused.join("
")));
            }
            println!("ok: catalog {} with {} add-ons is signed by the release key and sound", catalog.version, catalog.addons.len());
            Ok(())
        }
        Some("file-entry") if args.len() >= 3 => {
            // The JSON of one file of a catalog entry: its path, address and SHA-256.
            let path = Path::new(&args[1]);
            let sha = sha256_of_file(path)?;
            let rel = args.get(3).cloned().unwrap_or_else(|| path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string());
            println!("{{ \"path\": \"{rel}\", \"url\": \"{}\", \"sha256\": \"{sha}\" }}  // {} bytes", args[2], std::fs::metadata(path).map(|m| m.len()).unwrap_or(0));
            Ok(())
        }
        Some("export-builtin") if args.len() == 2 => {
            // The add-ons built into the program as catalog entries, to start a catalog from.
            let addons: Vec<_> = scanmaster_core::addon_catalog::all().iter().filter(|d| d.files.iter().all(|f| f.sha256_hex.is_some())).map(scanmaster_core::addon_remote::export).collect();
            let catalog = scanmaster_core::addon_remote::RemoteCatalog { schema: scanmaster_core::addon_remote::SCHEMA, version: 1, addons };
            std::fs::write(&args[1], serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            println!("wrote {} add-ons to {}", catalog.addons.len(), args[1]);
            Ok(())
        }
        _ => Err("usage: sign_update generate <keyfile> | public <keyfile> | sign <keyfile> <version> <file>... | verify <version> <file>... | sign-catalog <keyfile> <catalog.json> | verify-catalog <catalog.json> | file-entry <file> <url> [path] | export-builtin <out.json>".to_string()),
    }
}
