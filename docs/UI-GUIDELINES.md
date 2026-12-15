# UI guidelines

The app is a finished product, not a prototype. These rules apply to every screen and
every change; a change that breaks one is not done.

## 1. Look

- Sober, with depth, like the front panel of an audio plug-in; never flat, never
  Material (no ripples, floating buttons or coloured slabs).
- Light comes from above. Raised panels and keys: a top-to-bottom gradient, a dark
  outline, a light line on their top edge (`Bevel`), a soft shadow under them.
  Wells sunk into a panel (choices, the current page, status pills): darker, a shaded
  top edge, a light line under their bottom edge. Separations are grooves (`Groove`):
  a dark line over a light one.
- One accent colour (`Theme.accent`, a warm lamp light) marks what is selected or
  active, often with a lit lamp (`Led`) and its glow; the lamps' own colours are the
  only other colours on screen.
- Every colour, gradient, radius and size comes from `Theme`; the dark and light
  themes are the same design with other values. Check both.
- One interface font (Inter, embedded). Sizes: 24 page title, 19 empty-state title,
  14 body, 12.5 notes, 12 card titles.
- Symbols are drawn paths from `Icons` (24 x 24, 1.8 px strokes), never characters.

## 2. Optimistic UI: react at once, confirm later

- Every user action updates the window **immediately**: the switch, the slider, the
  colour. No control waits for a round trip to the bridge.
- Until the bridge confirms, the control shows a **pending** state.
- A confirmation never overwrites a **newer** local intent (a slider still being
  dragged, a second change meanwhile).
- On refusal or timeout the control goes back to what the bridge reports, with a
  short notice saying why.

## 3. Layout

- One vertical rhythm on a 4 px grid; paddings, gaps and radii from `Theme`.
- Rows of controls are centred on one axis with the layout (`alignment`, fixed
  heights), never with hand-computed `y`.
- Text never changes the size of its container: fixed or flexible widths with
  `elide` or `word-wrap`. A long room or scene name must not move other controls.
- Elements shown on hover fade (`opacity`) rather than appear, so nothing moves.

## 4. The window belongs to the user

- Content never resizes the window: only `min-width` / `min-height` on the window.
- Every scrolling area sets its own size limits (`min-*`, `preferred-*`, `max-*`), so
  a page never reaches the window. Scrolling is with the wheel, never by dragging.
- Resizing works from every edge and corner, down to the minimum size (880 x 560).

## 5. Texts

- Written in French in the `.slint` files with `@tr()`; English in
  `app/translations/en/LC_MESSAGES/lightdeck.po`. `cargo test` fails when a text has
  no English.
- Names coming from the bridge (rooms, scenes, lamps) are data: never translated.

## 6. Self-check before delivering

- Screenshots at **1080x600**, **1280x860** and **1920x1080** of every screen and state
  touched, in the dark and light themes, in French and English.
- Pointer behaviour is checked by `app/src/ui_tests.rs` with Slint's testing backend;
  extend it when adding such behaviour.
