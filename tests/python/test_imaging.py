"""scripts/imaging.py: reading PNG and GIF the way ImageMagick does, and the
edits the mascot build makes.

Run: python3 -m unittest discover -s tests/python
"""
import glob
import os
import tempfile
import unittest

from draw import circle, imaging, rect, write_gif

FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures")
CLEAR = (0, 0, 0, 0)


def pixels(img):
    """The image's pixels as RGBA tuples, any fully transparent one as CLEAR"""
    return [CLEAR if img.px[i + 3] == 0 else tuple(img.px[i:i + 4]) for i in range(0, len(img.px), 4)]


def solid(w, h, colour):
    img = imaging.Image(w, h)
    img.px[:] = bytes(colour) * (w * h)
    return img


def gif(frames, w=4, h=2, colours=("#ff0000", "#00ff00", "#0000ff", "#ffffff")):
    """The frames of a GIF written from these frame descriptions"""
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "t.gif")
        write_gif(path, w, h, frames, list(colours))
        return imaging.load(path)


R, G, B, W = (255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255), (255, 255, 255, 255)


class Fixtures(unittest.TestCase):
    """Each fixture reads as ImageMagick reads it (fixtures/make.sh)"""

    def test_every_fixture_reads_like_imagemagick(self):
        paths = sorted(glob.glob(os.path.join(FIXTURES, "*.png")) + glob.glob(os.path.join(FIXTURES, "*.gif")))
        self.assertGreaterEqual(len(paths), 13)
        for path in paths:
            name = os.path.splitext(path)[0]
            with self.subTest(os.path.basename(path)):
                frames, delays = imaging.load(path)
                with open(name + ".rgba", "rb") as f:
                    want = imaging.Image(frames[0].w, len(f.read()) // (frames[0].w * 4))
                with open(name + ".rgba", "rb") as f:
                    want.px[:] = f.read()
                got = pixels(imaging.stack(frames))
                # A 16-bit sample rounds to 8 bits either way within one
                slack = 1 if "16" in name else 0
                self.assertEqual(len(pixels(want)), len(got))
                for k, (a, b) in enumerate(zip(pixels(want), got)):
                    if max(abs(x - y) for x, y in zip(a, b)) > slack:
                        self.fail("pixel %d of %d: %s, ImageMagick %s" % (k, len(got), b, a))
                if path.endswith(".gif"):
                    with open(name + ".delays") as f:
                        self.assertEqual([int(v) * 10 for v in f.read().split()], delays)
                else:
                    self.assertEqual([None], delays)


class Gif(unittest.TestCase):
    def test_frames_keep_what_the_one_before_left_unless_disposed(self):
        frames, _ = gif([
            {"indices": [0] * 8},
            {"box": (1, 0, 2, 1), "indices": [1, 1], "disposal": 1},
            {"box": (3, 1, 1, 1), "indices": [2]},
        ])
        self.assertEqual([R] * 8, pixels(frames[0]))
        self.assertEqual([R, G, G, R] + [R] * 4, pixels(frames[1]))
        self.assertEqual([R, G, G, R, R, R, R, B], pixels(frames[2]))

    def test_disposal_2_clears_the_frames_box_after_it(self):
        frames, _ = gif([
            {"indices": [0] * 8, "disposal": 2},
            {"box": (0, 0, 2, 1), "indices": [1, 1], "disposal": 2},
            {"box": (3, 1, 1, 1), "indices": [2]},
        ])
        self.assertEqual([G, G] + [CLEAR] * 6, pixels(frames[1]))
        self.assertEqual([CLEAR] * 7 + [B], pixels(frames[2]))

    def test_disposal_3_restores_what_was_there_before_the_frame(self):
        frames, _ = gif([
            {"indices": [0] * 8},
            {"box": (0, 0, 4, 1), "indices": [1] * 4, "disposal": 3},
            {"box": (3, 1, 1, 1), "indices": [2]},
        ])
        self.assertEqual([G] * 4 + [R] * 4, pixels(frames[1]))
        self.assertEqual([R] * 7 + [B], pixels(frames[2]))

    def test_the_transparent_index_shows_what_is_below(self):
        frames, _ = gif([
            {"indices": [0] * 8},
            {"indices": [1, 3, 3, 1] + [3] * 4, "transparent": 3},
        ])
        self.assertEqual([G, R, R, G] + [R] * 4, pixels(frames[1]))

    def test_a_local_colour_table_replaces_the_global_one(self):
        frames, _ = gif([{"indices": [0, 1] * 4, "colours": ["#ffffff", "#0000ff"]}])
        self.assertEqual([W, B] * 4, pixels(frames[0]))

    def test_interlaced_rows_land_in_image_order(self):
        rows = 10
        frames, _ = gif([{"indices": [y % 4 for y in range(rows)], "interlace": True}], w=1, h=rows)
        self.assertEqual([(R, G, B, W)[y % 4] for y in range(rows)], pixels(frames[0]))

    def test_a_frame_reaching_past_the_canvas_is_cut_off(self):
        frames, _ = gif([{"box": (3, 1, 2, 2), "indices": [2] * 4}])
        self.assertEqual([CLEAR] * 7 + [B], pixels(frames[0]))

    def test_delays_in_ms(self):
        _, delays = gif([{"indices": [0] * 8, "delay": 7}, {"indices": [1] * 8}])
        self.assertEqual([70, 0], delays)

    def test_long_runs_decode_across_table_resets(self):
        frames, _ = gif([{"indices": [k % 3 for k in range(1000)]}], w=40, h=25)
        self.assertEqual([(R, G, B)[k % 3] for k in range(1000)], pixels(frames[0]))


class Files(unittest.TestCase):
    def test_png_written_reads_back_the_same(self):
        img = rect("#ff8800", 2, 3, 9, 6, circle("#2e33ff"))
        img.px[3] = 77
        with tempfile.TemporaryDirectory() as d:
            imaging.save_png(img, os.path.join(d, "t.png"))
            (back,), _ = imaging.load(os.path.join(d, "t.png"))
        self.assertEqual((img.w, img.h, img.px), (back.w, back.h, back.px))

    def test_anything_but_png_or_gif_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "t.jpg")
            with open(path, "wb") as f:
                f.write(b"\xff\xd8\xff\xe0 not an image")
            with self.assertRaisesRegex(ValueError, "not a PNG or GIF"):
                imaging.load(path)


