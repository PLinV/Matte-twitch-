//! The channels the viewer follows, kept by the app in its own folder
//! (`/data`, kept until the app is removed): there is no Twitch account.

use std::path::{Path, PathBuf};

const FILE: &str = "follows.json";

#[derive(Debug, Clone, Default)]
pub struct Follows {
    path: Option<PathBuf>,
    /// Logins, the latest followed first.
    logins: Vec<String>,
}

impl Follows {
    /// What `dir` keeps; nothing if it keeps nothing (or is unreadable).
    pub fn load(dir: &Path) -> Follows {
        let path = dir.join(FILE);
        let logins = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()).unwrap_or_default();
        Follows { path: Some(path), logins }
    }

    /// Follows kept nowhere (headless runs).
    pub fn in_memory(logins: Vec<String>) -> Follows {
        Follows { path: None, logins }
    }

    pub fn logins(&self) -> &[String] {
        &self.logins
    }

    pub fn contains(&self, login: &str) -> bool {
        self.logins.iter().any(|l| l == login)
    }

    /// Follow `login`, or stop following it: whether it is followed now.
    pub fn toggle(&mut self, login: &str) -> bool {
        let now = if self.contains(login) {
            self.logins.retain(|l| l != login);
            false
        } else {
            self.logins.insert(0, login.to_string());
            true
        };
        self.save();
        now
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let tmp = path.with_extension("tmp");
        let written =
            serde_json::to_vec(&self.logins).map_err(std::io::Error::other).and_then(|b| std::fs::write(&tmp, b)).and_then(|_| std::fs::rename(&tmp, path));
        if let Err(e) = written {
            log::warn!("twitch: keeping the followed channels: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_are_kept_across_runs() {
        let dir = std::env::temp_dir().join(format!("matte-twitch-follows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut f = Follows::load(&dir);
        assert!(f.toggle("zerator"));
        assert!(f.toggle("squeezie"));
        assert!(!f.toggle("zerator"));
        let again = Follows::load(&dir);
        assert_eq!(again.logins(), ["squeezie".to_string()]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
