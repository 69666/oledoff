"""OledOff icon: dark rounded square with a white dot (style of the LedDot icon, corners 30 % tighter).

Usage: python draw.py  -> oledoff.ico (16..256), oledoff.png (256), preview.png
Copy oledoff.ico to oled-lite/oledoff.ico: build.rs embeds it into the exe.
Geometry is in units of a 256 px canvas; every size is drawn at 8x and downscaled,
small sizes (<= 24 px) get a pixel-snapped frame and a larger dot so it stays visible in the tray.
"""
from PIL import Image, ImageDraw, ImageFilter

SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SS = 8  # supersampling

INSET, STROKE, RADIUS = 14, 8, 29          # LedDot: radius 41 -> 29 (-30 %)
FRAME = (90, 90, 95)
BODY_TOP, BODY_BOTTOM = (38, 38, 40), (16, 16, 18)
DOT_C, DOT_R = (180, 77), 23
DOT, DOT_HL = (232, 232, 234), (255, 255, 255)
GLOW_R, GLOW_A = 46, 70


def draw(size):
    small = size <= 24
    k = size * SS / 256  # canvas units -> supersampled pixels
    n = size * SS
    if small:  # snap frame to whole pixels
        inset = round(INSET * size / 256) * SS
        stroke = max(1, round(STROKE * size / 256)) * SS
    else:
        inset, stroke = INSET * k, STROKE * k
    radius = max(RADIUS * k, 1.5 * SS)
    lo, hi = inset, n - inset - 1

    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([lo, lo, hi, hi], radius=radius, fill=FRAME + (255,))

    # body: vertical gradient clipped to the inner rounded rect
    grad = Image.new("RGBA", (n, n))
    gd = ImageDraw.Draw(grad)
    for y in range(n):
        t = y / (n - 1)
        gd.line([(0, y), (n, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(BODY_TOP, BODY_BOTTOM)) + (255,))
    body = Image.new("L", (n, n), 0)
    ImageDraw.Draw(body).rounded_rectangle([lo + stroke, lo + stroke, hi - stroke, hi - stroke],
                                           radius=max(radius - stroke, 0), fill=255)
    img.paste(grad, (0, 0), body)

    cx, cy = DOT_C[0] * k, DOT_C[1] * k
    r = max(DOT_R * k, (size * 0.125) * SS) if small else DOT_R * k
    if not small:  # soft glow around the dot, inside the body only
        glow = Image.new("L", (n, n), 0)
        gr = GLOW_R * k
        ImageDraw.Draw(glow).ellipse([cx - gr * 0.6, cy - gr * 0.6, cx + gr * 0.6, cy + gr * 0.6], fill=GLOW_A)
        glow = glow.filter(ImageFilter.GaussianBlur(gr * 0.35))
        glow = Image.composite(glow, Image.new("L", (n, n), 0), body)
        img.paste(Image.new("RGBA", (n, n), (255, 255, 255, 255)), (0, 0), glow)
    d = ImageDraw.Draw(img)
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=DOT + (255,))
    if not small:
        hr, hx, hy = 7 * k, cx - 5 * k, cy - 9 * k
        d.ellipse([hx - hr, hy - hr, hx + hr, hy + hr], fill=DOT_HL + (255,))
    return img.resize((size, size), Image.LANCZOS)


def preview(frames):
    prev = Image.new("RGB", (640, 300), (40, 40, 40))
    big = frames[256].resize((200, 200), Image.LANCZOS)
    prev.paste(big, (20, 20), big)
    for j, bg in enumerate([(32, 32, 32), (230, 230, 230)]):
        by = 20 + j * 140
        ImageDraw.Draw(prev).rectangle([240, by, 620, by + 120], fill=bg)
        x = 260
        for s in (48, 32, 20, 16):
            prev.paste(frames[s], (x, by + 40), frames[s])
            x += s + 20
        zoom = frames[16].resize((96, 96), Image.NEAREST)
        prev.paste(zoom, (500, by + 12), zoom)
    prev.save("preview.png")


def main():
    frames = {s: draw(s) for s in SIZES}
    frames[256].save("oledoff.png")
    frames[256].save("oledoff.ico", sizes=[(s, s) for s in SIZES],
                     append_images=[frames[s] for s in SIZES if s != 256])
    preview(frames)


if __name__ == "__main__":
    main()
