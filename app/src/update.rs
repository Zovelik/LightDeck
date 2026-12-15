//! Updates from the application: the latest release of LightDeck on GitHub, its
//! installer downloaded and checked against the release's `SHA256SUMS.txt` before it
//! is run. This is LightDeck's only call to the internet, and it can be turned off in
//! the settings.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Where the latest release is asked for.
pub const LATEST: &str = "https://api.github.com/repos/Zovelik/LightDeck/releases/latest";

/// The largest installer accepted.
const MAX_SIZE: u64 = 200 * 1024 * 1024;

/// A release, as GitHub describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
}

impl Release {
    /// Its version, without the `v` of the tag.
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    /// The installer for this system: the .msi on Windows, the AppImage on Linux.
    pub fn installer(&self) -> Option<&Asset> {
        let suffix = if cfg!(windows) {
            "-x64.msi"
        } else {
            ".AppImage"
        };
        self.assets.iter().find(|a| a.name.ends_with(suffix))
    }

    fn sums(&self) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == "SHA256SUMS.txt")
    }
}

/// Whether `candidate` (1.2.3) is newer than `current`; a version that does not read
/// is never newer.
pub fn newer(current: &str, candidate: &str) -> bool {
    let parse = |v: &str| -> Option<(u64, u64, u64, bool)> {
        let (core, pre) = match v.split_once('-') {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
        Some((n.next()??, n.next()??, n.next()??, pre))
    };
    match (parse(current), parse(candidate)) {
        (Some((a, b, c, pa)), Some((x, y, z, px))) => {
            // A pre-release comes before its release.
            (x, y, z, !px) > (a, b, c, !pa)
        }
        _ => false,
    }
}

/// The SHA-256 of a file named in a `SHA256SUMS.txt` (`<hex>  <name>` lines).
pub fn sum_of(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// An HTTPS client trusting the usual web authorities.
pub fn client() -> Result<reqwest::Client> {
    // ring, as for the bridges: no C toolchain to build it. GitHub's TLS works
    // without post-quantum key exchange.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .user_agent(concat!("LightDeck/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(120))
        .build()?)
}

/// The latest release.
pub async fn latest(client: &reqwest::Client, url: &str) -> Result<Release> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?;
    Ok(response.json().await?)
}

async fn fetch(client: &reqwest::Client, url: &str, max: u64) -> Result<Vec<u8>> {
    let response = client.get(url).send().await?.error_for_status()?;
    if response.content_length().is_some_and(|n| n > max) {
        bail!("too large");
    }
    let bytes = response.bytes().await?;
    if bytes.len() as u64 > max {
        bail!("too large");
    }
    Ok(bytes.to_vec())
}

/// Why a download was not kept.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The release has no installer for this system, or no list of checksums.
    Missing,
    /// The file does not have the SHA-256 the release lists.
    Mismatch,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refused::Missing => "no installer or no checksums in the release",
            Refused::Mismatch => "the download does not match its checksum",
        })
    }
}

impl std::error::Error for Refused {}

