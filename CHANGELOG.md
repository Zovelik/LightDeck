# Changelog

## Unreleased

## 1.0.0

The first release.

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
- Scenes: every scene of the bridge by room or zone, shown in one click (or with its
  palette drifting); a room's own scenes over its lights, its favourites first (kept
  in `config.toml`, not on the bridge). Time-based scenes are listed and started.
- A new scene captures how a room's or zone's lights are now; the scene editor sets
  each light on or off and its brightness, takes the lights as they are again, gives
  the scene a dynamic palette (its colours, speed and brightness), renames, copies
  and deletes it (after a confirmation).
- Devices: lamps, switches and sensors with their product, model, firmware and
  whether an update waits, battery and reachability; each one made to blink,
  renamed, put in a room or removed from the bridge (after a confirmation).
- The search for new devices, or for lamps by their serial number (linked to another
  system): progress while the bridge searches, each device found shown at once,
  marked new, to be made to blink, named and given a room.
- Automations: every automation of the bridge with its template, whether it runs, is
  off or failed (and the bridge's error), switched on or off in one click, renamed
  and deleted (after a confirmation).
- Editors for wake up, go to sleep, timer and schedule (time, days, rooms and zones,
  fade, end), and for motion sensors (time without motion before the lights go off);
  new ones made from the bridge's templates. Settings are checked against the
  template's JSON schema before anything is sent, and only the fields edited change.
  Templates LightDeck cannot edit are shown as they are, read only.
- Windows: an icon in the notification area, its menu switching the favourite rooms
  and zones (now marked with a star too) and showing the favourite scenes; closing the
  window keeps LightDeck there.
- Start at login (Settings, off by default), in the background where there is a tray.
- One LightDeck at a time: starting it again brings its window forward.
- Updates from the application: the latest release on GitHub is looked for at start
  (Settings, can be turned off; LightDeck's only internet access) or on demand; the
  installer is downloaded, checked against the release's `SHA256SUMS.txt`, and only
  then run.
