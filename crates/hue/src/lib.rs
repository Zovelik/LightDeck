//! Client of the Philips Hue bridge's local API (CLIP v2), with no Philips account.
//!
//! - [`probe`] reads what a bridge says of itself and how its certificate looks;
//! - [`Bridge`] talks to it over HTTPS checked as [`tls`] describes: pairing with the
//!   link button, the resources, commands and the event stream;
//! - [`State`] keeps every resource in memory, up to date with the events;
//! - [`Commander`] sends commands at the pace the bridge accepts;
//! - [`color`] converts screen colours to the bridge's and keeps them in a light's gamut.

pub mod automation;
pub mod client;
pub mod color;
pub mod commander;
pub mod error;
pub mod events;
pub mod model;
pub mod state;
pub mod throttle;
pub mod tls;

pub use client::{Bridge, Credentials, EventStream, Identity, probe, probe_with};
pub use commander::Commander;
pub use error::{Error, Result};
pub use events::{Event, EventKind};
pub use model::LightUpdate;
pub use state::State;
pub use tls::{Roots, Trust};