class Edits(unittest.TestCase):
    def test_bbox_holds_the_content_of_every_frame(self):
        a, b = rect("#ff0000", 10, 20, 15, 22), rect("#ff0000", 30, 5, 31, 8)
        self.assertEqual((10, 5, 32, 23), imaging.bbox([a, b]))
        self.assertEqual((0, 0, 64, 64), imaging.bbox([imaging.Image(64, 64)]), "nothing drawn")

    def test_crop_and_pad(self):
        img = rect("#ff0000", 1, 1, 2, 1, imaging.Image(4, 3))
        cut = imaging.crop(img, 1, 1, 3, 2)
        self.assertEqual([R, R], pixels(cut))
        self.assertEqual([CLEAR] * 4 + [CLEAR, R, R, CLEAR] + [CLEAR] * 4, pixels(imaging.pad(cut, 4, 3)))

    def test_scale_averages_the_area_each_pixel_covers_weighted_by_alpha(self):
        img = imaging.Image(2, 1)
        img.px[:] = bytes(R) + bytes((0, 0, 255, 0))
        self.assertEqual([(255, 0, 0, 128)], pixels(imaging.scale(img, 1, 1)), "half red, half clear")
        img = imaging.Image(3, 1)
        img.px[:] = bytes(R) + bytes(G) + bytes(B)
        self.assertEqual([(170, 85, 0, 255), (0, 85, 170, 255)], pixels(imaging.scale(img, 2, 1)),
                         "a third of the middle pixel in each")
        self.assertEqual([R, R, G, G, B, B], pixels(imaging.scale(img, 6, 1)), "up")

    def test_snap_recolours_near_shades_of_opaque_pixels_only(self):
        img = imaging.Image(3, 1)
        img.px[:] = bytes((210, 115, 90, 255)) + bytes((180, 80, 60, 255)) + bytes((210, 115, 90, 128))
        imaging.snap(img, (215, 119, 87), 0.04)
        self.assertEqual([(215, 119, 87, 255), (180, 80, 60, 255), (210, 115, 90, 128)], pixels(img))

    def test_difference_is_0_for_the_same_and_grows_with_change(self):
        a = circle("#2e33ff")
        self.assertEqual(0, imaging.difference(a, a.copy()))
        slight, other = circle("#3238ff"), rect("#ff8800", 8, 8, 56, 56)
        self.assertLess(0.002, imaging.difference(a, slight))
        self.assertLess(imaging.difference(a, slight), 0.02)
        self.assertLess(0.2, imaging.difference(a, other))
        self.assertAlmostEqual(1, imaging.difference(solid(1, 1, W), imaging.Image(1, 1)), 6)

    def test_stack_puts_images_one_below_the_other(self):
        self.assertEqual([R, R, B, B], pixels(imaging.stack([solid(2, 1, R), solid(2, 1, B)])))


if __name__ == "__main__":
    unittest.main()
