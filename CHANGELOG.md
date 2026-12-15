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
- Adding a bridge: LightDeck searches the local network (mDNS) and confirms each
  bridge found, or takes its IP address; a self-signed certificate (old firmware)
  is shown with its fingerprint and accepted only by the user; then the link
  button, with a 30 second countdown.
- Several bridges, one in use; forgetting one, after a confirmation. The keys live
  in the system keyring, or in a file only the user can read when there is none.
- The connection is kept: it resumes after a break, finds a bridge whose address
  changed by its id, and stops with a clear message when the bridge refuses the key
  or shows another certificate than the one accepted.
