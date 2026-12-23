"""Draws assets/swarf.ico: a sheet of squares with two that came off. Needs Pillow."""
import sys
from PIL import Image, ImageDraw

ROWS = ["111...", "1111..", "11111.", "111111"]
sizes, frames = [16, 20, 24, 32, 40, 48, 64, 128, 256], []
for s in sizes:
    im = Image.new("RGBA", (s, s))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, s - 1, s - 1), max(2, round(s * 0.18)), fill="#141718")
    pitch = s // 8  # Whole pixels, so the squares stay sharp.
    gap = max(1, round(pitch / 7)) if pitch > 2 else 0
    left = (s - 6 * pitch) // 2
    base = s - left - 4 * pitch if s >= 24 else (s - 6 * pitch) // 2 + 2 * pitch
    def sq(x, y, c):
        d.rectangle((x, y, x + pitch - gap - 1, y + pitch - gap - 1), fill=c)
    for i, row in enumerate(ROWS):
        for k, on in enumerate(row):
            if on == "1":
                sq(left + k * pitch, base + i * pitch, "#BDF52D")
    sq(left + round(3.7 * pitch), base - 2 * pitch, "#BDF52D")
    sq(left + 5 * pitch, base - round(0.7 * pitch), "#8DB924")
    frames.append(im)
frames[-1].save(sys.argv[1], sizes=[(s, s) for s in sizes], append_images=frames[:-1])
