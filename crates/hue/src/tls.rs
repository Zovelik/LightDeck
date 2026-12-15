//! How a bridge is trusted over HTTPS.
//!
//! A bridge is reached by its IP address, so the usual host name check cannot apply.
//! Instead:
//!
//! - **Signify**: the certificate chains up to one of the bridge certificate
//!   authorities (`certs/hue-roots.pem`: "root-bridge" for the square bridge, "Hue Root
//!   CA 01" for the Bridge Pro), and its common name is the bridge's id. This is how
//!   Signify asks applications to check a bridge.
//! - **Pinned**: bridges with old firmware present a self-signed certificate. It is
//!   trusted only once the user has accepted it: its SHA-256 fingerprint is then kept,
//!   and any other certificate is refused.
//!
//! [`Mode::Observe`] accepts any certificate and records it, for reading the bridge's
//! public description only ([`crate::probe`]): nothing secret is sent or received there.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// The bridge certificate authorities, as published by Signify.
const HUE_ROOTS: &str = include_str!("../certs/hue-roots.pem");

/// A certificate's SHA-256 fingerprint.
pub type Fingerprint = [u8; 32];

/// How the bridge's certificate must be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// Signed by a bridge certificate authority, for this bridge id.
    Signify { bridge_id: String },
    /// Exactly this certificate, accepted by the user.
    Pinned(Fingerprint),
}

/// The certificate authorities a [`Trust::Signify`] chain must reach.
#[derive(Clone)]
pub struct Roots(Arc<Vec<TrustAnchor<'static>>>);

impl Roots {
    /// The bridge certificate authorities of Signify.
    pub fn signify() -> Self {
        Self::from_pem(HUE_ROOTS).expect("the embedded bridge CAs are valid")
    }

    /// Other authorities, in PEM: for a simulated bridge in tests.
    pub fn from_pem(pem: &str) -> Result<Self> {
        let mut anchors = Vec::new();
        for der in pem_certificates(pem)? {
            let anchor = webpki::anchor_from_trusted_cert(&CertificateDer::from(der))
                .map_err(|e| Error::Protocol(format!("certificate authority: {e}")))?
                .to_owned();
            anchors.push(anchor);
        }
        if anchors.is_empty() {
            return Err(Error::Protocol("no certificate authority".into()));
        }
        Ok(Self(Arc::new(anchors)))
    }
}

impl std::fmt::Debug for Roots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Roots({} authorities)", self.0.len())
    }
}

/// The certificates of a PEM text, as DER.
fn pem_certificates(pem: &str) -> Result<Vec<Vec<u8>>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = pem;
    while let Some(start) = rest.find(BEGIN) {
        let body = &rest[start + BEGIN.len()..];
        let end = body
            .find(END)
            .ok_or_else(|| Error::Protocol("unterminated PEM certificate".into()))?;
        let b64: String = body[..end].chars().filter(|c| !c.is_whitespace()).collect();
        out.push(base64_decode(&b64)?);
        rest = &body[end + END.len()..];
    }
    Ok(out)
}

fn base64_decode(text: &str) -> Result<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let bytes = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for &c in bytes {
        let v = value(c).ok_or_else(|| Error::Protocol("invalid base64 in PEM".into()))?;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// What [`Mode::Observe`] saw of a certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub fingerprint: Fingerprint,
    /// The common name of the certificate's subject, lowercase.
    pub common_name: Option<String>,
    /// Whether it chains up to the bridge authorities (whatever its name).
    pub signify: bool,
}

/// What the verifier checks.
#[derive(Debug, Clone)]
pub enum Mode {
    /// Check the certificate against this trust.
    Verify(Trust),
    /// Accept any certificate, recording what it is.
    Observe(Arc<Mutex<Option<Seen>>>),
}

/// The rustls verifier of a bridge's certificate.
#[derive(Debug)]
pub struct BridgeVerifier {
    mode: Mode,
    roots: Roots,
    algorithms: WebPkiSupportedAlgorithms,
}

impl BridgeVerifier {
    pub fn new(mode: Mode, roots: Roots, provider: &CryptoProvider) -> Self {
        Self {
            mode,
            roots,
            algorithms: provider.signature_verification_algorithms,
        }
    }

