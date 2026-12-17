// Just enough image handling for the extras: reading PNG, GIF (still or
// animated, composited the way it's shown), ICO and JPEG (Google's site
// icon service gives some sites' icons as JPEG), the edits a mascot's
// sprite sheets are built with (crop, pad, scale, recolour, compare, stack),
// and writing RGBA PNG.
use image::codecs::gif::GifDecoder;
use image::AnimationDecoder;
use std::io::Cursor;
use std::path::Path;

/// w x h pixels, RGBA, 8 bits each, row by row
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Image {
    pub fn new(w: usize, h: usize) -> Image {
        Image { w, h, px: vec![0; w * h * 4] }
    }
}

/// What kind of image the bytes are, by their first ones: "png", "gif", or
/// none
pub fn kind(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("gif")
    } else {
        None
    }
}

/// The image's frames and their delays in ms (none for a still)
pub fn decode(data: &[u8]) -> Result<(Vec<Image>, Vec<Option<u32>>), String> {
    let from = |i: image::RgbaImage| Image { w: i.width() as usize, h: i.height() as usize, px: i.into_raw() };
    if kind(data) == Some("gif") {
        let frames = GifDecoder::new(Cursor::new(data)).and_then(|d| d.into_frames().collect_frames()).map_err(|e| e.to_string())?;
        if frames.is_empty() {
            return Err("a GIF without images".into());
        }
        let delays = frames
            .iter()
            .map(|f| {
                let (n, d) = f.delay().numer_denom_ms();
                Some(if d == 0 { 0 } else { n / d })
            })
            .collect();
        return Ok((frames.into_iter().map(|f| from(f.into_buffer())).collect(), delays));
    }
    let img = image::load_from_memory(data).map_err(|e| e.to_string())?;
    Ok((vec![from(img.to_rgba8())], vec![None]))
}

/// A mascot's source: its frames and delays; only a PNG or GIF will do
pub fn load(path: &Path) -> Result<(Vec<Image>, Vec<Option<u32>>), String> {
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if kind(&data).is_none() {
        return Err(format!("{}: not a PNG or GIF", path.display()));
    }
    decode(&data)
}

pub fn save_png(img: &Image, path: &Path) -> Result<(), String> {
    image::save_buffer(path, &img.px, img.w as u32, img.h as u32, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())
}

/// (x0, y0, x1, y1) around every pixel that isn't fully transparent in any
/// of the frames; the whole canvas when all are
pub fn bbox(frames: &[Image]) -> (usize, usize, usize, usize) {
    let (w, h) = (frames[0].w, frames[0].h);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for img in frames {
        for y in 0..h {
            let alpha = |x: usize| img.px[(y * w + x) * 4 + 3];
            let Some(first) = (0..w).find(|&x| alpha(x) != 0) else { continue };
            let last = (0..w).rev().find(|&x| alpha(x) != 0).unwrap() + 1;
            (x0, x1, y0, y1) = (x0.min(first), x1.max(last), y0.min(y), y1.max(y + 1));
        }
    }
    if x1 > x0 {
        (x0, y0, x1, y1)
    } else {
        (0, 0, w, h)
    }
}

pub fn crop(img: &Image, x0: usize, y0: usize, x1: usize, y1: usize) -> Image {
    let mut out = Image::new(x1 - x0, y1 - y0);
    for y in y0..y1 {
        out.px[(y - y0) * out.w * 4..(y - y0 + 1) * out.w * 4].copy_from_slice(&img.px[(y * img.w + x0) * 4..(y * img.w + x1) * 4]);
    }
    out
}

/// The image centred on a transparent w x h canvas
pub fn pad(img: &Image, w: usize, h: usize) -> Image {
    let mut out = Image::new(w, h);
    let (left, top) = ((w - img.w) / 2, (h - img.h) / 2);
    for y in 0..img.h {
        let i = ((top + y) * w + left) * 4;
        out.px[i..i + img.w * 4].copy_from_slice(&img.px[y * img.w * 4..(y + 1) * img.w * 4]);
    }
    out
}

