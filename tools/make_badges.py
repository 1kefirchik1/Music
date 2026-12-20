"""Собирает атлас цветных смайликов crates/ui/assets/badges.png из шрифта Noto Color Emoji (OFL/Apache-2.0).
Порядок ячеек: сначала ANIME, затем SYMBOLS из crates/ui/src/badges.rs. Запуск: python3 tools/make_badges.py"""
import io, re, sys
from fontTools.ttLib import TTFont
from PIL import Image

FONT = "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"
CELL, COLS = 64, 10
src = open("crates/ui/src/badges.rs", encoding="utf-8").read()
items = re.findall(r'\("([^"]+)",\s*"[^"]*"\)', src)
font = TTFont(FONT)
cmap = font.getBestCmap()
strike = font["CBDT"].strikeData[0]
rows = (len(items) + COLS - 1) // COLS
atlas = Image.new("RGBA", (COLS * CELL, rows * CELL), (0, 0, 0, 0))
missing = []
for i, badge in enumerate(items):
    ch = [c for c in badge if c not in "\ufe0f\ufe0e"][0]
    name = cmap.get(ord(ch))
    data = strike.get(name) if name else None
    if data is None:
        missing.append(badge)
        continue
    img = Image.open(io.BytesIO(data.imageData)).convert("RGBA")
    img.thumbnail((CELL - 4, CELL - 4), Image.LANCZOS)
    x, y = (i % COLS) * CELL + (CELL - img.width) // 2, (i // COLS) * CELL + (CELL - img.height) // 2
    atlas.paste(img, (x, y))
atlas.save("crates/ui/assets/badges.png", optimize=True)
print(len(items), "значков, без картинки:", missing, file=sys.stderr)
