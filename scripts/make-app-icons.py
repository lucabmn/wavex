#!/usr/bin/env python3

import math
import re
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
ART = ROOT / "dist/icon"
DOCUMENT = ROOT / "dist/macos/Wavex.icon"
ICTOOL = "/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool"

INK = "#141418"
IVORY = "#F4F1EA"
CORNER_OVER_TILE = 185.4 / 824

LIGHT_TILE = ((252, 253, 255), (234, 240, 249))
DARK_TILE = ((24, 28, 39), (8, 10, 16))

# Fitted Wavex W geometry in 1024x1024 space (matching wavex_mark_gen.py)
PARAMS = dict(
    s=0.487, w_bar=37.5, y_top=96.1, y_bot=203.6, y_shelf=170.3, y_notch=129.6,
    x1=41.9, x2=106.8, x3=163.2, x_hook1_end=143.3, x_hook2_end=203.0,
    x_chev_apex=255.2, r_out=6.5, r_in=2.5,
)


def wavex_polys(size=1024, margin_frac=0.6836):
    """Return dense rounded polygon point lists for the Wavex W mark centered in size x size."""
    p = PARAMS
    s, w_bar = p["s"], p["w_bar"]
    y_top, y_bot, y_shelf, y_notch = p["y_top"], p["y_bot"], p["y_shelf"], p["y_notch"]
    x1, x2, x3 = p["x1"], p["x2"], p["x3"]
    x_h1, x_h2, x_apex = p["x_hook1_end"], p["x_hook2_end"], p["x_chev_apex"]
    r_out, r_in = p["r_out"], p["r_in"]

    def dx(y):
        return s * (y - y_top)

    y_mid = (y_top + y_bot) / 2.0
    x_tr = x_apex - s * (y_mid - y_top)
    x_br = x_apex - s * (y_bot - y_mid)
    x_in_apex = x_apex - w_bar
    x_in_notch_right = x_in_apex - s * (y_mid - y_notch)
    x_in_bot = x_in_apex - s * (y_bot - y_mid)

    shapes = [
        ([(x1, y_top), (x1 + w_bar, y_top), (x1 + w_bar + dx(y_shelf), y_shelf),
          (x_h1, y_shelf), (x_h1 - s * (y_bot - y_shelf), y_bot), (x1 + dx(y_bot), y_bot)],
         [r_out, r_out, r_in, 1.5, r_out, r_out]),
        ([(x2, y_top), (x2 + w_bar, y_top), (x2 + w_bar + dx(y_shelf), y_shelf),
          (x_h2, y_shelf), (x_h2 - s * (y_bot - y_shelf), y_bot), (x2 + dx(y_bot), y_bot)],
         [r_out, r_out, r_in, 1.5, r_out, r_out]),
        ([(x3, y_top), (x_tr, y_top), (x_apex, y_mid), (x_br, y_bot),
          (x_in_bot, y_bot), (x_in_apex, y_mid), (x_in_notch_right, y_notch), (x3 + dx(y_notch), y_notch)],
         [r_out] * 8),
    ]

    def sample_poly(pts, radii):
        n = len(pts)
        out = []
        for i in range(n):
            p_prev, pt, p_next = pts[(i - 1) % n], pts[i], pts[(i + 1) % n]
            r = radii[i]
            v1 = (p_prev[0] - pt[0], p_prev[1] - pt[1])
            v2 = (p_next[0] - pt[0], p_next[1] - pt[1])
            l1, l2 = math.hypot(*v1), math.hypot(*v2)
            u1, u2 = (v1[0] / l1, v1[1] / l1), (v2[0] / l2, v2[1] / l2)
            ang = math.acos(max(-1.0, min(1.0, u1[0] * u2[0] + u1[1] * u2[1])))
            if r <= 0 or ang > math.pi - 1e-4 or ang < 1e-4:
                out.append(pt)
                continue
            t = min(r / math.tan(ang / 2.0), l1 * 0.49, l2 * 0.49)
            r_eff = t * math.tan(ang / 2.0)
            p1 = (pt[0] + u1[0] * t, pt[1] + u1[1] * t)
            p2 = (pt[0] + u2[0] * t, pt[1] + u2[1] * t)
            bis = (u1[0] + u2[0], u1[1] + u2[1])
            bl = math.hypot(*bis)
            bis = (bis[0] / bl, bis[1] / bl)
            dc = r_eff / math.sin(ang / 2.0)
            c = (pt[0] + bis[0] * dc, pt[1] + bis[1] * dc)
            a1, a2 = math.atan2(p1[1] - c[1], p1[0] - c[0]), math.atan2(p2[1] - c[1], p2[0] - c[0])
            da = a2 - a1
            if (-u1[0]) * u2[1] - (-u1[1]) * u2[0] > 0:
                while da < 0:
                    da += 2 * math.pi
            else:
                while da > 0:
                    da -= 2 * math.pi
            for k in range(17):
                a = a1 + da * (k / 16)
                out.append((c[0] + r_eff * math.cos(a), c[1] + r_eff * math.sin(a)))
        return out

    raw = [sample_poly(pts, r) for pts, r in shapes]
    all_pts = [pt for poly in raw for pt in poly]
    min_x, max_x = min(q[0] for q in all_pts), max(q[0] for q in all_pts)
    min_y, max_y = min(q[1] for q in all_pts), max(q[1] for q in all_pts)
    cx0, cy0 = (min_x + max_x) / 2.0, (min_y + max_y) / 2.0
    k = (size * margin_frac) / (max_x - min_x)
    tx, ty = size / 2.0 - cx0 * k, size / 2.0 - cy0 * k
    return [[(q[0] * k + tx, q[1] * k + ty) for q in poly] for poly in raw]


