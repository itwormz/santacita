//! Shared repository identity and digest rules for verified releases.
use std::io::Read;

pub const REPOSITORIES: [&str; 2] = [
    "https://github.com/itwormz/santacita",
    "https://github.com/itwormz/extranjeria-cita-helper",
];
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    Invalid,
    Network,
    Cancelled,
}

/// Lower-case hex SHA-256 of a file, read in chunks (sha2 0.11 no longer implements `io::Write`).
pub(crate) fn file_sha256(path: &std::path::Path) -> Result<String, UpdateError> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).map_err(|_| UpdateError::Invalid)?;
    let (mut hash, mut buffer) = (Sha256::new(), vec![0u8; 64 * 1024]);
    loop {
        let read = file.read(&mut buffer).map_err(|_| UpdateError::Invalid)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(hex::encode(hash.finalize()))
}
