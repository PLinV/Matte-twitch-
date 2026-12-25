//! The small files the app keeps in its folder.

use std::path::Path;

/// Write `path` whole or not at all: the box may lose its power meanwhile.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