def render_mark_mask(size, margin_frac=0.82, ss=4):
    polys = wavex_polys(size * ss, margin_frac=margin_frac)
    im = Image.new("L", (size * ss, size * ss), 0)
    draw = ImageDraw.Draw(im)
    for poly in polys:
        draw.polygon(poly, fill=255)
    return im.resize((size, size), Image.LANCZOS)


def render_mark_gradient(size, margin_frac=0.82, c0=(0, 232, 255), c1=(3, 77, 255)):
    mask = render_mark_mask(size, margin_frac=margin_frac, ss=4)
    out = Image.new("RGBA", (size, size))
    mp = mask.load()
    op = out.load()
    pad = size * (1.0 - margin_frac) / 2.0
    span = size * margin_frac
    for y in range(size):
        for x in range(size):
            a = mp[x, y]
            if a == 0:
                continue
            t = max(0.0, min(1.0, ((x - pad) / span) * 0.78 + ((y - size * 0.25) / (size * 0.5)) * 0.22))
            op[x, y] = (
                round(c0[0] + (c1[0] - c0[0]) * t),
                round(c0[1] + (c1[1] - c0[1]) * t),
                round(c0[2] + (c1[2] - c0[2]) * t),
                a,
            )
    return out


def render_mark_solid(size, rgb, margin_frac=0.82):
    mask = render_mark_mask(size, margin_frac=margin_frac, ss=4)
    out = Image.new("RGBA", (size, size), rgb + (0,))
    out.putalpha(mask)
    return out


def inset(icon, size, tile):
    canvas = Image.new("RGBA", (size, size))
    scaled = icon.resize((tile, tile), Image.LANCZOS)
    at = (size - tile) // 2
    canvas.alpha_composite(scaled, (at, at))
    return canvas


def macos_before_26(dark):
    shadow_base = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    draw = ImageDraw.Draw(shadow_base)
    draw.rounded_rectangle((100, 112, 924, 936), radius=824 * CORNER_OVER_TILE, fill=(0, 0, 0, 90))
    shadow = shadow_base.filter(ImageFilter.GaussianBlur(14))
    shadow.alpha_composite(inset(dark, 1024, 824))
    return shadow


def windows_ico(dark, path):
    frames = []
    for size in (16, 24, 32, 48, 64, 128, 256):
        tile = size - 2 * round(size / 32)
        if size <= 48:
            # Render ultra-crisp tile + bold W mark at small Windows taskbar sizes
            bg = Image.new("RGBA", (size * 4, size * 4), (0, 0, 0, 0))
            d = ImageDraw.Draw(bg)
            t4 = tile * 4
            at4 = (size * 4 - t4) // 2
            d.rounded_rectangle(
                (at4, at4, at4 + t4, at4 + t4),
                radius=t4 * CORNER_OVER_TILE,
                fill=(16, 20, 30, 255),
            )
            frame = bg.resize((size, size), Image.LANCZOS)
            mark = render_mark_gradient(size, margin_frac=0.72)
            frame.alpha_composite(mark)
            frames.append(frame)
        else:
            frames.append(inset(dark, size, tile))
    frames[-1].save(
        path,
        format="ICO",
        sizes=[f.size for f in frames],
        append_images=frames[:-1],
        bitmap_format="png",
    )


