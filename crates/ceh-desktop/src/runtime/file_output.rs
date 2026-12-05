//! Shared filesystem boundary for desktop exports and local resources.
use std::path::Path;

/// Atomically write a desktop-owned output or the destination selected by a native Save dialog.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), &'static str> {
    use std::io::Write;
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err("export_failed");
    }
    let parent = path.parent().ok_or("export_failed")?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| "export_failed")?;
    file.write_all(bytes).map_err(|_| "export_failed")?;
    file.as_file().sync_all().map_err(|_| "export_failed")?;
    file.persist(path).map_err(|_| "export_failed")?;
    Ok(())
}