/// Opaque pixels within fuzz (0 to 1, of the distance across the colour
/// cube) of rgb take exactly that colour
pub fn snap(img: &mut Image, rgb: [u8; 3], fuzz: f64) {
    let limit = (fuzz * 255.0).powi(2) * 3.0;
    for p in img.px.chunks_exact_mut(4) {
        let d: f64 = (0..3).map(|c| (p[c] as f64 - rgb[c] as f64).powi(2)).sum();
        if p[3] == 255 && d <= limit {
            p[..3].copy_from_slice(&rgb);
        }
    }
}

/// For each of dst cells over src cells: (src index, share of it)
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f64)>> {
    let ratio = src as f64 / dst as f64;
    (0..dst)
        .map(|k| {
            let (a, b) = (k as f64 * ratio, (k + 1) as f64 * ratio);
            (a as usize..src.min(b as usize + 1))
                .filter_map(|s| {
                    let share = b.min(s as f64 + 1.0) - a.max(s as f64);
                    (share > 1e-9).then_some((s, share / ratio))
                })
                .collect()
        })
        .collect()
}

/// The image at w x h, each pixel the average of the area it covers, its
/// colour weighted by alpha
pub fn scale(img: &Image, w: usize, h: usize) -> Image {
    let (cols, rows) = (weights(img.w, w), weights(img.h, h));
    // premultiplied rows, scaled across first
    let across: Vec<Vec<[f64; 4]>> = (0..img.h)
        .map(|y| {
            let src = &img.px[y * img.w * 4..(y + 1) * img.w * 4];
            cols.iter()
                .map(|cell| {
                    let mut p = [0.0; 4];
                    for &(s, share) in cell {
                        let alpha = src[s * 4 + 3] as f64 * share;
                        for c in 0..3 {
                            p[c] += src[s * 4 + c] as f64 * alpha;
                        }
                        p[3] += alpha;
                    }
                    p
                })
                .collect()
        })
        .collect();
    let mut out = Image::new(w, h);
    for (y, cell) in rows.iter().enumerate() {
        for x in 0..w {
            let mut p = [0.0; 4];
            for &(s, share) in cell {
                for c in 0..4 {
                    p[c] += across[s][x][c] * share;
                }
            }
            if p[3] > 0.0 {
                let i = (y * w + x) * 4;
                for c in 0..3 {
                    out.px[i + c] = (p[c] / p[3]).round() as u8;
                }
                out.px[i + 3] = p[3].round().min(255.0) as u8;
            }
        }
    }
    out
}

/// Root mean square difference of two same-sized images, colours weighted
/// by alpha: 0 (the same) to 1
pub fn difference(a: &Image, b: &Image) -> f64 {
    let mut total = 0.0;
    for (p, q) in a.px.chunks_exact(4).zip(b.px.chunks_exact(4)) {
        let (pa, qa) = (p[3] as f64, q[3] as f64);
        total += (pa - qa).powi(2);
        for c in 0..3 {
            total += ((p[c] as f64 * pa - q[c] as f64 * qa) / 255.0).powi(2);
        }
    }
    (total / a.px.len() as f64).sqrt() / 255.0
}

