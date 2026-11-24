//! Opening PDFs that are encrypted.
//!
//! A PDF can be locked in two ways. With only an *owner* password it opens for anyone with no password, and the
//! file asks readers to refuse some things (copying, access by assistive technology). With a *user* password it
//! cannot be opened at all without that password. ScanMaster reads the first kind as a screen reader must (the
//! file's own empty password opens it) and asks for the password of the second; it never tries to guess or break a
//! password.
//!
//! `unlock` returns the same document with the encryption taken off, in memory, so the text reader, the page
//! renderer (Windows' own renders neither AES-256 files nor files with a password) and the cloud and Docling
//! readers all get an ordinary PDF. Nothing is written to disk.

/// Why a PDF could not be unlocked.
#[derive(Debug, PartialEq, Eq)]
pub enum LockError {
    /// It is locked with a password to open; none was given.
    NeedsPassword,
    /// A password was given and it is not the one.
    WrongPassword,
    /// The file could not be read or rewritten.
    Other(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::NeedsPassword => write!(f, "This PDF needs a password to open."),
            LockError::WrongPassword => write!(f, "That password does not open this PDF."),
            LockError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// Whether `bytes` is an encrypted PDF.
pub fn is_encrypted(bytes: &[u8]) -> bool {
    // The trailer names the encryption dictionary; lopdf drops that when it opens a file with the empty password.
    bytes.windows(8).any(|w| w == b"/Encrypt")
}

fn load(bytes: &[u8]) -> Option<lopdf::Document> {
    std::panic::catch_unwind(|| lopdf::Document::load_mem(bytes)).ok().and_then(|r| r.ok())
}

/// `bytes` as a PDF with no encryption: unchanged when it has none, otherwise decrypted with `password` (empty
/// opens a file that only has an owner password).
pub fn unlock(bytes: &[u8], password: &str) -> Result<Vec<u8>, LockError> {
    if !is_encrypted(bytes) {
        return Ok(bytes.to_vec());
    }
    let options = lopdf::LoadOptions::with_password(password);
    let loaded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lopdf::Document::load_mem_with_options(bytes, options)));
    let wrong = || if password.is_empty() { LockError::NeedsPassword } else { LockError::WrongPassword };
    let mut doc = match loaded {
        Ok(Ok(doc)) => doc,
        Ok(Err(lopdf::Error::InvalidPassword | lopdf::Error::Decryption(lopdf::encryption::DecryptionError::IncorrectPassword))) => return Err(wrong()),
        // Something else is wrong with the file: leave it to the readers to say what.
        Ok(Err(_)) => return Ok(bytes.to_vec()),
        Err(_) => return Ok(bytes.to_vec()),
    };
    if doc.is_encrypted() {
        // Opened but not decrypted (the password was not the one at load time).
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.decrypt(password))) {
            Ok(Ok(())) => {}
            Ok(Err(lopdf::Error::InvalidPassword | lopdf::Error::Decryption(lopdf::encryption::DecryptionError::IncorrectPassword))) => return Err(wrong()),
            Ok(Err(e)) => return Err(LockError::Other(format!("This PDF's protection could not be removed: {e}"))),
            Err(_) => return Err(LockError::Other("This PDF's protection could not be read.".into())),
        }
    }
    // The objects are plain now: the file must not say any more that they are not.
    doc.trailer.remove(b"Encrypt");
    doc.encryption_state = None;
    let mut out = Vec::with_capacity(bytes.len());
    doc.save_to(&mut out).map_err(|e| LockError::Other(format!("The unlocked PDF could not be made: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_that_is_not_encrypted_is_left_alone() {
        let mut doc = lopdf::Document::with_version("1.5");
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        assert!(!is_encrypted(&bytes));
        assert_eq!(unlock(&bytes, "").unwrap(), bytes);
        // Garbage is passed on for the readers to complain about.
        assert_eq!(unlock(b"not a pdf", "").unwrap(), b"not a pdf");
    }
}


#[cfg(test)]
mod fixture_tests {
    use super::*;

    // Made with pypdf from a two page document: a user password "secret" (to open) or only an owner password with
    // every permission refused (no copying, no assistive technology), in the encryptions a PDF can have.
    const USER_AES256: &[u8] = include_bytes!("../tests/fixtures/pdf/user_password_aes256.pdf");
    const USER_RC4: &[u8] = include_bytes!("../tests/fixtures/pdf/user_password_rc4.pdf");
    const OWNER_AES256: &[u8] = include_bytes!("../tests/fixtures/pdf/owner_restricted_aes256.pdf");
    const OWNER_RC4: &[u8] = include_bytes!("../tests/fixtures/pdf/owner_restricted_rc4.pdf");

    fn reads(bytes: &[u8]) -> bool {
        let doc = lopdf::Document::load_mem(bytes).unwrap();
        let text = pdf_extract::extract_text_from_mem(bytes).unwrap_or_default();
        !doc.is_encrypted() && doc.get_pages().len() == 2 && text.contains("quick brown fox") && !is_encrypted(bytes)
    }

    #[test]
    fn a_file_that_only_forbids_copying_opens_with_no_password_and_reads() {
        for file in [OWNER_AES256, OWNER_RC4] {
            assert!(is_encrypted(file));
            assert!(reads(&unlock(file, "").unwrap()));
        }
    }

    #[test]
    fn a_file_with_a_password_asks_for_it_and_opens_with_the_right_one() {
        for file in [USER_AES256, USER_RC4] {
            assert!(is_encrypted(file));
            assert_eq!(unlock(file, ""), Err(LockError::NeedsPassword));
            assert_eq!(unlock(file, "nope"), Err(LockError::WrongPassword));
            assert!(reads(&unlock(file, "secret").unwrap()));
        }
    }
}

