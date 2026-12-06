#!/usr/bin/env python3
"""Vibe Kit brand asset generator (v8, matrix). Deterministic: fixed seeds.

Usage: python3 scripts/brand/render.py [icons|header|social|banner|all]
Needs: Pillow, numpy. Fonts: scripts/brand/fonts (Space Grotesk) + system JetBrains Mono, Inter.
Two mark renderings: SOLID tile (icons) and MATRIX (header, banner, social: V + cursor lit on a 6 px grid).
"""
import json, math, os, random, sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
BRAND = os.path.join(ROOT, "docs", "brand")
IMG = os.path.join(ROOT, "docs", "img")
TOK = json.load(open(os.path.join(BRAND, "tokens.json")))


def hexrgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


C = {k: hexrgb(v["hex"]) for k, v in TOK["color"].items()}
R = {k: hexrgb(v["hex"]) for k, v in TOK["ramp"].items()}
MX = TOK["matrix"]
TAGLINE = TOK["tagline"]
SUBLINE = TOK["header"]["subline"]

SG = os.path.join(ROOT, "scripts", "brand", "fonts", "SpaceGrotesk-Variable.ttf")
JB = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-{}.ttf"
INTER = "/usr/share/fonts/opentype/inter/Inter-{}.otf"


def sg(size):
    f = ImageFont.truetype(SG, size)
    f.set_variation_by_axes([700])
    return f


def jb(size, w="Regular"):
    return ImageFont.truetype(JB.format(w), size)


def inter(size, w="Regular"):
    return ImageFont.truetype(INTER.format(w), size)


def text_w(d, s, font, track=0.0):
    return sum(d.textlength(ch, font=font) + track for ch in s) - track if s else 0


def draw_text(d, xy, s, font, fill, track=0.0, anchor="la"):
    x, y = xy
    for ch in s:
        d.text((x, y), ch, font=font, fill=fill, anchor=anchor)
        x += d.textlength(ch, font=font) + track
    return x


def label(d, xy, s, size, fill, w="ExtraBold"):
    return draw_text(d, xy, s.upper(), jb(size, w), fill, track=size * 0.08)


# ---------- icons ----------
V_POLY = [(16, 26), (32, 26), (40, 48), (48, 26), (64, 26), (48, 70), (32, 70)]
CURSOR = (68, 58, 14, 12)  # x y w h


def icon_svg(tile, v, cur):
    pts = " ".join(f"{x},{y}" for x, y in V_POLY)
    x, y, w, h = CURSOR
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 96">\n'
        f'  <rect width="96" height="96" rx="14" fill="{tile}"/>\n'
        f'  <polygon points="{pts}" fill="{v}"/>\n'
        f'  <rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{cur}"/>\n'
        "</svg>\n"
    )


def icon_img(px, tile=None, v=None, cur=None, ss=4):
    tile, v, cur = tile or C["ink"], v or C["volt"], cur or C["paper"]
    S = px * ss
    k = S / 96
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, S - 1, S - 1), radius=14 * k, fill=tile)
    d.polygon([(x * k, y * k) for x, y in V_POLY], fill=v)
    x, y, w, h = CURSOR
    d.rectangle((x * k, y * k, (x + w) * k - 1, (y + h) * k - 1), fill=cur)
    return im.resize((px, px), Image.LANCZOS)


def build_icons():
    os.makedirs(BRAND, exist_ok=True)
    hx = lambda n: TOK["color"][n]["hex"]
    variants = {
        "icon.svg": (hx("ink"), hx("volt"), hx("paper")),
        "icon-paper.svg": (hx("paper"), hx("ink"), hx("ink")),
    }
    for name, (t, v, c) in variants.items():
        open(os.path.join(BRAND, name), "w").write(icon_svg(t, v, c))
    for px in (16, 32, 64, 180, 512):
        icon_img(px).save(os.path.join(BRAND, f"icon-{px}.png"))
    # the ico source must be the larger frame so 16/32 are both resampled from it
    icon_img(512).save(os.path.join(BRAND, "favicon.ico"), sizes=[(16, 16), (32, 32)])
    os.makedirs(IMG, exist_ok=True)
    icon_img(512).save(os.path.join(IMG, "logo.png"))


def wordmark_tracked(d, x, y_base, size, track_em=-0.05, suffix_px=None):
    """Draw 'vibe' + '/kit' (smoke, JetBrains Mono 500); y_base is the baseline. Returns right edge."""
    f = sg(size)
    cx = x
    for ch in "vibe":
        d.text((cx, y_base), ch, font=f, fill=C["paper"], anchor="ls")
        cx += d.textlength(ch, font=f) + track_em * size
    fs = jb(suffix_px or int(size * TOK["wordmark"]["suffixScale"]), "Medium")
    d.text((cx + size * 0.04, y_base), "/kit", font=fs, fill=C["smoke"], anchor="ls")
    return cx + size * 0.04 + d.textlength("/kit", font=fs)


