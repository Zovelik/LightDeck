# LightDeck plan

A native desktop application (Windows and Linux) that controls a Philips Hue system
**on the local network only**, through the bridge's CLIP API v2, with no Philips
account and no cloud. It follows the stack, finish and release chain of
[MuseControl](https://github.com/Zovelik/MuseControl).

## 1. Scope

Version 1.0:

- Find a bridge on the network (mDNS), enter one by hand, pair it with the link
  button, keep several bridges.
- Control lights, rooms and zones: on/off, brightness, white temperature, colour,
  effects.
- Pair new lights and accessories (Zigbee search, serial number), rename them, put
  them in a room, remove them.
- Create, edit, save and recall scenes (static and dynamic).
- List, enable/disable and edit the bridge's automations (wake up, go to sleep,
  timers, schedules, motion sensors).
- French and English interface, update from the application, Windows installer and
  Linux AppImage built by GitHub Actions.

Not in 1.0: music/screen sync (Entertainment streaming API over DTLS), geofencing
(depends on the phone and the cloud), remote access outside the local network.

## 2. What the local API offers

Everything above goes through the bridge locally. The API is HTTPS on the bridge
(`https://<ip>/clip/v2/...`), authenticated with an application key obtained by
pressing the bridge's link button.

| Need | Local mechanism (CLIP v2) | Note |
| --- | --- | --- |
| Find a bridge | mDNS `_hue._tcp.local`, confirmed with `GET /api/0/config` (no key: `bridgeid`, model, version) | `discovery.meethue.com` is an internet service of Signify, rate limited: optional, off by default |
| Add a bridge | `POST /api` with `devicetype` and `generateclientkey: true`, after pressing the link button | Returns the application key (`hue-application-key` header) and a `clientkey` |
| Control lights | `PUT /resource/light/{id}`: `on`, `dimming`, `color_temperature`, `color.xy`, `effects`, `dynamics` | About 10 commands/s per light |
| Control a room or zone | `PUT /resource/grouped_light/{id}` | About 1 command/s: coalesce |
| Rooms and zones | `room`, `zone`: GET, POST, PUT, DELETE | A light is in one room, in any number of zones |
| Pair new devices | `PUT /resource/zigbee_device_discovery/{id}` with `action_type: search`, optional `search_codes` (serial numbers, max 10) and install codes | Status `active` while searching, then `ready`; new devices arrive on the event stream |
| Manage devices | `device`: rename, `identify`, delete | Firmware status in `device_software_update` |
| Scenes | `scene`: GET, POST, PUT, DELETE, `recall`, palette for dynamic scenes; `smart_scene` for time-based scenes | Stored in the bridge, shared with the Hue app and switches |
| Automations | `behavior_script` (bridge templates with a JSON schema) and `behavior_instance`: GET, POST, PUT, DELETE | The same automations as the Hue app's |
| Live updates | SSE `GET /eventstream/clip/v2` | At most one event container per second |

API v1 (`/api/<key>/...`) is legacy: LightDeck uses it only for pairing
(`POST /api`) and identification (`/api/0/config`), as the official guide does.

## 3. Architecture and stack

Rust (edition 2024, Cargo workspace), Slint interface with the software renderer,
Tokio, MIT OR Apache-2.0. The Hue client is written in the project, to own TLS and
error handling.

| Path | Content |
| --- | --- |
| `app` | Slint window, screens, theme, i18n, settings, tray icon, update |
| `crates/hue` | CLIP v2 client: serde types, typed requests, rate-limited command queue, SSE stream, in-memory bridge state |
| `crates/discovery` | mDNS (`mdns-sd`), manual entry, optional Signify discovery |
| `crates/store` | Settings (TOML) and secrets (system keyring) |
| `tools/fake-bridge` | Simulated bridge on the local network (HTTPS, SSE, virtual link button) |
| `tools/huectl` | Command-line remote to exercise the API |
| `packaging` | WiX (MSI), AppImage, Linux archive, Arch PKGBUILD |

