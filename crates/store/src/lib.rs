//! What LightDeck keeps between runs about its bridges:
//!
//! - [`Bridges`]: the bridges added, the active one, and how each one's certificate is
//!   trusted, in `bridges.toml`;
//! - [`Secrets`]: the keys each bridge gave LightDeck, in the system keyring (Windows
//!   Credential Manager, the Secret Service on Linux), or failing that in a file only
//!   the user can read.

mod bridges;
mod secrets;

pub use bridges::{Bridges, SavedBridge};
pub use secrets::{Keys, Place, Secrets};

use std::fs;
use std::io;
use std::path::Path;

/// Writes `text` to a temporary file next to `path`, then renames it over `path`: a
/// crash never leaves half a file. `private`: readable by the user only (Unix).
pub(crate) fn write_atomic(path: &Path, text: &str, private: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    {
        use std::io::Write;
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(tmp, path)
}
