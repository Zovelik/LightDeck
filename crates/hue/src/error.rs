//! What can go wrong talking to a bridge.

/// An error of the bridge client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network: unreachable, refused, timed out, or a TLS failure (an untrusted
    /// certificate among them: see [`crate::tls`]).
    #[error("network: {0}")]
    Http(#[from] reqwest::Error),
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

pub type Result<T> = std::result::Result<T, Error>;