- **State**: one `GET /clip/v2/resource` at start-up, then the SSE stream keeps it
  current (`add`, `update`, `delete`). The interface reads one in-memory state.
- **Commands**: one queue per resource respects the limits (10/s per light, 1/s per
  group). While a slider is dragged only the latest value is sent (coalescing), with
  the optimistic intent model of MuseControl.
- **Dependencies**: `reqwest` with rustls (HTTP/2, custom certificate verifier),
  `serde`/`serde_json`, `mdns-sd`, `keyring`, `slint`, `tokio`,
  `thiserror`/`anyhow`; `cargo-deny` in CI.

## 4. Security

- **Bridge certificate**: recent bridges present a certificate signed by a Signify
  CA: "root-bridge" (Philips Hue) for the square bridge, "Hue Root CA 01" (Signify
  Hue) for the Bridge Pro. LightDeck embeds both roots and checks that the
  certificate's CN is the bridge id, since it connects by IP. TLS verification is
  never turned off.
- **Old firmware**: a self-signed certificate is accepted only after explicit
  confirmation, then its SHA-256 fingerprint is pinned; any later change blocks the
  connection with a clear message.
- **Secrets**: the application key and `clientkey` live in the system keyring
  (Windows Credential Manager, Secret Service on Linux), never in the settings file
  or the logs. Without a keyring: a file with mode 600 and a warning.
- **Forget a bridge**: removes the local key and explains how to revoke it on the
  bridge.
- **Network**: no internet calls by default; only the update check (GitHub, can be
  turned off) and the optional Signify discovery.
- **Bridge input**: names and responses are untrusted data: bounded sizes, strict
  deserialization.
- **Code**: no `unsafe` outside wrapped Windows calls, `clippy -D warnings`,
  `cargo-deny` (licenses, RustSec advisories), security review before each release.
- **Repository**: no personal data, IP addresses, bridge ids or keys; screenshots use
  the simulated bridge.

## 5. Interface and languages

A sober dark interface, no Material: flat surfaces, one accent colour, careful
typography, the lights' real colours as the main visual element. MuseControl's UI
guidelines apply as they are (react at once then confirm, 4 px grid, the window
belongs to the user, drawn icons, checks at three window sizes).

- **Layout**: sidebar (Rooms, Zones, Scenes, Automations, Devices, Settings),
  content on the right, status line at the bottom.
- **Rooms**: one card per room: switch, brightness slider, gradient of the current
  colours, favourite scenes. Inside a room: each light with its switch and slider.
- **Colour picker**: colour wheel clipped to the light's real gamut (A, B or C, from
  the API), white temperature slider (mireds shown as kelvins), recent swatches.
  RGB to xy conversion tested in `crates/hue`.
- **Theme**: dark by default, light as an option, or follow the system. An open
  interface font (OFL) embedded.
- **Languages**: French and English from 1.0, with MuseControl's mechanism: Slint
  texts marked `@tr()`, gettext `.po` files embedded, Auto / Français / English in
  the settings. Names coming from the bridge are data and are not translated.

## 6. Features in detail

### Bridges

1. First start: mDNS search for a few seconds; each bridge found is confirmed with
   `/api/0/config`.
2. Manual IP or host name if mDNS is blocked; Signify discovery offered last, saying
   it goes through the internet.
3. Pairing: the screen asks to press the link button, counts down 30 s and retries
   `POST /api` every 2 s.
4. Several bridges saved, one active at a time. If the IP changes, the bridge is
   found again by its id through mDNS.

### Lights, rooms and zones

- On/off, brightness, white temperature, colour, effects (candle, fire...) when the
  light offers them.
- Create, rename, delete rooms and zones; move a light by drag and drop.
- Unreachable lights shown (`zigbee_connectivity`) without blocking the rest.

### Pairing new devices

1. "Search for devices" starts `zigbee_device_discovery` (`search`) and shows
   progress while the status is `active`.
2. "Add by serial number" (6 characters printed on the bulb) for lights linked to
   another system.