/// Downloads the release's installer into `dir`, keeping it only if its SHA-256 is the
/// one `SHA256SUMS.txt` lists. Returns where it is.
pub async fn download(client: &reqwest::Client, release: &Release, dir: &Path) -> Result<PathBuf> {
    let (Some(installer), Some(sums)) = (release.installer(), release.sums()) else {
        return Err(Refused::Missing.into());
    };
    // The file name comes from the release: kept to plain characters.
    let name: String = installer
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if name.is_empty() || name.starts_with('.') {
        return Err(Refused::Missing.into());
    }
    let list = fetch(client, &sums.browser_download_url, 64 * 1024).await?;
    let list = String::from_utf8_lossy(&list);
    let expected = sum_of(&list, &installer.name).ok_or(Refused::Missing)?;
    let bytes = fetch(client, &installer.browser_download_url, MAX_SIZE).await?;
    if sha256_hex(&bytes) != expected {
        return Err(Refused::Mismatch.into());
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    std::fs::write(&path, &bytes).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

/// Runs a downloaded installer: the .msi with Windows Installer; the AppImage is made
/// executable and left where it is, for the user to start.
pub fn install(path: &Path) -> Result<()> {
    if cfg!(windows) {
        std::process::Command::new("msiexec")
            .arg("/i")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| anyhow!("msiexec: {e}"))
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn versions_compare() {
        assert!(newer("0.1.0", "1.0.0"));
        assert!(newer("1.0.0", "1.0.1"));
        assert!(newer("1.0.0", "1.10.0"));
        assert!(newer("1.0.0-rc.1", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0-rc.2"));
        assert!(!newer("1.2.0", "1.1.9"));
        assert!(!newer("1.0.0", "garbage"));
    }

    #[test]
    fn checksums_are_read_by_name() {
        let h = "a".repeat(64);
        let sums = format!(
            "{h}  LightDeck-1.0.0-x64.msi\n{}  LightDeck-1.0.0-x64.zip\n",
            "b".repeat(64)
        );
        assert_eq!(sum_of(&sums, "LightDeck-1.0.0-x64.msi"), Some(h.clone()));
        assert_eq!(sum_of(&format!("{h} *x.msi"), "x.msi"), Some(h));
        assert_eq!(sum_of(&sums, "other"), None);
        assert_eq!(sum_of("abc  x.msi", "x.msi"), None);
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// A small HTTP server answering each path with its body.
    async fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                let files = files.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let (status, body) = match files.iter().find(|(p, _)| *p == path) {
                        Some((_, b)) => ("200 OK", b.clone()),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn release(base: &str, installer: &str) -> Release {
        Release {
            tag_name: "v1.0.0".into(),
            html_url: String::new(),
            assets: vec![
                Asset {
                    name: installer.into(),
                    browser_download_url: format!("{base}/installer"),
                    size: 0,
                },
                Asset {
                    name: "SHA256SUMS.txt".into(),
                    browser_download_url: format!("{base}/sums"),
                    size: 0,
                },
            ],
        }
    }

    #[tokio::test]
    async fn the_installer_is_kept_only_when_its_checksum_matches() {
        let name = if cfg!(windows) {
            "LightDeck-1.0.0-x64.msi"
        } else {
            "LightDeck-1.0.0-x86_64.AppImage"
        };
        let body = b"the installer".to_vec();
        let good = format!("{}  {name}\n", sha256_hex(&body));
        let bad = format!("{}  {name}\n", sha256_hex(b"something else"));
        let client = client().unwrap();
        let dir = std::env::temp_dir().join(format!("lightdeck-update-{}", std::process::id()));

        let json = serde_json::to_vec(&serde_json::json!({
            "tag_name": "v1.0.0", "html_url": "https://example.invalid/r",
            "assets": [{"name": name, "browser_download_url": "x", "size": 13}]
        }))
        .unwrap();
        let base = serve(vec![
            ("/latest", json),
            ("/installer", body.clone()),
            ("/sums", good.into_bytes()),
        ])
        .await;
        let r = latest(&client, &format!("{base}/latest")).await.unwrap();
        assert_eq!(r.version(), "1.0.0");
        assert_eq!(r.installer().unwrap().name, name);

        let path = download(&client, &release(&base, name), &dir)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);

        let base = serve(vec![
            ("/installer", body.clone()),
            ("/sums", bad.into_bytes()),
        ])
        .await;
        std::fs::remove_file(&path).unwrap();
        let e = download(&client, &release(&base, name), &dir)
            .await
            .unwrap_err();
        assert_eq!(e.downcast_ref::<Refused>(), Some(&Refused::Mismatch));
        assert!(!path.exists(), "nothing kept");

        let e = download(&client, &release(&base, "other.exe"), &dir)
            .await
            .unwrap_err();
        assert_eq!(e.downcast_ref::<Refused>(), Some(&Refused::Missing));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_client_builds() {
        assert!(client().is_ok());
    }
}