# ---------- matrix ----------
class Matrix:
    """Port of the PxMatrix reference: V + cursor lit on a pitch grid, edge fade, ambient greys."""

    COLS = [R["off"], R["dim"], R["mid"], R["warm"], R["lit"], R["cursor"]]
    DUR = [MX["loop"][k] for k in ("idle", "build", "hold", "out")]
    POLY = V_POLY

    def __init__(self, w, h, scale, mx=None, my=None, fade="left", ambient=True, form=True, s=1):
        self.w, self.h, self.s, self.fade, self.ambient = w, h, s, fade, ambient
        C_ = MX["pitch"]
        self.cols, self.rows = w // C_, h // C_
        n = self.cols * self.rows
        cx = w / 2 + 6 if mx is None else mx
        cy = h / 2 if my is None else my
        ox, oy = cx - 49 * scale, cy - 48 * scale
        bayer = TOK_BAYER
        self.mask = np.zeros(n, np.uint8)
        self.th = np.zeros(n)
        self.rnd = np.zeros(n)
        self.ramp = np.zeros(n)
        seed = 7
        f = lambda t: min(1.0, t / MX["edgeFade"]) ** MX["edgeFadeExponent"]
        for j in range(self.rows):
            for i in range(self.cols):
                k = j * self.cols + i
                u = (i * C_ + C_ / 2 - ox) / scale
                v = (j * C_ + C_ / 2 - oy) / scale
                if form:
                    if self._inside(u, v):
                        self.mask[k] = 1
                    elif 68 <= u < 82 and 58 <= v < 70:
                        self.mask[k] = 2
                seed = (seed * 16807) % 2147483647
                self.rnd[k] = seed / 2147483647
                b = (bayer[(j % 4) * 4 + (i % 4)] + 0.5) / 16
                self.th[k] = max(0.0, min(1.0, ((v - 26) / 44) * 0.55 + b * 0.3 + self.rnd[k] * 0.15))
                tx = (i + 0.5) / self.cols
                self.ramp[k] = {"left": f(tx), "right": f(1 - tx), "both": min(f(tx), f(1 - tx))}.get(fade, 1.0)

    @classmethod
    def _inside(cls, x, y):
        c, poly = False, cls.POLY
        j = len(poly) - 1
        for i in range(len(poly)):
            a, b = poly[i], poly[j]
            if (a[1] > y) != (b[1] > y) and x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]:
                c = not c
            j = i
        return c

    def frame(self, phase, p, T, blink=True, sparkle=False):
        """Render one frame. phase 0 idle, 1 build, 2 hold, 3 out; p is progress 0..1; T seconds."""
        s, C_, D = self.s, MX["pitch"], MX["dot"]
        im = Image.new("RGB", (self.w * s, self.h * s), C["ink"])
        d = ImageDraw.Draw(im)
        for j in range(self.rows):
            for i in range(self.cols):
                k = j * self.cols + i
                r, rnd = self.ramp[k], self.rnd[k]
                c = 0
                if self.ambient:
                    nz = (math.sin(i * 0.21 + T * 1.3) + math.sin(j * 0.17 - T * 1.1) + math.sin((i + j) * 0.09 + T * 0.7)) / 6 + 0.5
                    a = (nz * 0.75 + rnd * 0.25) * r
                    c = 0 if a < 0.3 else 1 if a < 0.5 else 2 if a < 0.66 else 3 if a < 0.8 else 1
                if r < 1 and rnd > r:
                    c = -1
                m, th = self.mask[k], self.th[k]
                if m:
                    on = (phase == 1 and p > th) or phase == 2 or (phase == 3 and p < th)
                    if on:
                        c = (2 if phase == 2 and not blink else 5) if m == 2 else 4
                    elif (phase == 1 and p > th - 0.12) or (phase == 3 and p < th + 0.12):
                        c = 3
                    if sparkle and phase == 2 and m == 1 and rnd > 0.996 and math.sin(T * 9 + k) > 0.7:
                        c = 5
                if c < 0:
                    continue
                x, y = i * C_ * s, j * C_ * s
                d.rectangle((x, y, x + D * s - 1, y + D * s - 1), fill=self.COLS[c])
        return im


TOK_BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
HELD_T = 2.0  # ambient phase of the held frame used for stills


