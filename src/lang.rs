//! The app's text, in the box's language: French, or else English.
//!
//! Each text is written in both where it is used, so that none can miss
//! its translation: `tr("Live now", "En direct")`.

#[cfg(not(test))]
mod chosen {
    use std::sync::atomic::{AtomicBool, Ordering};

    static FRENCH: AtomicBool = AtomicBool::new(false);

    pub fn set(french: bool) -> bool {
        FRENCH.swap(french, Ordering::Relaxed) != french
    }

    pub fn french() -> bool {
        FRENCH.load(Ordering::Relaxed)
    }
}

/// Tests run at the same time: each has its own language.
#[cfg(test)]
mod chosen {
    use std::cell::Cell;

    thread_local! {
        static FRENCH: Cell<bool> = const { Cell::new(false) };
    }

    pub fn set(french: bool) -> bool {
        FRENCH.replace(french) != french
    }

    pub fn french() -> bool {
        FRENCH.get()
    }
}

pub use chosen::french;

/// Speak the language `tag` (BCP 47: "fr", "fr-CA", "en") from now on, if
/// the app does. Whether its text changes.
pub fn set(tag: &str) -> bool {
    chosen::set(tag.split(['-', '_']).next().is_some_and(|l| l.eq_ignore_ascii_case("fr")))
}

/// The one of the two the viewer reads.
pub fn tr<T>(english: T, french: T) -> T {
    if chosen::french() {
        french
    } else {
        english
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_wherever_it_is_from_else_english() {
        assert_eq!(tr("Live", "En direct"), "Live");
        assert!(set("fr"));
        assert_eq!(tr("Live", "En direct"), "En direct");
        assert!(!set("fr-CA"), "French still");
        for other in ["en", "de", "", "frr"] {
            set("fr");
            assert!(set(other), "{other}");
        }
    }
}
