//! What can go wrong talking to a bridge.

/// An error of the bridge client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network: unreachable, refused, timed out, or the connection broke.
    #[error("network: {0}")]
    Http(reqwest::Error),
    /// The bridge's certificate is not the one expected (see [`crate::tls`]): another
    /// device at that address, or a certificate changed since it was accepted.
    #[error("untrusted certificate: {0}")]
    Certificate(reqwest::Error),
    /// The bridge did not send what its API describes.
    #[error("unexpected answer from the bridge: {0}")]
    Protocol(String),
    /// The device at this address is not a Hue bridge (no bridge id in its config).
    #[error("not a Hue bridge")]
    NotABridge,
    /// Pairing: the link button on the bridge has not been pressed.
    #[error("press the link button on the bridge")]
    LinkButton,
    /// The application key is missing or was revoked on the bridge.
    #[error("the bridge refused the application key")]
    Unauthorized,
    /// The bridge refused the request, with its reasons.
    #[error("the bridge refused: {0}")]
    Api(String),
    /// An address that cannot be used (empty, with a path or a user, ...).
    #[error("invalid bridge address: {0}")]
    Address(String),
    /// A bridge id that is not 16 hexadecimal digits.
    #[error("invalid bridge id: {0}")]
    BridgeId(String),
}

impl From<reqwest::Error> for Error {
    /// A certificate refused during the TLS handshake is told apart from the other
    /// network failures: retrying does not help, and the user must know.
    fn from(e: reqwest::Error) -> Self {
        // An io::Error hides the error it wraps from source(): look inside, as deep as
        // it goes.
        fn refused(mut err: &(dyn std::error::Error + 'static)) -> bool {
            loop {
                if matches!(
                    err.downcast_ref::<rustls::Error>(),
                    Some(rustls::Error::InvalidCertificate(_) | rustls::Error::General(_))
                ) {
                    return true;
                }
                match err
                    .downcast_ref::<std::io::Error>()
                    .and_then(|io| io.get_ref())
                {
                    Some(inner) => err = inner,
                    None => return false,
                }
            }
        }
        let mut source = std::error::Error::source(&e);
        while let Some(s) = source {
            if refused(s) {
                return Error::Certificate(e);
            }
            source = s.source();
        }
        Error::Http(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
