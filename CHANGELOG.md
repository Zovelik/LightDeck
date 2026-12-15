# Changelog

## Unreleased

- The application's foundation: the window with its sidebar (Rooms, Zones, Scenes,
  Automations, Devices, Settings), each page empty until a bridge is connected.
- A sober look with depth, like an audio plug-in: raised panels with bevels and
  shadows, sunk wells, grooves and lit indicator lamps.
- Settings: dark, light or the system's theme; French, English or the system's
  language; both applied at once and kept in `config.toml`.
- The icon, the Windows installer (.msi) and portable .zip, the Linux AppImage and
  archive, the Arch PKGBUILD, and the `ci` and `release` workflows.
- The client of the bridge's local API (CLIP v2): the bridge's certificate checked
  against Signify's authorities for its id, or pinned by its fingerprint when it is
  self-signed; pairing with the link button; rooms, zones, lights, scenes and
  automations kept up to date by the event stream; commands sent at the pace the
  bridge accepts; search for new lights.
- `huectl`, a command-line client, and `fake-bridge`, a simulated bridge for tests
  and development.
