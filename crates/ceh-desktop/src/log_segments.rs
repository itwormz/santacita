use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// A closed segment is published before its source is reused.
pub(crate) fn append(path: &Path, bytes: &[u8], limit: u64) -> io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    if let Ok(metadata) = path.metadata()
        && metadata.len() > 0
        && metadata.len().saturating_add(bytes.len() as u64) > limit
    {
        rotate(path)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

pub(crate) fn closed(path: &Path) -> Vec<PathBuf> {
    let Some(parent) = path.parent() else { return Vec::new() };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else { return Vec::new() };
    let prefix = format!("{name}.");
    let mut files: Vec<_> = fs::read_dir(parent)
        .into_iter().flatten().filter_map(Result::ok)
        .filter(|entry| {
            entry.file_name().to_str().and_then(|value| value.strip_prefix(&prefix))
                .and_then(|value| value.strip_suffix(".zip"))
                .is_some_and(|number| number.len() == 20 && number.bytes().all(|byte| byte.is_ascii_digit()))
        })
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

fn rotate(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let name = path.file_name().and_then(|name| name.to_str()).ok_or(io::ErrorKind::InvalidInput)?;
    let number = closed(path).last().and_then(|last| {
        let file = last.file_name()?.to_str()?;
        file.strip_suffix(".zip")?.rsplit('.').next()?.parse::<u64>().ok()
    }).unwrap_or(0).checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    let mut zip = zip::ZipWriter::new(temporary.as_file_mut());
    zip.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated))?;
    io::copy(&mut File::open(path)?, &mut zip)?;
    zip.finish()?.sync_all()?;
    temporary.persist_noclobber(parent.join(format!("{name}.{number:020}.zip")))?;
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn segments_and_active_file_reconstruct_the_whole_run_in_order() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.jsonl");
        let text: String = (0..2_000).map(|id| format!("{{\"id\":{id}}}\n")).collect();
        for row in text.split_inclusive('\n') {
            append(&path, row.as_bytes(), 4096).unwrap();
        }
        let mut reconstructed = String::new();
        let segments = closed(&path);
        assert!(segments.len() > 1);
        for segment in segments {
            let mut archive = zip::ZipArchive::new(File::open(segment).unwrap()).unwrap();
            archive.by_index(0).unwrap().read_to_string(&mut reconstructed).unwrap();
        }
        File::open(path).unwrap().read_to_string(&mut reconstructed).unwrap();
        assert_eq!(reconstructed, text);
    }
}
