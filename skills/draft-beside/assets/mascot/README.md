# Mascot

The editor shows a small animated mascot on the Claude box's border. The images are not part of this repo; without them the box simply has no mascot.

`scripts/fetch-mascot.sh` sets up Claude's mascot: it downloads the Claude emoji from slackmojis.com into `src/` and builds the frames (`--force` refetches, `--remove` deletes the mascot).

To use your own instead, put your images in `src/`, one per state (a still PNG or an animated GIF):

- `idle`: the request input box
- `working`: while Claude works on a request
- `done`: a reply from Claude
- `fail`: a send error or a pending approval

Then run `python3 scripts/build-mascot.py` from the skill folder (needs ImageMagick). It writes `frames/` and `frames.json`, which the editor loads on start.
