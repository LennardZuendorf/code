# vibe-logo

Development tool that renders the `vibe` wordmark to `docs/img/logo.svg`. It is
not part of the shipped `vibe` binary: `fontdue` is a dependency of this crate
only, and the generated SVG contains pixels, not text.

## Font

`assets/PressStart2P-Regular.ttf` is **Press Start 2P** by The Press Start 2P
Project Authors, licensed under the **SIL Open Font License, Version 1.1**
(`assets/OFL.txt`). It is vendored so the wordmark can be regenerated offline
and deterministically. The font is used only by this build-time dev tool; it is
not embedded in the SVG and is not linked into `vibe`.

## Output

- the word `vibe` rasterised from the font, thresholded at alpha 128 so every
  pixel is either ink or ground (no antialiasing);
- a rainbow gradient sampled from the existing orange → yellow → green → teal →
  blue → purple ramp;
- a white 1-pixel keyline: a true eight-neighbour dilation of the ink;
- a grey shadow extrusion, one pixel down-right of the keyline;
- a `#0b1020` ground;
- one `<rect>` per pixel with `shape-rendering="crispEdges"`.

The font is rasterised at 24 px. At its 8 px design size, and at 16 px, the
counters are only 1-2 px tall: a 1 px dilation fills them and the `e` becomes a
solid block with white slots. At 24 px the same design has 6 px stems and 3 px
counters, so the keyline reads while every aperture stays open, and the strokes
stay in the 5-6 px range the wordmark is modelled on.

## Run

```sh
cargo run -p vibe-logo   # writes docs/img/logo.svg
cargo test -p vibe-logo
```
