#!/usr/bin/env bash
# Screenshots of the public pages, to compare before and after a change: light and dark theme at 375 / 768 / 1280 px.
#   scripts/screenshots.sh <output-dir>
# Needs the service on BASE_URL (default http://localhost:8080: `just run`) with demo data (`just db-seed`) and a local Chrome.
# Chrome only opens the local site; no project code runs here. Pages that need a session (owner view, /admin) are not covered yet.
set -euo pipefail
cd "$(dirname "$0")/.."

out=${1:?usage: scripts/screenshots.sh <output-dir>}
base=${BASE_URL:-http://localhost:8080}
chrome=${CHROME:-google-chrome}
pages=(home:/ stats:/stats profile:/github/octocat styleguide:/styleguide)
widths=(375 768 1280)
# window height per width: taller than any page (the screenshot is the window); the empty tail is trimmed afterwards
declare -A heights=([375]=24000 [768]=18000 [1280]=14000)

mkdir -p "$out"
profile_dir=$(mktemp -d)
trap 'rm -rf "$profile_dir"' EXIT

for entry in "${pages[@]}"; do
    name=${entry%%:*}
    path=${entry#*:}
    for theme in light dark; do
        # Chrome's preferredColorScheme: 0 = dark, 1 = light (checked on the screenshots)
        scheme=1; [ "$theme" = dark ] && scheme=0
        for w in "${widths[@]}"; do
            "$chrome" --headless=new --no-sandbox --disable-gpu --hide-scrollbars \
                --user-data-dir="$profile_dir" \
                --blink-settings=preferredColorScheme="$scheme" \
                --window-size="$w,${heights[$w]}" --virtual-time-budget=4000 \
                --screenshot="$out/${name}-${theme}-${w}.png" "$base$path" >/dev/null 2>&1
            python3 -I - "$out/${name}-${theme}-${w}.png" <<'PY'
import sys
from PIL import Image
path = sys.argv[1]
im = Image.open(path).convert("RGB")
w, h = im.size
xs = range(0, w, 5)

def uniform(y):
    first = im.getpixel((0, y))
    return all(im.getpixel((x, y)) == first for x in xs)

# The footer is pinned to the bottom of the window, so the empty band sits between the content and the footer: collapse it to 64 px.
footer_color = im.getpixel((0, h - 1))
top = h - 1
while top > 0 and all(im.getpixel((x, top - 1)) == footer_color for x in xs):
    top -= 1
# top = first row of the footer's uniform tail; walk up over the footer's own content until the page background starts
while top > 0 and not (uniform(top - 1) and im.getpixel((0, top - 1)) != footer_color):
    top -= 1
bg = im.getpixel((0, top - 1))
end = top
while end > 0 and all(im.getpixel((x, end - 1)) == bg for x in xs):
    end -= 1
gap = 64
if top - end > gap:
    out = Image.new("RGB", (w, end + gap + (h - top)))
    out.paste(im.crop((0, 0, w, end + gap)), (0, 0))
    out.paste(im.crop((0, top, w, h)), (0, end + gap))
    im = out
im.save(path, optimize=True)
PY
            echo "$out/${name}-${theme}-${w}.png"
        done
    done
done
