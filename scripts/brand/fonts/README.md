# Fonts

`SpaceGrotesk-Variable.ttf` — Space Grotesk, SIL Open Font License 1.1
(https://github.com/floriankarsten/space-grotesk). Used only by `scripts/brand/render.py`
to draw brand assets; it is not shipped in the `vibe` binary.

JetBrains Mono and Inter are read from the system (`fc-list`); `render.py` fails with the
missing path if they are absent.
