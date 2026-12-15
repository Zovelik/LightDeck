//! Settings kept between runs in a small TOML file (`%APPDATA%\LightDeck\config.toml`
//! on Windows, `~/.config/LightDeck/config.toml` on Linux). Secrets never go here: the
//! bridges' keys live in the system keyring (`store::Secrets`).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Language of the interface: `auto` (the system's), `fr` or `en`.
    pub language: String,
    /// Colours of the window: `auto` (the system's), `dark` or `light`.
    pub theme: String,
    /// The favourite scenes, rooms and zones (their ids on the bridge): scenes first in
    /// their room, and all of them in the tray menu.
    pub favourites: Vec<String>,
    /// Start at login, in the background.
    pub autostart: bool,
    /// Look for a newer version on GitHub at start (LightDeck's only internet call).
    pub updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            theme: "auto".into(),
            favourites: Vec::new(),
            autostart: false,
            updates: true,
        }
    }
}

/// The themes offered, in the order of the choice on the Settings screen.
pub const THEMES: [&str; 3] = ["auto", "dark", "light"];

/// LightDeck's own folder in the user's configuration folder.
pub fn dir() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("LightDeck"))
}

impl Config {
    fn path() -> Option<PathBuf> {
        Some(dir()?.join("config.toml"))
    }

    /// The saved settings; the defaults when there are none or the file is unreadable
    /// (a broken file is left in place, never overwritten until a setting changes).
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| fs::read_to_string(p).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }

    /// Writes the settings: to a temporary file first, then renamed over the old one, so
    /// a crash never leaves half a file.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, path)
    }

    /// Index of the theme on the Settings screen.
    pub fn theme_index(&self) -> i32 {
        THEMES.iter().position(|t| *t == self.theme).unwrap_or(0) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let c = Config {
            language: "en".into(),
            theme: "light".into(),
            favourites: vec!["a".into(), "b".into()],
            autostart: true,
            updates: false,
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(Config::parse(&text), c);
    }

    #[test]
    fn missing_or_broken_values_fall_back_to_the_defaults() {
        assert_eq!(Config::parse(""), Config::default());
        assert_eq!(Config::parse("language = 3"), Config::default());
        let c = Config::parse("theme = \"dark\"\nunknown = 1");
        assert_eq!(c.theme, "dark");
        assert_eq!(c.language, "auto");
    }

    #[test]
    fn theme_index_follows_the_choices() {
        let mut c = Config::default();
        assert_eq!(c.theme_index(), 0);
        c.theme = "light".into();
        assert_eq!(c.theme_index(), 2);
        c.theme = "neon".into();
        assert_eq!(c.theme_index(), 0);
    }
}
