//! Japanese, Korean and Chinese titles and names: the design system's fonts
//! (Inter, Space Grotesk) don't have them, the box's Noto Sans CJK does.
//! Matte lends its fonts folder to apps as `MATTE_FONT_DIR`; on a Matte
//! that doesn't, nothing changes. What `matte_app::fonts` does for apps
//! built on `matte-app`.
//!
//! The font is 16 MB: mapped from its file, shared with the shell's, and
//! only the parts drawn are read.

use slint::fontique_012::{fontique, shared_collection};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILE: &str = "NotoSansCJKsc-Medium.otf";

/// The scripts it stands in for. Latin: for signs within Latin text.
const SCRIPTS: [&[u8; 4]; 10] = [b"Hang", b"Hira", b"Kana", b"Hani", b"Bopo", b"Zyyy", b"Zinh", b"Latn", b"Cyrl", b"Grek"];

fn dir() -> PathBuf {
    std::env::var_os("MATTE_FONT_DIR").map(PathBuf::from).unwrap_or_else(|| "/usr/share/matte/fonts".into())
}

/// Once, after the platform is set.
pub fn load() {
    match load_from(&dir()) {
        Ok(()) => log::info!("fonts: {FILE} for what the UI's fonts lack"),
        Err(e) => log::info!("fonts: {FILE}: {e}"),
    }
}

fn load_from(dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(dir.join(FILE)).map_err(|e| e.to_string())?;
    // The file is the system image's, read-only: it doesn't change under
    // the map.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| e.to_string())?;
    let mut fonts = shared_collection();
    let families: Vec<_> = fonts.register_fonts(fontique::Blob::new(Arc::new(map)), None).into_iter().map(|f| f.0).collect();
    if families.is_empty() {
        return Err("not a font".into());
    }
    for s in SCRIPTS {
        let key = fontique::FallbackKey::new(fontique::Script::from_bytes(*s), None);
        fonts.append_fallbacks(key, families.iter().copied());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_font_nothing_changes() {
        assert!(load_from(Path::new("/nonexistent")).is_err());
    }
}
