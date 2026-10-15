//! Signs the files of a release so ScanMaster will install them.
//!
//!   cargo run -p scanmaster-core --example sign_update -- generate <keyfile>
//!       makes a new signing key (refuses to overwrite one) and prints its public
//!       half as the Rust array to put in `update_trust::UPDATE_PUBLIC_KEY`
//!   cargo run -p scanmaster-core --example sign_update -- public <keyfile>
//!       prints the public key of an existing key file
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
        _ => Err("usage: sign_update generate <keyfile> | public <keyfile> | sign <keyfile> <version> <file>... | verify <version> <file>...".to_string()),
    }
}
