#!/usr/bin/env python3
"""Build the mascot frames the editor shows beside the Claude box title.

Sources in ~/.local/share/draft-beside/mascot/src/ (under $XDG_DATA_HOME when
set): idle.png, working.gif, done.gif, fail.png (any of them may be a still or
an animated GIF). All frames of a source are cropped to the one box
that holds the content of every frame (so animations don't jiggle), then padded
to the slot's shape, centred, so the mascot fills the slot without cropping.
Near-body shades are snapped to one orange, and every frame is scaled here to
the slot's exact pixel size, so the terminal shows them 1:1 and all mascots get
the same colour regardless of their source resolution.
Writes frames/*.png and frames.json next to src/:
{"<state>": {"frames": ["frames/<state>-00.png", ...], "delays": [ms, ...]}}

Run after replacing a source: python3 scripts/build-mascot.py
"""
import glob
import json
import os
import subprocess

HERE = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share"), "draft-beside", "mascot")
STATES = ["idle", "working", "done", "fail"]
# Slot is COLS x 1 cells; 16x31 px is the measured cell size in Ghostty here
COLS = 3
CELL_W, CELL_H = 16, 31
SLOT_RATIO = COLS * CELL_W / CELL_H
BODY = "#D77757"


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


os.makedirs(os.path.join(HERE, "frames"), exist_ok=True)
for old in glob.glob(os.path.join(HERE, "frames", "*.png")):
    os.remove(old)

manifest = {}
for state in STATES:
    src = next(iter(glob.glob(os.path.join(HERE, "src", state + ".*"))), None)
    if not src:
        continue
    delays = [max(20, int(d) * 10) for d in run("magick", "identify", "-format", "%T ", src).split()]
    boxes = []
    for geo in run("magick", src, "-coalesce", "-format", "%@ ", "info:").split():
        size, x, y = geo.split("+")
        w, h = (int(v) for v in size.split("x"))
        boxes.append((int(x), int(y), int(x) + w, int(y) + h))
    x0, y0 = min(b[0] for b in boxes), min(b[1] for b in boxes)
    x1, y1 = max(b[2] for b in boxes), max(b[3] for b in boxes)
    w, h = x1 - x0, y1 - y0
    if w / h > SLOT_RATIO:
        ew, eh = w, round(w / SLOT_RATIO)
    else:
        ew, eh = round(h * SLOT_RATIO), h
    out = os.path.join(HERE, "frames", state + "-%02d.png")
    run("magick", src, "-coalesce", "-crop", "%dx%d+%d+%d" % (w, h, x0, y0), "+repage",
        "-fuzz", "4%", "-fill", BODY, "-opaque", BODY,
        "-background", "none", "-gravity", "center", "-extent", "%dx%d" % (ew, eh), "+repage",
        "-scale", "%dx%d!" % (COLS * CELL_W, CELL_H), out)
    frames = sorted(os.path.relpath(p, HERE) for p in glob.glob(os.path.join(HERE, "frames", state + "-*.png")))
    manifest[state] = {"frames": frames, "delays": delays[:len(frames)] or [250], "cols": COLS}

with open(os.path.join(HERE, "frames.json"), "w") as f:
    json.dump(manifest, f, indent=1)
for state, m in manifest.items():
    print("%-8s %2d frames, delays %s ms" % (state, len(m["frames"]), sorted(set(m["delays"]))))
