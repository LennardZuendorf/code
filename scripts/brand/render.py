#!/usr/bin/env python3
"""Vibe Kit brand asset generator (v6, ink & volt). Deterministic: fixed seeds.

Usage: python3 scripts/brand/render.py [icons|header|social|banner|all]
Needs: Pillow, numpy. banner.gif is a 960x480, 6-fps, 8-colour re-encode of the 12-fps sim (banner-still.png stays 1280x640). Fonts: scripts/brand/fonts (Space Grotesk) + system JetBrains Mono, Inter.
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
BAYER = TOK["pixelFade"]["bayer4x4"]

SG = os.path.join(ROOT, "scripts", "brand", "fonts", "SpaceGrotesk-Variable.ttf")
JB = "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-{}.ttf"
INTER = "/usr/share/fonts/opentype/inter/Inter-Regular.otf"


def sg(size):
    f = ImageFont.truetype(SG, size)
    f.set_variation_by_axes([700])
    return f


def jb(size, w="Regular"):
    return ImageFont.truetype(JB.format(w), size)


def inter(size):
    return ImageFont.truetype(INTER, size)


def text_w(d, s, font, track=0.0):
    return sum(d.textlength(ch, font=font) + track for ch in s) - track if s else 0


def draw_text(d, xy, s, font, fill, track=0.0):
    x, y = xy
    for ch in s:
        d.text((x, y), ch, font=font, fill=fill)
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
        "icon-volt.svg": (hx("volt"), hx("ink"), hx("ink")),
        "icon-paper.svg": (hx("paper"), hx("ink"), hx("ink")),
    }
    for name, (t, v, c) in variants.items():
        open(os.path.join(BRAND, name), "w").write(icon_svg(t, v, c))
    for px in (16, 32, 64, 180, 512):
        icon_img(px).save(os.path.join(BRAND, f"icon-{px}.png"))
    icon_img(64).save(os.path.join(BRAND, "favicon.ico"), sizes=[(16, 16), (32, 32)])
    # the ico source must be the larger frame so 16/32 are both resampled from it
    icon_img(512).save(os.path.join(BRAND, "favicon.ico"), sizes=[(16, 16), (32, 32)])
    os.makedirs(IMG, exist_ok=True)
    icon_img(512).save(os.path.join(IMG, "logo.png"))


# ---------- pixel fade ----------
def fade_cells(w, h, cell, vertical=False, seed=7):
    """Yield (x, y, colour) for the fade band; pos runs 0->1 left->right (or top->bottom)."""
    rnd = random.Random(seed)
    bw, bwt = TOK["pixelFade"]["bayerWeight"], TOK["pixelFade"]["randWeight"]
    cols, rows = math.ceil(w / cell), math.ceil(h / cell)
    for j in range(rows):
        for i in range(cols):
            pos = (j + 0.5) / rows if vertical else (i + 0.5) / cols
            t = pos ** TOK["pixelFade"]["rampExponent"]
            v = (BAYER[(i % 4) * 4 + (j % 4)] + 0.5) / 16 * bw + rnd.random() * bwt
            if v < t:
                yield i * cell, j * cell, C["volt"]
            elif v < t + TOK["pixelFade"]["dimBand"]:
                yield i * cell, j * cell, C["volt-dim"]


def draw_fade(d, x0, y0, w, h, cell=4, vertical=False, seed=7):
    for x, y, col in fade_cells(w, h, cell, vertical, seed):
        d.rectangle((x0 + x, y0 + y, x0 + x + cell - 1, y0 + y + cell - 1), fill=col)


def dot_grid(d, x0, y0, w, h, step=16, sz=2):
    for y in range(y0, y0 + h, step):
        for x in range(x0, x0 + w, step):
            d.rectangle((x, y, x + sz - 1, y + sz - 1), fill=C["dot"])


def wordmark(d, x, y_base, size, suffix=True):
    """Draw 'vibe' (+ '/kit'); y_base is the baseline. Returns right edge."""
    f = sg(size)
    d.text((x, y_base), "vibe", font=f, fill=C["paper"], anchor="ls")
    # tracking -0.05em: draw glyph by glyph
    return x


def wordmark_tracked(d, x, y_base, size, suffix=True, vfill=None):
    f = sg(size)
    track = -0.05 * size
    cx = x
    for ch in "vibe":
        d.text((cx, y_base), ch, font=f, fill=vfill or C["paper"], anchor="ls")
        cx += d.textlength(ch, font=f) + track
    if suffix:
        fs = jb(int(size * 0.4), "Medium")
        d.text((cx + size * 0.04, y_base), "/kit", font=fs, fill=C["smoke"], anchor="ls")
        cx += size * 0.04 + d.textlength("/kit", font=fs)
    return cx


def paste_icon(im, x, y, px):
    im.paste(icon_img(px), (x, y), icon_img(px))


# ---------- header ----------
def build_header(scale=2):
    W, H = 1280, 320
    im = Image.new("RGB", (W * scale, H * scale), C["ink"])
    s = scale
    d = ImageDraw.Draw(im)
    panel_w, fade_w = 340, 48
    left = W - panel_w
    # dot grid on the ink area
    for y in range(0, H, 16):
        for x in range(0, left - fade_w, 16):
            d.rectangle((x * s, y * s, (x + 2) * s - 1, (y + 2) * s - 1), fill=C["dot"])
    draw_fade(d, (left - fade_w) * s, 0, fade_w * s, H * s, cell=4 * s)
    d.rectangle((left * s, 0, W * s, H * s), fill=C["volt"])
    # icon + wordmark, vertically centred as a block (icon 168, text under)
    icon_px = 168
    block_h = icon_px + 0
    iy = (H - block_h) // 2 - 10
    big = icon_img(icon_px * s)
    im.paste(big, (64 * s, iy * s), big)
    tx = (64 + icon_px + 36) * s
    wordmark_tracked(d, tx, (iy + 120) * s, 148 * s)
    f = jb(15 * s)
    cx = tx
    d.text((cx, (iy + 160) * s), "$", font=f, fill=C["volt"], anchor="ls")
    cx += d.textlength("$ ", font=f)
    d.text((cx, (iy + 160) * s), "spec · flow · steer · sync · task", font=f, fill=C["smoke"], anchor="ls")
    # volt panel
    px = left + 40
    label(d, (px * s, 40 * s), "// any agent · any surface", 12 * s, C["ink"])
    fh = sg(42 * s)
    for n, line in enumerate(("Vibe coding,", "with a spine.")):
        d.text((px * s, (H - 40 - 40 + n * 40 - 40) * s + 40 * s), line, font=fh, fill=C["ink"], anchor="ls")
    im.save(os.path.join(IMG, "header.png"))
    return im


# ---------- social preview ----------
HOSTS = [("claude code", "plugin"), ("codex", "plugin"), ("droid", "plugin"),
         ("opencode", "hook shim"), ("hermes", "config"), ("AGENTS.md", "rules")]


def build_social():
    W, H, s = 1280, 640, 1
    im = Image.new("RGB", (W, H), C["ink"])
    d = ImageDraw.Draw(im)
    left_w, fade_w = 736, 48
    dot_grid(d, 0, 0, left_w - fade_w, H)
    draw_fade(d, left_w - fade_w, 0, fade_w, H, cell=4)
    d.rectangle((left_w, 0, W, H), fill=C["volt"])
    pad = 56
    big = icon_img(48)
    im.paste(big, (pad, 44), big)
    wordmark_tracked(d, pad + 48 + 14, 44 + 38, 40)
    r = left_w - fade_w - 24
    f = jb(12)
    s_ = "OPEN SOURCE · MIT"
    d.text((r - d.textlength(s_, font=f) - 12 * 0.08 * len(s_), 62), s_, font=f, fill=C["smoke"])
    # headline
    fh = sg(96)
    d.text((pad, 250), "Vibe coding,", font=fh, fill=C["paper"], anchor="ls")
    x = pad
    cx = x
    for ch in "with a ":
        d.text((cx, 350), ch, font=fh, fill=C["paper"], anchor="ls")
        cx += d.textlength(ch, font=fh) - 4.8
    for ch in "spine":
        d.text((cx, 350), ch, font=fh, fill=C["volt"], anchor="ls")
        cx += d.textlength(ch, font=fh) - 4.8
    d.rectangle((cx + 8, 350 - 20, cx + 8 + 44, 350 - 4), fill=C["volt"])
    # subline (wrapped to ~560px)
    sub = ("Specs, flows, steering, config and worktrees. One harness-neutral kit, "
           "installed once, running on every agent.")
    fi = inter(20)
    lines, cur = [], ""
    for wd in sub.split():
        t = (cur + " " + wd).strip()
        if d.textlength(t, font=fi) > 560:
            lines.append(cur); cur = wd
        else:
            cur = t
    lines.append(cur)
    for n, ln in enumerate(lines):
        d.text((pad, 392 + n * 30), ln, font=fi, fill=C["body"])
    # command box
    d.rectangle((pad, 520, pad + 300, 576), fill=C["graphite"], outline=C["line"])
    fc = jb(22, "Regular")
    d.text((pad + 20, 548), "$", font=fc, fill=C["volt"], anchor="lm")
    d.text((pad + 46, 548), "vibe install", font=fc, fill=C["paper"], anchor="lm")
    d.rectangle((pad + 46 + d.textlength("vibe install", font=fc) + 6, 536,
                 pad + 46 + d.textlength("vibe install", font=fc) + 18, 560), fill=C["paper"])
    # right panel
    rx, rw = left_w + 40, W - left_w - 80
    label(d, (rx, 44), "// one core → every harness", 12, C["ink"])
    d.rectangle((rx, 84, rx + rw, 170), fill=C["ink"])
    d.text((rx + 20, 128), "vibe", font=sg(40), fill=C["volt"], anchor="lm")
    d.text((rx + 20, 156), "spec · flow · steer · sync · task", font=jb(12), fill=C["smoke"], anchor="lm")
    trunk_x = rx + 12
    d.line((trunk_x, 170, trunk_x, 170 + 36 + 5 * 52), fill=C["ink"], width=3)
    fh2, fm = jb(15, "ExtraBold"), jb(13, "Regular")
    for n, (host, how) in enumerate(HOSTS):
        y = 206 + n * 52
        d.line((trunk_x, y, trunk_x + 20, y), fill=C["ink"], width=3)
        hx = trunk_x + 28
        d.text((hx, y), host, font=fh2, fill=C["ink"], anchor="lm")
        hw = d.textlength(host, font=fh2)
        hw2 = d.textlength(how, font=fm)
        xa, xb = hx + hw + 10, rx + rw - hw2 - 10
        for xx in range(int(xa), int(xb), 8):
            d.rectangle((xx, y, xx + 3, y + 1), fill=C["ink"])
        d.text((rx + rw, y), how, font=fm, fill=C["ink"], anchor="rm")
    label(d, (rx, H - 52), "CLI · MCP · PLUGIN", 12, C["ink"])
    im.save(os.path.join(IMG, "social-preview.png"))


# ---------- banner ----------
BW, BH = 1280, 640
CENTER = (1010, 318)
GRID = 6


def form_cells(kind):
    """Return list of (x, y, is_cursor) cell centres on a 6px grid, centred at CENTER."""
    mask = Image.new("L", (BW, BH), 0)
    d = ImageDraw.Draw(mask)
    cur = Image.new("L", (BW, BH), 0)
    dc = ImageDraw.Draw(cur)
    if kind == "A":
        k = 4.4
        ox, oy = CENTER[0] - 48 * k, CENTER[1] - 48 * k
        d.polygon([(ox + x * k, oy + y * k) for x, y in V_POLY], fill=255)
        x, y, w, h = CURSOR
        dc.rectangle((ox + x * k, oy + y * k, ox + (x + w) * k, oy + (y + h) * k), fill=255)
    else:
        f = sg(200)
        track = -0.05 * 200
        wtxt = sum(d.textlength(c, font=f) + track for c in "vibe") - track
        cw, ch_ = 42, 24
        total = wtxt + 14 + cw
        x0 = CENTER[0] - total / 2
        base = CENTER[1] + 70
        cx = x0
        for c in "vibe":
            d.text((cx, base), c, font=f, fill=255, anchor="ls")
            cx += d.textlength(c, font=f) + track
        dc.rectangle((cx + 14, base - ch_, cx + 14 + cw, base), fill=255)
    cells = []
    for gy in range(0, BH, GRID):
        for gx in range(0, BW, GRID):
            c = (min(gx + GRID // 2, BW - 1), min(gy + GRID // 2, BH - 1))
            if cur.getpixel(c) > 127:
                cells.append((c[0], c[1], True))
            elif mask.getpixel(c) > 127:
                cells.append((c[0], c[1], False))
    return cells


def overlay():
    im = Image.new("RGBA", (BW, BH), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    pad = 56
    big = icon_img(48)
    im.paste(big, (pad, 44), big)
    wordmark_tracked(d, pad + 62, 82, 40)
    fh = sg(96)
    d.text((pad, 250), "Vibe coding,", font=fh, fill=C["paper"] + (255,), anchor="ls")
    cx = pad
    for ch in "with a ":
        d.text((cx, 350), ch, font=fh, fill=C["paper"], anchor="ls"); cx += d.textlength(ch, font=fh) - 4.8
    for ch in "spine":
        d.text((cx, 350), ch, font=fh, fill=C["volt"], anchor="ls"); cx += d.textlength(ch, font=fh) - 4.8
    d.rectangle((cx + 8, 330, cx + 52, 346), fill=C["volt"])
    fi = inter(20)
    for n, ln in enumerate(("Specs, flows, steering, config and worktrees.",
                            "One harness-neutral kit, installed once,",
                            "running on every agent.")):
        d.text((pad, 392 + n * 30), ln, font=fi, fill=C["body"])
    d.rectangle((pad, 520, pad + 300, 576), fill=C["graphite"], outline=C["line"])
    fc = jb(22)
    d.text((pad + 20, 548), "$", font=fc, fill=C["volt"], anchor="lm")
    d.text((pad + 46, 548), "vibe install", font=fc, fill=C["paper"], anchor="lm")
    label(d, (BW - 56 - 300, 44), "// v_ · assembled from pixels", 12, C["volt"])
    t = "claude code · codex · droid · opencode · hermes"
    f13 = jb(13)
    d.text((BW - 56, BH - 44), t, font=f13, fill=C["smoke"], anchor="rm")
    return im


class Sim:
    def __init__(self, n=1700, seed=11):
        r = self.r = random.Random(seed)
        self.p = []
        for i in range(n):
            self.p.append(dict(x=r.uniform(0, BW), y=r.uniform(0, BH), seed=r.uniform(0, 6.28),
                               size=2 if r.random() < 0.55 else 4,
                               col=(0x34, 0x34, 0x3E) if r.random() < 0.18 else (0x1E, 0x1E, 0x25),
                               tx=None, ty=None, k=0.07, cur=False, flash=0, bvx=0, bvy=0))

    def assign(self, cells):
        r = self.r
        order = list(range(len(self.p)))
        r.shuffle(order)
        for p in self.p:
            p["tx"] = None
        for i, idx in enumerate(order):
            p = self.p[idx]
            if i < len(cells):
                p["tx"], p["ty"], p["cur"] = cells[i]
                p["k"] = r.uniform(0.05, 0.10)
            else:
                p["tx"] = None

    def flow(self, t, only_free=False):
        for p in self.p:
            if only_free and p["tx"] is not None:
                continue
            a = math.sin(p["x"] * 0.0035 + t * 0.00025 + p["seed"]) * 1.6 + math.cos(p["y"] * 0.006 - t * 0.0002) * 1.6
            p["x"] = (p["x"] + math.cos(a) * 0.7 + 0.35) % BW
            p["y"] = (p["y"] + math.sin(a) * 0.5) % BH

    def step(self, phase):
        r = self.r
        for p in self.p:
            if phase == "burst":
                p["x"] += p["bvx"]; p["y"] += p["bvy"]
                p["bvx"] *= 0.93; p["bvy"] *= 0.93
            elif p["tx"] is not None:
                p["x"] += (p["tx"] - p["x"]) * p["k"]
                p["y"] += (p["ty"] - p["y"]) * p["k"]
            if phase == "hold" and r.random() < 0.003:
                p["flash"] = 5

    def start_burst(self):
        r = self.r
        for p in self.p:
            a, v = r.uniform(0, 6.283), r.uniform(3, 9)
            p["bvx"], p["bvy"] = math.cos(a) * v, math.sin(a) * v

    def render(self, phase, base):
        im = base.copy()
        d = ImageDraw.Draw(im)
        for p in self.p:
            col = p["col"]
            if phase in ("assemble", "hold") and p["tx"] is not None:
                dist = math.hypot(p["tx"] - p["x"], p["ty"] - p["y"])
                if dist < 1.5:
                    col = C["paper"] if p["cur"] else C["volt"]
                elif dist < 60:
                    col = (0x6F, 0x85, 0x00)
                else:
                    col = (0x3A, 0x3A, 0x44)
                if p["flash"] > 0:
                    col = C["paper"]; p["flash"] -= 1
            x = int(p["x"]) // 2 * 2
            y = int(p["y"]) // 2 * 2
            d.rectangle((x, y, x + p["size"] - 1, y + p["size"] - 1), fill=col)
        return im


GW, GH, GIF_FPS = 960, 480, 6


def build_banner(fps=12, max_mb=0.6):
    base = Image.new("RGBA", (BW, BH), C["ink"] + (255,))
    ov = overlay()
    cellsA, cellsB = form_cells("A"), form_cells("B")
    sim = Sim()
    frames, t = [], 0.0
    dt = 1000 / fps
    phases = (("flow", 2200), ("assemble", 2000), ("hold", 2800), ("burst", 1100))
    still = None
    for form, cells in (("A", cellsA), ("B", cellsB)):
        sim.assign(cells)
        for ph, dur in phases:
            if ph == "burst":
                sim.start_burst()
            n = int(dur / dt)
            for i in range(n):
                # advance at 60fps-equivalent: 5 sim ticks per 12fps frame
                for _ in range(60 // fps):
                    if ph == "flow":
                        sim.flow(t)
                    else:
                        if ph != "burst":
                            sim.flow(t, only_free=True)
                        sim.step(ph)
                    t += 1000 / 60
                frame = sim.render(ph, base)
                frame.alpha_composite(ov)
                frames.append(frame)
                if form == "A" and ph == "hold" and i == n - 1 and still is None:
                    still = frame.copy()
            if ph == "burst":
                for p in sim.p:
                    p["bvx"] = p["bvy"] = 0
    still.convert("RGB").save(os.path.join(IMG, "banner-still.png"))
    out = os.path.join(IMG, "banner.gif")
    keep = [frames[min(len(frames) - 1, round(k * fps / GIF_FPS))] for k in range(int(len(frames) * GIF_FPS / fps))]
    rgb = [f.convert("RGB").resize((GW, GH), Image.LANCZOS) for f in keep]
    pal = Image.new("P", (1, 1))
    ramp = [C[k] for k in ("ink", "smoke", "paper", "volt")] + [(0x6F, 0x85, 0x00), (0x3A, 0x3A, 0x44), (0xC4, 0xC4, 0xCC)]
    flat = [c for rgb_ in ramp for c in rgb_]
    flat += [0, 0, 0] * (256 - len(flat) // 3)
    pal.putpalette(flat)
    idx = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in rgb]
    tr = len(ramp)
    gframes = [idx[0].copy()]
    for i in range(1, len(idx)):
        same = Image.fromarray(((np.array(idx[i]) == np.array(idx[i - 1])) * 255).astype("uint8"), "L")
        g = idx[i].copy()
        g.paste(tr, mask=same)
        gframes.append(g)
    for g in gframes:
        g.putpalette(flat)
    gframes[0].save(out, save_all=True, append_images=gframes[1:], duration=round(100 / GIF_FPS) * 10, loop=0,
                    optimize=False, disposal=1, transparency=tr)
    mb = os.path.getsize(out) / 1e6
    print(f"banner.gif {mb:.3f} MB, {len(keep)} frames")
    return mb


if __name__ == "__main__":
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    if what in ("icons", "all"): build_icons()
    if what in ("header", "all"): build_header()
    if what in ("social", "all"): build_social()
    if what in ("banner", "all"): build_banner()
