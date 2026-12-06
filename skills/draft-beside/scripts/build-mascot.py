#!/usr/bin/env python3
"""Build an agent's mascot sprite sheets, which the editor shows in its box
titles.

Sources in ~/.local/share/draft-beside/mascot/<agent>/src/ (under
$XDG_DATA_HOME when set): idle.png, working.gif, done.gif, fail.png (any of
them may be a still or an animated GIF). All frames of a source are cropped to
the one box that holds the content of every frame (so animations don't
jiggle), then padded to the slot's shape, centred, so the mascot fills the
slot without cropping. When the agent's profile (assets/agents.json) names a
mascot_body colour, near-body shades are snapped to it, so all its mascots get
the same colour regardless of their source. Every frame is scaled here to the
slot's exact pixel size, so the terminal shows them 1:1.

A state's frames are stacked into one sprite sheet, a frame per slot-high row;
the editor sends it once and shows a frame by its row. A frame that looks the
same as the one before it at the slot's size is dropped, its delay added to
that one's, and a state keeps
at most MAX_FRAMES frames, the most the editor can address (the kitty
diacritics in nvim/lua/draft_beside/kitty.lua).
Writes sheets/<state>.png and sheets.json next to src/:
{"<state>": {"sheet": "sheets/<state>.png", "frames": n, "delays": [ms, ...], "cols": 3}}

Run after replacing a source: python3 scripts/build-mascot.py <agent>
"""
import glob
import json
import os
import shutil
import subprocess
import sys
import tempfile

if len(sys.argv) != 2:
    sys.exit("usage: build-mascot.py <agent>   (claude, codex)")
AGENT = sys.argv[1]
SKILL = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
with open(os.path.join(SKILL, "assets", "agents.json")) as f:
    PROFILE = json.load(f).get(AGENT) or {}
HERE = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share"),
                    "draft-beside", "mascot", AGENT)
STATES = ["idle", "working", "done", "fail"]
# Slot is COLS x 1 cells; 16x31 px is the measured cell size in Ghostty here
COLS = 3
CELL_W, CELL_H = 16, 31
SLOT_RATIO = COLS * CELL_W / CELL_H
BODY = PROFILE.get("mascot_body")
# Frames closer than this (RMSE, 0 to 1) to the frame shown before them look
# the same in the slot; slow shading changes, such as a gradient drifting
# across an animation, differ by more and are kept
ALIKE = 0.002
MAX_FRAMES = 64


def run(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def difference(a, b):
    """RMSE between two frames, 0 (the same) to 1"""
    # compare exits 1 when the images differ, and reports on stderr
    out = subprocess.run(["magick", "compare", "-metric", "RMSE", a, b, "null:"],
                         capture_output=True, text=True).stderr
    return float(out.split("(")[1].split(")")[0])


def merge_alike(frames, delays):
    """The frames without those that look like the one shown before them, and
    the delays with theirs added to that one's"""
    kept, kept_delays = [frames[0]], [delays[0]]
    for frame, delay in zip(frames[1:], delays[1:]):
        if difference(kept[-1], frame) < ALIKE:
            kept_delays[-1] += delay
        else:
            kept.append(frame)
            kept_delays.append(delay)
    return kept, kept_delays


def thin(frames, delays):
    """At most MAX_FRAMES frames, evenly picked, each shown for the delays of
    those it stands for"""
    step = -(-len(frames) // MAX_FRAMES)
    return frames[::step], [sum(delays[k:k + step]) for k in range(0, len(delays), step)]


def build(state, src, work):
    """The state's sprite sheet in work/<state>.png, its frame count and delays"""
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
    snap = ["-fuzz", "4%", "-fill", BODY, "-opaque", BODY] if BODY else []
    run("magick", src, "-coalesce", "-crop", "%dx%d+%d+%d" % (w, h, x0, y0), "+repage", *snap,
        "-background", "none", "-gravity", "center", "-extent", "%dx%d" % (ew, eh), "+repage",
        "-scale", "%dx%d!" % (COLS * CELL_W, CELL_H),
        os.path.join(work, state + "-%03d.png"))
    frames = sorted(glob.glob(os.path.join(work, state + "-*.png")))
    delays = (delays + [250] * len(frames))[:len(frames)]
    frames, delays = thin(*merge_alike(frames, delays))
    run("magick", *frames, "-append", os.path.join(work, state + ".png"))
    return len(frames), delays


manifest = {}
sheets = os.path.join(HERE, "sheets")
with tempfile.TemporaryDirectory() as work:
    for state in STATES:
        src = next(iter(glob.glob(os.path.join(HERE, "src", state + ".*"))), None)
        if src:
            count, delays = build(state, src, work)
            manifest[state] = {"sheet": "sheets/%s.png" % state, "frames": count, "delays": delays, "cols": COLS}
    shutil.rmtree(sheets, ignore_errors=True)
    os.makedirs(sheets)
    for state in manifest:
        shutil.move(os.path.join(work, state + ".png"), os.path.join(sheets, state + ".png"))
with open(os.path.join(HERE, "sheets.json"), "w") as f:
    json.dump(manifest, f, indent=1)
for state, m in manifest.items():
    print("%-8s %2d frames, delays %s ms" % (state, m["frames"], sorted(set(m["delays"]))))
