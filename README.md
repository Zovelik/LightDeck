# LightDeck

A native desktop controller for Philips Hue lights, for Windows and Linux. It talks
to the Hue Bridge on the local network only (CLIP API v2): no Philips account, no
cloud.

Rust, with a [Slint](https://slint.dev) user interface. Website: <https://zovelik.github.io/LightDeck/>.

LightDeck is an independent project, not affiliated with or endorsed by Signify.
Philips and Hue are trademarks of Signify.

## Status

Version 1.0: LightDeck finds the bridges on the network, adds one (certificate
check, link button) and stays connected to it; several bridges can be added. Rooms,
zones and lights are commanded from the window: on/off, brightness, colour within
each light's gamut, white temperature and effects; rooms and zones are created,
renamed and deleted, and lights dragged from one to another. Scenes are shown,
captured from a room, edited light by light, given a dynamic palette, copied and
marked as favourites; devices are listed with their firmware and state, made to
blink, named, placed in a room or removed, and new ones are searched for. Automations
are listed, switched on and off, renamed and deleted; wake up, go to sleep, timer,
schedule and motion sensor ones are edited (and the first four created) with their
settings checked against the template's schema. On Windows, an icon in the
notification area switches the favourite rooms and scenes. See [`docs/PLAN.md`](docs/PLAN.md) for the milestones and `CHANGELOG.md`.

## Install

From the assets of a [release](../../releases):

- **Windows, installer**: `LightDeck-<version>-x64.msi`. It installs for all users in
  Program Files (or for you only: `msiexec /i LightDeck-<version>-x64.msi
  MSIINSTALLPERUSER=1`), adds LightDeck to the Start menu and, if chosen, to the
  desktop; Apps & features removes it. The programs are not signed yet: Windows
  SmartScreen warns on first run ("More info", then "Run anyway").
- **Windows, portable**: `LightDeck-<version>-x64-portable.zip`, unzip anywhere and run
  `lightdeck.exe`. Settings live in `%APPDATA%\LightDeck` either way.
- **Linux, AppImage**: `LightDeck-<version>-x86_64.AppImage`, make it executable and run.
  Settings live in `~/.config/LightDeck`.
- **Linux, archive**: `LightDeck-<version>-x86_64-linux.tar.gz`, a `bin` and `share`
  tree to copy under `/usr/local` or `~/.local`.
- **Arch Linux**: `packaging/arch/PKGBUILD` builds the release's source archive
  (`makepkg -si` in a folder holding it).

`SHA256SUMS.txt` lists the checksums of every file.

### Start at login, updates

- Settings, *Start-up*: LightDeck starts when you sign in (off by default), in the
  notification area on Windows (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`)
  or from `~/.config/autostart/lightdeck.desktop` on Linux.
- Only one LightDeck runs at a time; starting it again brings its window forward
  (it listens on `127.0.0.1:47811` for that).
- Settings, *Updates*: at start, LightDeck asks GitHub for the latest release; this is
  its only access to the internet, and it can be turned off. Installing downloads
  the `.msi` (Windows) or the AppImage (Linux, saved in the Downloads folder),
  checks it against `SHA256SUMS.txt`, and runs the `.msi` only if it matches.

### Data kept

- `config.toml`: theme, language, favourites, start at login, update check; `bridges.toml`: the bridges added (id, name,
  address, and the fingerprint of a self-signed certificate accepted). Both in the
  settings folder above.
- The keys each bridge gave LightDeck: in the system keyring (Windows Credential
  Manager; on Linux the Secret Service of GNOME Keyring or KWallet). Without one,
  in `secrets.toml` in the settings folder, readable by you only, and the Settings
  screen says so.
- Forgetting a bridge in Settings removes its entry and its keys.

## Building

- Run: `cargo run -p lightdeck`. Checks: `cargo fmt --all --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test --all`, `cargo deny check`.
- Linux needs these packages: `libxkbcommon-dev libxkbcommon-x11-0 libfontconfig1-dev
  libfreetype-dev libwayland-dev libx11-xcb-dev libxcursor-dev libxrandr-dev
  libxi-dev libgl1-mesa-dev`.
- Windows packages: `packaging\windows\build.ps1` (WiX Toolset 5 and its UI and Util
  extensions, see the script) writes the .msi and the .zip in `dist\`.
- Linux packages: `sh packaging/linux/build.sh` writes the AppImage and the archive
  in `dist/`.
- Without a bridge: `cargo run -p fake-bridge` serves a simulated one on
  `127.0.0.1:8443` (Enter presses its link button; `--signed` writes a test
  authority to `fake-bridge-ca.pem`). With `--listen 0.0.0.0:8443 --announce` it
  is announced on the network, so LightDeck's search finds it.
- From a terminal: `cargo run -p huectl -- --help`. `huectl probe <address>`, then
  `huectl -b <address> pair` (press the link button) prints an application key;
  with `HUE_BRIDGE` and `HUE_KEY` set, `list`, `light`, `scene`, `search` and
  `events` act on the bridge. A bridge whose certificate is self-signed is accepted
  only with `--pin <fingerprint>`, as `probe` shows it.
- The icon: edit `assets/icon/icon.svg` (`icon-small.svg` below 32 px), then
  `cargo run -p icon`.
- Screenshots without a screen, for the checks of `docs/UI-GUIDELINES.md`:
  `cargo test -p lightdeck shots -- --ignored --test-threads=1` draws every screen of
  the lights, scenes and devices (three sizes, dark and light, French and English) from the simulated
  bridge's installation into `target/shots/` (BMP).
- Texts: the interface is written in French; `app/translations/en/LC_MESSAGES/lightdeck.po`
  holds the English (`cargo test` checks every text has its translation).

### Cutting a release

1. Set the new version in `Cargo.toml` (`[workspace.package] version`) and
   `pkgver` in `packaging/arch/PKGBUILD`; add its section to `CHANGELOG.md`; write
   the release's text in `docs/release-notes/v<version>.md`; commit.
2. Tag it (`git tag -a v<version> -m "LightDeck <version>"`) and push the tag. The
   `release` workflow checks that the tag matches the version, creates the GitHub
   release with that text, builds on Windows and Linux, and attaches the
   installers, the archives, the source archive and `SHA256SUMS.txt`. The
   `release-notes` workflow, run by hand, rewrites the text of existing releases
   from their files.

## Layout

| Path | Content |
|---|---|
| `app` | desktop application (Slint): window, pages, theme, settings, the link with the bridges (`src/link.rs`), the rooms, lights, scenes and automations shown with the changes waiting for the bridge (`src/home.rs`, `src/control.rs`), the tray icon, start at login, single instance and updates (`src/tray.rs`, `src/autostart.rs`, `src/instance.rs`, `src/update.rs`) |
| `app/translations` | the interface's texts in other languages than French (gettext `.po`) |
| `crates/discovery` | finds bridges on the network (mDNS) |
| `crates/store` | the bridges added (`bridges.toml`) and their keys (system keyring) |
| `crates/hue` | client of the bridge's local API (CLIP v2): certificate checks, pairing, resources, commands at the bridge's pace, events, colours (sRGB, xy, gamuts, whites), automation templates and their JSON schemas (`src/automation.rs`) |
| `tools/fake-bridge` | a simulated bridge (HTTPS, CLIP v2, event stream, virtual link button) for the tests and for development |
| `tools/huectl` | command-line client built on `crates/hue` |
| `tools/icon` | renders the icon (`assets/icon/*.svg`) to PNG and .ico |
| `assets/icon` | the icon: SVG sources and their renderings |
| `packaging` | Windows installer (WiX), Linux AppImage and archive, Arch PKGBUILD |
| `docs` | the plan, the interface rules, the release notes |
| `site` | the website, published to GitHub Pages by the `pages` workflow; its screenshots come from `target/shots/` (1280x860, WebP) |

## License

MIT OR Apache-2.0, at your option.
