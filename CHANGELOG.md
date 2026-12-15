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
- Rooms and zones: a card each, with its switch, its brightness fader and a strip of
  the colours its lights give; opened, each of its lights with its own switch and
  fader, and those that do not answer shown dimmed without blocking the others.
- A colour panel for each light: a colour wheel showing only what the lamp can give
  (its gamut A, B or C), its white in kelvin, the colours picked recently, and its
  effects (candle, fire, ...) when it offers them.
- The window reacts at once: each change shows immediately, blinks while the bridge
  has not confirmed it, and comes back to what the bridge reports, with a short
  notice, when the bridge refuses it or does not answer. Sliders send only their
  latest value, at the pace the bridge accepts.
- Rooms and zones are created, renamed and deleted (after a confirmation); a light
  is dragged by its handle onto another room to move it, or onto a zone to add it,
  and taken out of a zone in one click.
