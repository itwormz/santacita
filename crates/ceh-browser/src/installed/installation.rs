//! Common constraints for locally installed browser executables.
use std::{fs, path::Path};

/// Whether `path` is a snap package or the launcher stub of one (Ubuntu's `chromium-browser` and `firefox`). A snap
/// cannot read the hidden folder the app keeps its browser profile in, so such a browser is never started.
pub fn is_snap_install(path: &Path) -> bool {
    if path.starts_with("/snap")
        || path
            .canonicalize()
            .is_ok_and(|real| real.starts_with("/snap"))
    {
        return true;
    }
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() > 16 * 1024 {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes);
    text.starts_with("#!") && text.contains("/snap/")
}
