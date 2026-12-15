#!/bin/sh
# Lays out the installed files under $1 (a prefix such as AppDir/usr or $pkgdir/usr):
# the program, the desktop entry, the hicolor icons and the licences.
# Run from the repository, after `cargo build --release -p lightdeck`.
set -eu
prefix=$1
target=${CARGO_TARGET_DIR:-target}
install -Dm755 "$target/release/lightdeck" "$prefix/bin/lightdeck"
install -Dm644 packaging/linux/lightdeck.desktop "$prefix/share/applications/lightdeck.desktop"
for size in 16 20 24 32 40 48 64 128 256 512; do
    install -Dm644 "assets/icon/png/$size.png" "$prefix/share/icons/hicolor/${size}x${size}/apps/lightdeck.png"
done
install -Dm644 assets/icon/icon.svg "$prefix/share/icons/hicolor/scalable/apps/lightdeck.svg"
for f in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md app/ui/fonts/OFL-Inter.txt; do
    install -Dm644 "$f" "$prefix/share/licenses/lightdeck/$(basename "$f")"
done