def ictool_render(platform, rendition, out_path):
    subprocess.run(
        [ICTOOL, str(DOCUMENT), "--export-image", "--output-file", str(out_path), "--platform", platform,
         "--rendition", rendition, "--width", "1024", "--height", "1024", "--scale", "1"],
        capture_output=True,
        check=True,
    )
    return Image.open(out_path).convert("RGBA")


def ios_render(rendition, tile, work):
    raw = ictool_render("iOS", rendition, Path(work) / f"ios-{rendition}.png")
    top, bottom = tile
    ramp = Image.new("RGBA", (1, 1024))
    for y in range(1024):
        ramp.putpixel((0, y), tuple(round(a + (b - a) * y / 1023) for a, b in zip(top, bottom)) + (255,))
    square = ramp.resize((1024, 1024))
    # Keep only the inner region (mark + soft shadow) so ictool's outer squircle border never peeks into iOS corners
    px = raw.load()
    for y in range(1024):
        for x in range(1024):
            d_edge = min(x, y, 1023 - x, 1023 - y)
            if d_edge < 110:
                r, g, b, a = px[x, y]
                fade = max(0.0, min(1.0, (d_edge - 75) / 35.0))
                px[x, y] = (r, g, b, round(a * fade))
    # Slightly replace interior pixels only around the mark (fade out tile background difference cleanly)
    # Better yet: draw clean W + extract only mark+shadow region (y in 250..774, x in 90..934)
    square2 = ramp.resize((1024, 1024))
    crop_mask = Image.new("L", (1024, 1024), 0)
    cd = ImageDraw.Draw(crop_mask)
    cd.rounded_rectangle((96, 260, 928, 764), radius=96, fill=255)
    crop_mask = crop_mask.filter(ImageFilter.GaussianBlur(24))
    # Blend raw over square2 using crop_mask (which is 0 everywhere outside the central mark+shadow box)
    blended = Image.composite(raw, square2, crop_mask)
    return blended.convert("RGB")


def main():
    with tempfile.TemporaryDirectory() as work:
        dark = ictool_render("macOS", "Dark", Path(work) / "macos-dark.png")
        light = ictool_render("macOS", "Default", Path(work) / "macos-default.png")
        dark.save(ART / "wavex-solid-macos-Dark.png")
        light.save(ART / "wavex-solid-macos-Default.png")

        macos_before_26(dark).save(ROOT / "dist/macos/icon-1024.png")
        inset(dark, 1024, 896).save(ROOT / "dist/wavex.png")
        windows_ico(dark, ROOT / "dist/windows/wavex.ico")

        ios = ROOT / "apps/ios/Wavex/Assets.xcassets/AppIcon.appiconset"
        light_icon = ios_render("Default", LIGHT_TILE, work)
        dark_icon = ios_render("Dark", DARK_TILE, work)
        light_icon.save(ios / "AppIcon1024.png")
        dark_icon.save(ios / "AppIcon1024-dark.png")

        tinted = Image.new("RGBA", (1024, 1024), (0, 0, 0, 255))
        tinted.alpha_composite(render_mark_solid(1024, (255, 255, 255), margin_frac=0.72))
        tinted.convert("RGB").save(ios / "AppIcon1024-tinted.png")

        site = ROOT / "apps/landing/public/assets"
        render_mark_gradient(128, margin_frac=0.90).save(site / "wavex-favicon-light.png")
        render_mark_gradient(128, margin_frac=0.90).save(site / "wavex-favicon-dark.png")
        dark_icon.resize((180, 180), Image.LANCZOS).save(site / "wavex-app-icon.png")

        favicons = ROOT / "apps/zgx/ui/assets/favicons"
        inset(dark, 64, 60).save(favicons / "wavex.png")
        light_icon.resize((64, 64), Image.LANCZOS).save(favicons / "ios.png")
        print("All Wavex app icons generated successfully.")


if __name__ == "__main__":
    main()