3. Each device found appears live (`add` event): blink it, name it, put it in a room.
4. Device page: model, firmware and available update, identify, remove (with
   confirmation).

### Scenes

- Create a scene from a room's current state ("Capture") or light by light.
- Dynamic scenes: colour palette, speed, brightness.
- Edit, duplicate, delete, recall; favourites per room. Scenes are stored in the
  bridge, so shared with the Hue app and switches.
- Time-based scenes (`smart_scene`): list and recall in 1.0, creation in 1.1.

### Automations

- List of all the bridge's automations (`behavior_instance`) with their template,
  status (`running`, `disabled`, `errored`) and last error.
- Enable/disable in one click, rename, delete.
- Dedicated editors for the common templates: wake up, go to sleep, timer,
  schedule, motion sensor, switches. Each template is read from the bridge
  (`behavior_script`) and the configuration is validated against its JSON schema
  before it is sent.
- Templates without a dedicated editor: read-only view and enable/disable only, so
  a configuration is never corrupted.

### Comfort

- Tray icon with favourite rooms and scenes, global hotkeys (Windows first).
- Start with the system, single instance.
- Update from the application: latest GitHub release, download checked with SHA-256.

## 7. Tests, CI and packaging

- **Unit tests**: deserialization of real CLIP v2 responses (anonymized fixtures),
  colour conversions, command coalescing, certificate checks (Signify roots, CN,
  pinning).
- **Integration tests** against `tools/fake-bridge`: pairing with the virtual
  button, SSE, device search, scenes and automations.
- **UI tests** with Slint's testing backend (hover, drag and drop).
- **`ci` workflow** on each push and pull request, Windows and Linux: `cargo fmt
  --check`, `clippy -D warnings`, `cargo test`, `cargo-deny`.
- **`release` workflow** on a `v*` tag: checks the tag matches the Cargo version,
  creates the release from `docs/release-notes/`, builds the WiX MSI and portable ZIP
  on Windows, the AppImage and `.tar.gz` on Linux (Ubuntu 22.04 for glibc
  compatibility), the source archive, then `SHA256SUMS.txt`.
- **Windows code signing**: a slot in the workflow, enabled once a certificate exists.
- **Docs**: README, CHANGELOG, `docs/UI-GUIDELINES.md`, release notes.

## 8. Milestones

Each step is one tested pull request; 1.0 ships at the end of step 6.

1. **Foundation**: workspace, CI, Slint window skeleton, theme, FR/EN i18n, icon.
2. **Hue client and simulated bridge**: CLIP v2 types, verified TLS, SSE,
   `fake-bridge`, `huectl`.
3. **Discovery and pairing**: mDNS, manual entry, link button, keyring, several
   bridges.
4. **Control**: rooms, zones, lights, colour picker, optimistic UI.
5. **Devices and scenes**: Zigbee search, serial numbers, device management, scene
   editor.
6. **Automations and finish**: list, enable, dedicated editors, tray, built-in
   update, `release` workflow, version 1.0.
7. **After 1.0**: time-based scenes, more languages, Entertainment API (sync).

## 9. Open points

- **Linux tray icon**: needs GTK; Windows only in 1.0, as in MuseControl.

## Sources

- [Hue API v2, Getting started (copy of the official docs)](https://unpkg.com/node-red-contrib-knx-ultimate@4.0.24/tutorial/HUEApiV2/developers.meethue.com/develop/hue-api-v2/getting-started/index.html)
- [Hue API v2, Core concepts (copy of the official docs)](https://unpkg.com/node-red-contrib-knx-ultimate@4.0.24/tutorial/HUEApiV2/developers.meethue.com/develop/hue-api-v2/core-concepts/index.html)
- [OpenHue API](https://github.com/openhue/openhue-api): OpenAPI specification of CLIP v2
- [aiohue](https://github.com/home-assistant-libs/aiohue): `behavior_instance`, `zigbee_device_discovery`, discovery
- [openHAB Hue binding](https://github.com/openhab/openhab-addons/pull/19401): the bridge CA roots