/// The images one below the other, all as wide as the first
pub fn stack(images: &[Image]) -> Image {
    let px: Vec<u8> = images.iter().flat_map(|i| i.px.iter().copied()).collect();
    Image { w: images[0].w, h: images.iter().map(|i| i.h).sum(), px }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/images")
    }

    /// A pixel, any fully transparent one as clear
    fn pixels(img: &Image) -> Vec<[u8; 4]> {
        img.px.chunks_exact(4).map(|p| if p[3] == 0 { [0; 4] } else { [p[0], p[1], p[2], p[3]] }).collect()
    }

    /// A size x size transparent image with a disc of the colour, opaque
    pub fn disc(rgb: [u8; 3], size: usize) -> Image {
        let mut img = Image::new(size, size);
        let (c, r) = (size as f64 / 2.0, size as f64 / 3.0);
        for y in 0..size {
            for x in 0..size {
                if (x as f64 + 0.5 - c).powi(2) + (y as f64 + 0.5 - c).powi(2) <= r * r {
                    img.px[(y * size + x) * 4..(y * size + x) * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                }
            }
        }
        img
    }

    #[test]
    fn every_fixture_reads_like_imagemagick() {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(fixtures())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "png" || x == "gif"))
            .collect();
        paths.sort();
        assert!(paths.len() >= 13);
        for path in paths {
            let name = path.with_extension("");
            let (frames, delays) = load(&path).unwrap();
            let want = Image {
                w: frames[0].w,
                h: 0,
                px: std::fs::read(name.with_extension("rgba")).unwrap(),
            };
            let got = pixels(&stack(&frames));
            let want = pixels(&want);
            // a 16-bit sample rounds to 8 bits either way within one
            let slack = if name.to_string_lossy().contains("16") { 1 } else { 0 };
            assert_eq!(want.len(), got.len(), "{}", path.display());
            for (k, (a, b)) in want.iter().zip(&got).enumerate() {
                let off = (0..4).map(|c| (a[c] as i32 - b[c] as i32).abs()).max().unwrap();
                assert!(off <= slack, "{}: pixel {k}: {b:?}, ImageMagick {a:?}", path.display());
            }
            if path.extension().unwrap() == "gif" {
                let d: Vec<Option<u32>> = std::fs::read_to_string(name.with_extension("delays"))
                    .unwrap()
                    .split_whitespace()
                    .map(|v| Some(v.parse::<u32>().unwrap() * 10))
                    .collect();
                assert_eq!(d, delays, "{}", path.display());
            } else {
                assert_eq!(vec![None], delays);
            }
        }
    }

    #[test]
    fn png_written_reads_back_the_same() {
        let mut img = disc([0x2e, 0x33, 0xff], 12);
        img.px[3] = 77;
        let path = std::env::temp_dir().join(format!("draft-editor-png-{}.png", std::process::id()));
        save_png(&img, &path).unwrap();
        let (back, _) = load(&path).unwrap();
        assert_eq!(back[0], img);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn anything_but_png_or_gif_is_refused_as_a_mascot() {
        let path = std::env::temp_dir().join(format!("draft-editor-jpg-{}.jpg", std::process::id()));
        std::fs::write(&path, b"\xff\xd8\xff\xe0 not an image").unwrap();
        assert!(load(&path).unwrap_err().ends_with("not a PNG or GIF"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn edits_crop_pad_scale_and_snap() {
        let mut img = Image::new(4, 2);
        img.px[(1 * 4 + 2) * 4..(1 * 4 + 2) * 4 + 4].copy_from_slice(&[10, 20, 30, 255]);
        assert_eq!(bbox(&[img.clone()]), (2, 1, 3, 2));
        assert_eq!(bbox(&[Image::new(3, 3)]), (0, 0, 3, 3), "all clear: the whole canvas");
        let c = crop(&img, 2, 1, 3, 2);
        assert_eq!(c.px, vec![10, 20, 30, 255]);
        let p = pad(&c, 3, 3);
        assert_eq!(pixels(&p)[4], [10, 20, 30, 255], "centred");
        // half the area opaque red: the colour stays red, alpha halves
        let mut half = Image::new(2, 1);
        half.px[..4].copy_from_slice(&[255, 0, 0, 255]);
        assert_eq!(scale(&half, 1, 1).px, vec![255, 0, 0, 128]);
        let mut s = Image { w: 2, h: 1, px: vec![200, 100, 50, 255, 0, 0, 0, 255] };
        snap(&mut s, [205, 102, 48], 0.04);
        assert_eq!(s.px, vec![205, 102, 48, 255, 0, 0, 0, 255], "near the colour snaps, far doesn't");
        assert_eq!(difference(&s, &s), 0.0);
        assert_eq!(stack(&[c.clone(), c]).h, 2);
    }
}
