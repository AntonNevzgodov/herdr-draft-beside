#!/usr/bin/env bash
# Writes the image fixtures (imaging.rs's tests) and, next to each,
# ImageMagick's reading of it:
# <name>.rgba, every frame's RGBA pixels one after the other (GIFs composited
# the way they're shown), and for GIFs <name>.delays, each frame's delay in
# 1/100 s. Needs ImageMagick; the tests themselves don't. Run it from
# anywhere after changing the fixtures.
set -euo pipefail
cd "$(dirname "$0")"
rm -f ./*.png ./*.gif ./*.rgba ./*.delays

# 9x9 (odd, so interlacing leaves some passes short), a colour per pixel
# with alpha falling off to the bottom right
colour=(-size 9x9 xc:none -channel R -fx 'i/8' -channel G -fx 'j/8' -channel B -fx '0.8'
  -channel A -fx '1-(i+j)/24' +channel)
grey=(-size 9x9 xc:none -channel RGB -fx '(i*9+j)/80' -channel A -fx '1-(i+j)/24' +channel)

magick "${colour[@]}" -define png:color-type=6 -depth 8 png:rgba8.png
magick "${colour[@]}" -alpha off -define png:color-type=2 -depth 8 png:rgb8.png
magick "${colour[@]}" -define png:color-type=6 -depth 16 png:rgba16.png
magick "${colour[@]}" -define png:color-type=6 -depth 8 -interlace PNG png:rgba8-interlaced.png
# A palette with a transparent entry (tRNS): alpha all or nothing
magick "${colour[@]}" -channel A -threshold 60% +channel png8:palette8.png
magick "${grey[@]}" -alpha off -define png:color-type=0 -depth 8 png:grey8.png
magick "${grey[@]}" -define png:color-type=4 -depth 8 png:grey-alpha8.png
magick "${grey[@]}" -alpha off -define png:color-type=0 -depth 16 png:grey16.png
# Three colours and a transparent one in two bits each; black and white in one
magick -size 9x9 xc:'#3c78d8' -fill '#e06666' -draw 'rectangle 0,0 3,3' -fill '#ffd966' -draw 'rectangle 5,5 8,8' \
  -alpha set -channel A -fx 'j == 8 && i < 3 ? 0 : 1' +channel -define png:bit-depth=2 png8:palette2.png
magick -size 9x9 pattern:checkerboard -scale 300% -crop 9x9+0+0 +repage -threshold 50% \
  -define png:color-type=0 -define png:bit-depth=1 png:grey1.png

# An animation ImageMagick optimises into partial frames over transparency,
# with every disposal it picks
magick -delay 7 -dispose background \
  \( -size 24x16 xc:none -fill '#2e33ff' -draw 'circle 8,8 8,2' \) \
  \( -size 24x16 xc:none -fill '#2e33ff' -draw 'circle 12,8 12,2' -fill '#ff8800' -draw 'rectangle 0,0 3,3' \) \
  \( -size 24x16 xc:none -fill '#ff8800' -draw 'rectangle 0,0 3,3' -fill '#00aa55' -draw 'rectangle 16,8 23,15' \) \
  \( -size 24x16 xc:none -fill '#00aa55' -draw 'rectangle 16,8 23,15' \) \
  -layers optimize optimised.gif
# Frames placed off the corner, each cleared to transparent after it shows
magick -dispose background -delay 9 \( -size 20x14 xc:none -fill '#2e33ff' -draw 'circle 10,7 10,1' -repage 20x14+0+0 \) \
  \( -size 6x5 xc:'#ff8800' -repage 20x14+2+3 \) \( -size 7x7 xc:'#00aa55' -repage 20x14+12+6 \) background.gif
magick -delay 12 \( -size 17x11 gradient:'#2e33ff-#ffffff' \) \( -size 17x11 gradient:'#ff8800-#000000' \) \
  -interlace GIF interlaced.gif

for f in ./*.png ./*.gif; do
  name="${f%.*}"
  magick "$f" -coalesce -depth 8 rgba:"$name.rgba"
done
for f in ./*.gif; do
  magick identify -format '%T\n' "$f" >"${f%.gif}.delays"
done
