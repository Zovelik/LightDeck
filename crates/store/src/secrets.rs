//! The keys bridges gave LightDeck. They go to the system keyring; when there is none
//! (a Linux session without a Secret Service, a locked keyring), to a file only the
//! user can read, and the interface says so. Never in the settings or the logs.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use serde::{Deserialize, Serialize};

/// The keyring entries' service name; the user name is the bridge id.
const SERVICE: &str = "LightDeck";

/// What a bridge gave when it was paired.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
    pub app_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_key: Option<String>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys(..)")
    }
}

/// Where keys were saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Keyring,
    /// A file readable by the user only: no keyring could take them.
    File,
}

/// The keys of every bridge.
pub struct Secrets {
    keyring: Option<Arc<CredentialStore>>,
    file: PathBuf,
}

impl Secrets {
    /// The system's keyring, with `file` as the fallback.
    pub fn system(file: PathBuf) -> Self {
        Self {
            keyring: platform_store(),
            file,
        }
    }

    /// A given keyring (tests: keyring_core's mock store), or none: the file only.
    pub fn with(keyring: Option<Arc<CredentialStore>>, file: PathBuf) -> Self {
        Self { keyring, file }
    }

    fn entry(&self, id: &str) -> Option<Entry> {
        Entry::new_in_store(self.keyring.as_ref()?, SERVICE, id).ok()
    }

    /// The keys of a bridge, from the keyring, else from the file.
    pub fn get(&self, id: &str) -> Option<Keys> {
        if let Some(keys) = self
            .entry(id)
            .and_then(|e| e.get_password().ok())
            .and_then(|text| serde_json::from_str(&text).ok())
        {
            return Some(keys);
        }
        read_file(&self.file).remove(id)
    }

    /// Saves the keys of a bridge: in the keyring when it takes them, else in the file.
    pub fn set(&self, id: &str, keys: &Keys) -> io::Result<Place> {
        let text = serde_json::to_string(keys).map_err(io::Error::other)?;
        if let Some(entry) = self.entry(id)
            && entry.set_password(&text).is_ok()
        {
            // An older copy in the file is no longer needed.
            self.remove_from_file(id)?;
            return Ok(Place::Keyring);
        }
        let mut all = read_file(&self.file);
        all.insert(id.to_owned(), keys.clone());
        write_file(&self.file, &all)?;
        Ok(Place::File)
    }

    /// Forgets the keys of a bridge, wherever they are.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        if let Some(entry) = self.entry(id) {
            let _ = entry.delete_credential();
        }
        self.remove_from_file(id)
    }

    /// Some keys live in the file, for want of a keyring.
    pub fn uses_file(&self) -> bool {
        !read_file(&self.file).is_empty()
    }

    fn remove_from_file(&self, id: &str) -> io::Result<()> {
        let mut all = read_file(&self.file);
        if all.remove(id).is_some() {
            if all.is_empty() {
                fs::remove_file(&self.file)?;
            } else {
                write_file(&self.file, &all)?;
            }
        }
        Ok(())
    }
}

fn read_file(path: &Path) -> BTreeMap<String, Keys> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_file(path: &Path, all: &BTreeMap<String, Keys>) -> io::Result<()> {
    let text = toml::to_string(all).map_err(io::Error::other)?;
    crate::write_atomic(path, &text, true)
}

#[cfg(windows)]
fn platform_store() -> Option<Arc<CredentialStore>> {
    let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new().ok()?;
    Some(store)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_store() -> Option<Arc<CredentialStore>> {
    let store: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new().ok()?;
    Some(store)
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
fn platform_store() -> Option<Arc<CredentialStore>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lightdeck-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("secrets.toml")
    }

    fn keys(k: &str) -> Keys {
        Keys {
            app_key: k.into(),
            client_key: Some("C0FFEE".into()),
        }
    }

    #[test]
    fn the_keyring_first() {
        let file = temp("keyring");
        let mock: Arc<CredentialStore> = keyring_core::mock::Store::new().unwrap();
        let s = Secrets::with(Some(mock), file.clone());
        assert_eq!(
            s.set("001788fffe00c0de", &keys("abc")).unwrap(),
            Place::Keyring
        );
        assert_eq!(s.get("001788fffe00c0de"), Some(keys("abc")));
        assert!(!file.exists(), "nothing written to the file");
        s.delete("001788fffe00c0de").unwrap();
        assert_eq!(s.get("001788fffe00c0de"), None);
    }

    #[test]
    fn a_private_file_without_keyring() {
        let file = temp("file");
        let s = Secrets::with(None, file.clone());
        assert_eq!(
            s.set("001788fffe00c0de", &keys("abc")).unwrap(),
            Place::File
        );
        s.set("001788fffe00beef", &keys("def")).unwrap();
        assert_eq!(s.get("001788fffe00c0de"), Some(keys("abc")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        s.delete("001788fffe00c0de").unwrap();
        assert_eq!(s.get("001788fffe00c0de"), None);
        assert_eq!(s.get("001788fffe00beef"), Some(keys("def")));
        s.delete("001788fffe00beef").unwrap();
        assert!(!file.exists());
        let _ = fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn keys_never_show_in_debug_output() {
        assert_eq!(format!("{:?}", keys("secret")), "Keys(..)");
    }
}