    /// Whether `end_entity` (with `intermediates`) chains up to the roots, now.
    fn chains_to_roots(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> std::result::Result<(), rustls::Error> {
        let cert = webpki::EndEntityCert::try_from(end_entity)
            .map_err(|e| rustls::Error::General(format!("bridge certificate: {e}")))?;
        cert.verify_for_usage(
            self.algorithms.all,
            &self.roots.0,
            intermediates,
            now,
            webpki::KeyUsage::server_auth(),
            None,
            None,
        )
        .map(|_| ())
        .map_err(|e| rustls::Error::General(format!("bridge certificate not trusted: {e}")))
    }
}

/// The SHA-256 fingerprint of a certificate.
pub fn fingerprint(cert: &[u8]) -> Fingerprint {
    Sha256::digest(cert).into()
}

/// A fingerprint as hexadecimal pairs: "AB:CD:...".
pub fn fingerprint_text(fp: &Fingerprint) -> String {
    fp.iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// A fingerprint written as 64 hexadecimal digits, with or without colons.
pub fn parse_fingerprint(text: &str) -> Option<Fingerprint> {
    let hex: String = text.chars().filter(|c| *c != ':').collect();
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The lowercase common name of a certificate's subject.
pub fn common_name(cert: &[u8]) -> Option<String> {
    let (_, parsed) = x509_parser::parse_x509_certificate(cert).ok()?;
    let cn = parsed.subject().iter_common_name().next()?;
    Some(cn.as_str().ok()?.to_ascii_lowercase())
}

/// A bridge id in its canonical form (16 lowercase hexadecimal digits), as the bridge
/// writes it in its certificate.
pub fn normalize_bridge_id(id: &str) -> Result<String> {
    let id = id.trim().to_ascii_lowercase();
    if id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(id)
    } else {
        Err(Error::BridgeId(id))
    }
}

impl ServerCertVerifier for BridgeVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        match &self.mode {
            Mode::Verify(Trust::Signify { bridge_id }) => {
                self.chains_to_roots(end_entity, intermediates, now)?;
                match common_name(end_entity) {
                    Some(cn) if cn == *bridge_id => Ok(ServerCertVerified::assertion()),
                    other => Err(rustls::Error::General(format!(
                        "bridge certificate for {}, expected {bridge_id}",
                        other.as_deref().unwrap_or("no name")
                    ))),
                }
            }
            Mode::Verify(Trust::Pinned(pin)) => {
                if fingerprint(end_entity) == *pin {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::General(
                        "the bridge's certificate changed since it was accepted".into(),
                    ))
                }
            }
            Mode::Observe(seen) => {
                let record = Seen {
                    fingerprint: fingerprint(end_entity),
                    common_name: common_name(end_entity),
                    signify: self.chains_to_roots(end_entity, intermediates, now).is_ok(),
                };
                if let Ok(mut s) = seen.lock() {
                    *s = Some(record);
                }
                Ok(ServerCertVerified::assertion())
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// A rustls client configuration checking the bridge with `mode`.
pub fn client_config(mode: Mode, roots: Roots) -> rustls::ClientConfig {
    // ring rather than aws-lc-rs: no C toolchain to build it. Its lack of post-quantum
    // key exchange costs nothing here: bridges do not offer it.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(BridgeVerifier::new(mode, roots, &provider));
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default TLS versions")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signify_roots_load() {
        let roots = Roots::signify();
        assert_eq!(roots.0.len(), 2);
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGk").unwrap(), b"hi");
        assert!(base64_decode("a$b").is_err());
    }

    #[test]
    fn fingerprints_round_trip() {
        let fp = fingerprint(b"certificate");
        let text = fingerprint_text(&fp);
        assert_eq!(text.len(), 95);
        assert_eq!(parse_fingerprint(&text), Some(fp));
        assert_eq!(parse_fingerprint(&text.replace(':', "")), Some(fp));
        assert_eq!(parse_fingerprint("AB:CD"), None);
        assert_eq!(parse_fingerprint(&"zz".repeat(32)), None);
    }

    #[test]
    fn bridge_ids_are_normalized() {
        assert_eq!(
            normalize_bridge_id("001788FFFE123456").unwrap(),
            "001788fffe123456"
        );
        assert!(normalize_bridge_id("001788").is_err());
        assert!(normalize_bridge_id("001788fffe12345g").is_err());
    }

    #[test]
    fn the_common_name_of_the_roots() {
        let ders = pem_certificates(HUE_ROOTS).unwrap();
        let names: Vec<_> = ders.iter().filter_map(|d| common_name(d)).collect();
        assert_eq!(names, ["root-bridge", "hue root ca 01"]);
    }
}
