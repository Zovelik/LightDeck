# LightDeck

A native desktop controller for Philips Hue lights, for Windows and Linux. It talks
to the Hue Bridge on the local network only (CLIP API v2): no Philips account, no
cloud.

Rust, with a [Slint](https://slint.dev) user interface.

LightDeck is an independent project, not affiliated with or endorsed by Signify.
Philips and Hue are trademarks of Signify.

## Status

In development: the window, its pages, the settings (theme, language) and the
release chain are in place; the Hue client comes next. See
[`docs/PLAN.md`](docs/PLAN.md) for the milestones and `CHANGELOG.md`.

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
- The icon: edit `assets/icon/icon.svg` (`icon-small.svg` below 32 px), then
  `cargo run -p icon`.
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
| `app` | desktop application (Slint): window, pages, theme, settings |
| `app/translations` | the interface's texts in other languages than French (gettext `.po`) |
| `tools/icon` | renders the icon (`assets/icon/*.svg`) to PNG and .ico |
| `assets/icon` | the icon: SVG sources and their renderings |
| `packaging` | Windows installer (WiX), Linux AppImage and archive, Arch PKGBUILD |
| `docs` | the plan, the interface rules, the release notes |

## License

MIT OR Apache-2.0, at your option.
