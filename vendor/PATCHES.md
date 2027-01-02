# Vendored crates

The `[patch.crates-io]` section of the root `Cargo.toml` replaces six published crates with patched copies
under `vendor/`, so beeper-rs can use behavior the upstream crates do not have. The workspace `exclude`s the
directories so cargo does not treat them as members. Each directory's README lists its changes against the
published version and the condition under which the copy can be removed.

- **`vendor/cryoglyph`** — cryoglyph 0.1.0. `TextRenderer::reuse` keeps the glyphs a frame prepared for one more
  frame when no atlas eviction touched them, so unchanged text is not laid out and uploaded again.
  See `vendor/cryoglyph/README.md`.
- **`vendor/iced_graphics`** — iced_graphics 0.14.0. Reads a font family's `+tag` and `@em` parts as an OpenType
  feature and a letter spacing, and centers the lines of an editor whose family name has a `#center` part.
  See `vendor/iced_graphics/README.md`.
- **`vendor/iced_tiny_skia`** — iced_tiny_skia 0.14.1. The iced commit `0553559827` ("Clip quad shadows in
  `tiny-skia` renderer") plus software-renderer correctness and speed fixes. See `vendor/iced_tiny_skia/README`.
- **`vendor/iced_wgpu`** — iced_wgpu 0.14.0. Parses SVGs with an empty font database instead of the system fonts,
  keeps a vector's color-filter alpha, and keeps a text group's prepared glyphs between frames.
  See `vendor/iced_wgpu/README.md`.
- **`vendor/iced_winit`** — iced_winit 0.14.1. Keeps the compositor when the last window closes, applies a
  requested window size at once, and drops redundant `ModifiersChanged` events. See `vendor/iced_winit/README.md`.
- **`vendor/sctk-adwaita`** — sctk-adwaita 0.10.1. Draws the title bar, its buttons, the title, and the window
  shadow with the GTK 3 theme, like Electron's Linux frame. See `vendor/sctk-adwaita/README`.