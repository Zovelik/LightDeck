//! The bridges added to LightDeck (`bridges.toml`). No secret here: the keys are in
//! [`crate::Secrets`].

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A bridge LightDeck was paired with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedBridge {
    /// 16 lowercase hexadecimal digits.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub model: String,
    /// Where it was last reached (IP address or host name, optional port). When it no
    /// longer answers there, it is searched again by its id.
    pub address: String,
    /// For a bridge with a self-signed certificate: that certificate's SHA-256
    /// fingerprint, the only one accepted. None: signed by Signify for this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
}

/// Every bridge added, and the one in use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bridges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    #[serde(default, rename = "bridge")]
    pub list: Vec<SavedBridge>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Bridges {
    /// The saved bridges; none when the file is missing or unreadable (a broken file is
    /// left in place until the list changes). Entries that make no sense are dropped.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&text)
    }

    fn parse(text: &str) -> Self {
        let mut b: Self = toml::from_str(text).unwrap_or_default();
        b.list
            .retain(|s| valid_id(&s.id) && !s.address.trim().is_empty());
        let mut seen = std::collections::HashSet::new();
        b.list.retain(|s| seen.insert(s.id.clone()));
        if b.active.as_ref().is_some_and(|id| b.get(id).is_none()) {
            b.active = None;
        }
        b
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        crate::write_atomic(path, &text, false)
    }

    pub fn get(&self, id: &str) -> Option<&SavedBridge> {
        self.list.iter().find(|b| b.id == id)
    }

    pub fn active(&self) -> Option<&SavedBridge> {
        self.get(self.active.as_deref()?)
    }

    /// Adds a bridge, or replaces the one with the same id, keeping its place.
    pub fn upsert(&mut self, bridge: SavedBridge) {
        match self.list.iter_mut().find(|b| b.id == bridge.id) {
            Some(b) => *b = bridge,
            None => self.list.push(bridge),
        }
    }

    /// Removes a bridge. If it was the active one, the first other bridge (if any)
    /// becomes active.
    pub fn remove(&mut self, id: &str) -> Option<SavedBridge> {
        let at = self.list.iter().position(|b| b.id == id)?;
        let gone = self.list.remove(at);
        if self.active.as_deref() == Some(id) {
            self.active = self.list.first().map(|b| b.id.clone());
        }
        Some(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bridge(id: &str) -> SavedBridge {
        SavedBridge {
            id: id.into(),
            name: "Hue Bridge".into(),
            model: "BSB002".into(),
            address: "192.168.1.20".into(),
            pin: None,
        }
    }

    #[test]
    fn round_trip() {
        let mut b = Bridges::default();
        b.upsert(bridge("001788fffe00c0de"));
        let mut other = bridge("001788fffe00beef");
        other.pin = Some("ab:cd".into());
        b.upsert(other);
        b.active = Some("001788fffe00beef".into());
        let text = toml::to_string_pretty(&b).unwrap();
        assert_eq!(Bridges::parse(&text), b);
    }

    #[test]
    fn nonsense_is_dropped() {
        let b = Bridges::parse(
            r#"
            active = "0000000000000000"
            [[bridge]]
            id = "001788fffe00c0de"
            name = "A"
            address = "10.0.0.2"
            [[bridge]]
            id = "../../etc"
            name = "B"
            address = "10.0.0.3"
            [[bridge]]
            id = "001788fffe00c0de"
            name = "duplicate"
            address = "10.0.0.4"
            "#,
        );
        assert_eq!(b.list.len(), 1);
        assert_eq!(b.list[0].name, "A");
        assert_eq!(b.active, None, "the active bridge must exist");
        assert_eq!(Bridges::parse("not toml ["), Bridges::default());
    }

    #[test]
    fn removing_the_active_bridge_picks_another() {
        let mut b = Bridges::default();
        b.upsert(bridge("001788fffe00c0de"));
        b.upsert(bridge("001788fffe00beef"));
        b.active = Some("001788fffe00c0de".into());
        b.remove("001788fffe00c0de");
        assert_eq!(b.active.as_deref(), Some("001788fffe00beef"));
        b.remove("001788fffe00beef");
        assert_eq!(b.active, None);
        assert!(b.remove("001788fffe00beef").is_none());
    }

    #[test]
    fn upsert_replaces_in_place() {
        let mut b = Bridges::default();
        b.upsert(bridge("001788fffe00c0de"));
        b.upsert(bridge("001788fffe00beef"));
        let mut moved = bridge("001788fffe00c0de");
        moved.address = "10.0.0.9".into();
        b.upsert(moved);
        assert_eq!(b.list[0].address, "10.0.0.9");
        assert_eq!(b.list.len(), 2);
    }
}
