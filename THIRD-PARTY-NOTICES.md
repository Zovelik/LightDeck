# Third-party notices

LightDeck is distributed under the MIT License or the Apache License 2.0, at your
option (see `LICENSE-MIT` and `LICENSE-APACHE`). It uses the following resources,
each under its own license. Rust crates and their licenses are listed by
`cargo tree` and `Cargo.lock`, and checked by `cargo deny check` (`deny.toml`).

| Component | Use | License |
|---|---|---|
| [Slint](https://slint.dev) | user interface | Slint Royalty-free License 2.0 |
| Hue bridge certificate authorities ("root-bridge", "Hue Root CA 01") | checking a bridge's certificate (`crates/hue/certs/hue-roots.pem`) | public certificates published by Signify for developers of the Hue local API |
| [Inter](https://github.com/rsms/inter) | interface font (`app/ui/fonts/`) | SIL Open Font License 1.1, Copyright (c) 2016 The Inter Project Authors (`app/ui/fonts/OFL-Inter.txt`) |

Philips and Hue are trademarks of Signify. LightDeck is an independent project, not
affiliated with or endorsed by Signify.
