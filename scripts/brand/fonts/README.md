# Fonts

`SpaceGrotesk-Variable.ttf` — Space Grotesk, SIL Open Font License 1.1
(https://github.com/floriankarsten/space-grotesk). Used only by `scripts/brand/render.py`
to draw brand assets; it is not shipped in the `vibe` binary.

JetBrains Mono and Inter are not stored here. `scripts/brand/render.py` reads
`/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-{Regular,Medium,ExtraBold}.ttf` and
`/usr/share/fonts/opentype/inter/Inter-Regular.otf`. All three JetBrains Mono weights are
required. If the fonts live elsewhere, the script fails with the missing path; edit the `JB`
and `INTER` constants near the top of `render.py`.