# ---------- header ----------
def build_header(s=2):
    W, H = 1280, 320
    im = Image.new("RGB", (W * s, H * s), C["ink"])
    mw = 448
    mat = Matrix(mw, H, 3.4, my=H / 2, ambient=True, s=s)
    im.paste(mat.frame(2, 1, HELD_T), ((W - mw) * s, 0))
    d = ImageDraw.Draw(im)
    big = icon_img(128 * s)
    im.paste(big, (64 * s, (H // 2 - 64) * s), big)
    tx = (64 + 128 + 32) * s
    top = 72
    wordmark_tracked(d, tx, (top + 96) * s, 128 * s, track_em=-0.06, suffix_px=44 * s)
    base = (top + 102 + 14 + 22) * s
    fm = inter(24 * s, "Medium")
    cx = draw_text(d, (tx, base), "Vibe coding with ", fm, C["paper"], anchor="ls")
    cx = draw_text(d, (cx, base), "structure", fm, C["volt"], anchor="ls")
    draw_text(d, (cx, base), ".", fm, C["paper"], anchor="ls")
    f = jb(14 * s)
    sub_y = (top + 102 + 14 + 29 + 14 + 13) * s
    d.text((tx, sub_y), "$", font=f, fill=C["volt"], anchor="ls")
    d.text((tx + d.textlength("$ ", font=f), sub_y), SUBLINE[2:], font=f, fill=C["smoke"], anchor="ls")
    im.save(os.path.join(IMG, "header.png"))
    return im


# ---------- banner / social ----------
BW, BH = 1280, 640
LEFT_W, MAT_W = 704, 576


def build_static_banner():
    im = Image.new("RGB", (BW, BH), C["ink"])
    d = ImageDraw.Draw(im)
    pad, r = 56, LEFT_W - 56
    ic = icon_img(44)
    im.paste(ic, (pad, 44), ic)
    wordmark_tracked(d, pad + 58, 78, 34, suffix_px=16)
    f12 = jb(12)
    s_ = "OPEN SOURCE · MIT"
    draw_text(d, (r - text_w(d, s_, f12, 0.96), 61), s_, f12, C["smoke"], track=0.96)
    fh = sg(80)
    tr = -0.055 * 80

    def run(x, y, txt, fill):
        for ch in txt:
            d.text((x, y), ch, font=fh, fill=fill, anchor="ls")
            x += d.textlength(ch, font=fh) + tr
        return x

    run(pad, 267, "Vibe coding", C["paper"])
    cx = run(pad, 341, "with ", C["paper"])
    cx = run(cx, 341, "structure", C["volt"])
    d.rectangle((cx + 5, 341 - 10, cx + 5 + 33, 341 - 1), fill=C["volt"])
    fi = inter(21)
    for n, ln in enumerate(("Specs, a gated flow, headless review, task workspaces",
                            "and one config store for every agent you use.")):
        d.text((pad, 393 + n * 30.5), ln, font=fi, fill=C["body"], anchor="ls")
    fc = jb(16)
    d.text((pad, 575), "$", font=fc, fill=C["volt"], anchor="ls")
    d.text((pad + d.textlength("$ ", font=fc), 575), "spec \u00b7 flow \u00b7 review \u00b7 task \u00b7 config", font=fc, fill=C["smoke"], anchor="ls")
    return im


def build_social():
    im = build_static_banner()
    mat = Matrix(MAT_W, BH, 4.8, ambient=True)
    im.paste(mat.frame(2, 1, HELD_T), (LEFT_W, 0))
    im.save(os.path.join(IMG, "social-preview.png"))
    return im, mat


GW, GH, GIF_FPS = 960, 480, 8


def build_banner():
    base = build_static_banner()
    mat = Matrix(MAT_W, BH, 4.8, ambient=True)
    still = base.copy()
    still.paste(mat.frame(2, 1, HELD_T), (LEFT_W, 0))
    still.save(os.path.join(IMG, "banner-still.png"))
    frames, T = [], 0.0
    dt = 1.0 / GIF_FPS
    for phase, dur in enumerate(Matrix.DUR):
        n = round(dur * GIF_FPS)
        for i in range(n):
            f = base.copy()
            f.paste(mat.frame(phase, (i + 0.5) / n, T, blink=int(T * 1000 / 530) % 2 == 0, sparkle=True), (LEFT_W, 0))
            frames.append(f)
            T += dt
    # shared palette: still frame plus every ramp colour so no frame loses a tone
    sw = Image.new("RGB", (BW, BH))
    sw.paste(still, (0, 0))
    ImageDraw.Draw(sw).rectangle((0, 0, 8, 8), fill=R["warm"])
    pal = still.quantize(colors=48, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    flat = pal.getpalette()[:48 * 3]
    for c in list(R.values()) + [C["body"], C["smoke"], C["well"]]:
        if tuple(c) not in {tuple(flat[i:i + 3]) for i in range(0, len(flat), 3)}:
            flat += list(c)
    flat += [0, 0, 0] * (256 - len(flat) // 3)
    pal = Image.new("P", (1, 1))
    pal.putpalette(flat)
    out = os.path.join(IMG, "banner.gif")
    rgb = [f.resize((GW, GH), Image.LANCZOS) if (GW, GH) != (BW, BH) else f for f in frames]
    idx = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in rgb]
    tr = 255
    gframes = [idx[0].copy()]
    for i in range(1, len(idx)):
        same = Image.fromarray(((np.array(idx[i]) == np.array(idx[i - 1])) * 255).astype("uint8"), "L")
        g = idx[i].copy()
        g.paste(tr, mask=same)
        gframes.append(g)
    for g in gframes:
        g.putpalette(flat)
    gframes[0].save(out, save_all=True, append_images=gframes[1:], duration=round(1000 / GIF_FPS), loop=0,
                    optimize=False, disposal=1, transparency=tr)
    mb = os.path.getsize(out) / 1e6
    print(f"banner.gif {mb:.3f} MB, {len(frames)} frames, {GW}x{GH}")
    return mb


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("icons", "all"): build_icons()
    if what in ("header", "all"): build_header()
    if what in ("social", "all"): build_social()
    if what in ("banner", "all"): build_banner()
