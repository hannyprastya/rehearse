//! Pictures as the evidence steps need them: one cut to an element, and two
//! compared, with a picture of where they differ.

use rehearse_protocol::Rect;

/// A picture's pixels, 8-bit RGBA, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A PNG's width and height, from its header alone.
pub(crate) fn size(png: &[u8]) -> Option<(f64, f64)> {
    let at = |i: usize| Some(f64::from(u32::from_be_bytes(png.get(i..i + 4)?.try_into().ok()?)));
    (png.starts_with(b"\x89PNG")).then_some(())?;
    Some((at(16)?, at(20)?))
}

impl Picture {
    /// From a PNG of any colour type.
    pub fn from_png(bytes: &[u8]) -> Result<Picture, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| format!("not a PNG: {e}"))?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("a PNG too large to read")?];
        let info = reader.next_frame(&mut buf).map_err(|e| format!("a PNG that can't be read: {e}"))?;
        let px = (info.width * info.height) as usize;
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..px * 4].to_vec(),
            png::ColorType::Rgb => buf[..px * 3].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf[..px * 2].chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return Err("an indexed PNG that was not expanded".into()),
        };
        Ok(Picture { width: info.width, height: info.height, rgba })
    }

    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&self.rgba).map_err(|e| e.to_string())?;
        }
        Ok(out)
    }

    /// The part inside `rect` (in the picture's pixels), clipped to the picture.
    pub fn crop(&self, rect: Rect) -> Result<Picture, String> {
        let x0 = rect.x.max(0.0).floor() as u32;
        let y0 = rect.y.max(0.0).floor() as u32;
        let x1 = ((rect.x + rect.width).ceil().max(0.0) as u32).min(self.width);
        let y1 = ((rect.y + rect.height).ceil().max(0.0) as u32).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return Err("the element is not on the screen".into());
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y1 {
            let start = ((y * self.width + x0) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[start..start + (w * 4) as usize]);
        }
        Ok(Picture { width: w, height: h, rgba })
    }
}

impl Picture {
    /// The rectangle's pixels, clipped to the picture: (x0, y0, x1, y1), ends excluded.
    fn bounds(&self, rect: Rect) -> (u32, u32, u32, u32) {
        let clip = |v: f64, max: u32| (v.max(0.0) as u32).min(max);
        (
            clip(rect.x.floor(), self.width),
            clip(rect.y.floor(), self.height),
            clip((rect.x + rect.width).ceil(), self.width),
            clip((rect.y + rect.height).ceil(), self.height),
        )
    }

    fn set(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x < self.width && y < self.height {
            let i = ((y * self.width + x) * 4) as usize;
            self.rgba[i..i + 4].copy_from_slice(&rgba);
        }
    }

    /// The rectangle's pixels taken from `other`, a picture of the screen this
    /// one is part of, in the same pixels, with this one's corner at `at` in
    /// it: what another source shows there, put in. Clipped to both.
    pub fn paste_from(&mut self, other: &Picture, rect: Rect, at: (i64, i64)) {
        let (x0, y0, x1, y1) = self.bounds(rect);
        for y in y0..y1 {
            for x in x0..x1 {
                let (ox, oy) = (i64::from(x) + at.0, i64::from(y) + at.1);
                if ox < 0 || oy < 0 || ox >= i64::from(other.width) || oy >= i64::from(other.height) {
                    continue;
                }
                let i = ((oy * i64::from(other.width) + ox) * 4) as usize;
                if let Some(px) = other.rgba.get(i..i + 4) {
                    self.set(x, y, [px[0], px[1], px[2], px[3]]);
                }
            }
        }
    }

    /// The rectangle under blocks of its own two main colours, as a blur looks from afar. Which
    /// shade a block has depends on its place alone, and on nothing that was there: there is no
    /// working back from it to the words, as there is from a real blur. `scale` is the picture's
    /// pixels for each of the screen's.
    pub fn blur(&mut self, rect: Rect, scale: f64) {
        let (x0, y0, x1, y1) = self.bounds(rect);
        let Ok(part) = self.crop(rect) else { return };
        let ground = part.background();
        let ink = part.other_than(ground).unwrap_or_else(|| {
            // Nothing there: still seen to be covered.
            let dark = ground[..3].iter().map(|c| u32::from(*c)).sum::<u32>() < 384;
            [if dark { 255 } else { 0 }; 4]
        });
        let block = (f64::from(y1 - y0) / 2.0).clamp(4.0, (14.0 * scale).max(4.0)).ceil() as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let (column, row) = ((x - x0) / block, (y - y0) / block);
                let spread =
                    (column.wrapping_mul(0x9e37_79b1) ^ row.wrapping_mul(0x85eb_ca77)).wrapping_mul(0xc2b2_ae3d);
                let by = [12, 34, 20, 42, 26][(spread >> 16) as usize % 5];
                let mix = |i: usize| ((u32::from(ground[i]) * (100 - by) + u32::from(ink[i]) * by) / 100) as u8;
                self.set(x, y, [mix(0), mix(1), mix(2), 255]);
            }
        }
    }

    /// The rectangle filled: a secret on screen covered.
    pub fn fill(&mut self, rect: Rect, rgba: [u8; 4]) {
        let (x0, y0, x1, y1) = self.bounds(rect);
        for y in y0..y1 {
            for x in x0..x1 {
                self.set(x, y, rgba);
            }
        }
    }

    /// A ring `thickness` pixels wide just outside the rectangle: what a guide's reader touches.
    pub fn ring(&mut self, rect: Rect, thickness: u32, rgba: [u8; 4]) {
        let t = f64::from(thickness);
        let outer = Rect { x: rect.x - t, y: rect.y - t, width: rect.width + 2.0 * t, height: rect.height + 2.0 * t };
        let (x0, y0, x1, y1) = self.bounds(outer);
        let (ix0, iy0, ix1, iy1) = self.bounds(rect);
        for y in y0..y1 {
            for x in x0..x1 {
                if x < ix0 || x >= ix1 || y < iy0 || y >= iy1 {
                    self.set(x, y, rgba);
                }
            }
        }
    }

    /// Whether every pixel is black: a screen the system keeps out of pictures.
    pub fn is_blank(&self) -> bool {
        self.rgba.chunks(4).all(|p| p[0] < 8 && p[1] < 8 && p[2] < 8)
    }

    /// The colour there is most of.
    fn background(&self) -> [u8; 4] {
        self.most_of(|_| true).unwrap_or([0; 4])
    }

    /// The colour there is most of, but for one: a text's, on its background.
    fn other_than(&self, ground: [u8; 4]) -> Option<[u8; 4]> {
        self.most_of(|p| !same(p, &ground))
    }

    fn most_of(&self, counts: impl Fn(&[u8]) -> bool) -> Option<[u8; 4]> {
        let shade = |p: &[u8]| (usize::from(p[0] >> 4) << 8) | (usize::from(p[1] >> 4) << 4) | usize::from(p[2] >> 4);
        let mut seen = vec![0usize; 4096];
        for p in self.rgba.chunks(4).filter(|p| counts(p)) {
            seen[shade(p)] += 1;
        }
        let most = (0..seen.len()).max_by_key(|i| seen[*i])?;
        let p = self.rgba.chunks(4).find(|p| shade(p) == most && counts(p))?;
        Some([p[0], p[1], p[2], p[3]])
    }

    /// The area around the rectangle, `margin` pixels on each side, clipped to the picture.
    pub fn around(&self, rect: Rect, margin: f64) -> Result<Picture, String> {
        self.crop(Rect {
            x: rect.x - margin,
            y: rect.y - margin,
            width: rect.width + 2.0 * margin,
            height: rect.height + 2.0 * margin,
        })
    }
}

/// How two pictures of one size compare.
#[derive(Debug, Clone)]
pub struct Difference {
    /// The share of pixels that differ, in percent.
    pub percent: f64,
    /// The least rectangle around all of those; none when no pixel does.
    pub area: Option<Rect>,
    /// The new picture, dimmed, with the pixels that differ in red.
    pub picture: Picture,
}

/// Two pictures compared pixel by pixel. A pixel differs when a channel is
/// more than a little off, so encoders' and antialiasing's noise doesn't count.
pub fn compare(kept: &Picture, now: &Picture) -> Result<Difference, String> {
    if (kept.width, kept.height) != (now.width, now.height) {
        return Err(format!(
            "the picture kept is {}x{}, and the screen now is {}x{}",
            kept.width, kept.height, now.width, now.height
        ));
    }
    let mut differing = 0usize;
    // The least and the greatest column and row with a pixel that differs.
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    let width = now.width.max(1) as usize;
    let mut out = Vec::with_capacity(now.rgba.len());
    for (i, (a, b)) in kept.rgba.chunks(4).zip(now.rgba.chunks(4)).enumerate() {
        if !same(a, b) {
            differing += 1;
            let (x, y) = ((i % width) as u32, (i / width) as u32);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            out.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            out.extend(b[..3].iter().map(|c| 128 + c / 2));
            out.push(255);
        }
    }
    let total = (now.width * now.height).max(1) as f64;
    Ok(Difference {
        percent: differing as f64 * 100.0 / total,
        area: (differing > 0).then(|| Rect {
            x: f64::from(x0),
            y: f64::from(y0),
            width: f64::from(x1 - x0 + 1),
            height: f64::from(y1 - y0 + 1),
        }),
        picture: Picture { width: now.width, height: now.height, rgba: out },
    })
}

/// A channel off by no more than this is the same: encoders' and antialiasing's noise.
const NOISE: i32 = 24;

fn same(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b).all(|(x, y)| (i32::from(*x) - i32::from(*y)).abs() <= NOISE)
}

/// Whether `dark` is `light` with a shade over it, as a dialog puts over the screen it opens on:
/// much of what `light` shows is still there, darker by as much as its background.
pub fn shaded(light: &Picture, dark: &Picture) -> bool {
    let (plain, plain_dark) = (light.background(), dark.background());
    let sum = |c: [u8; 4]| c[..3].iter().map(|v| f64::from(*v)).sum::<f64>();
    let by = sum(plain_dark) / sum(plain).max(1.0);
    let under = |p: &[u8]| [0, 1, 2].map(|i| (f64::from(p[i]) * by) as u8);
    if (light.width, light.height) != (dark.width, dark.height)
        || !(0.2..0.95).contains(&by)
        || !same(&under(&plain), &plain_dark)
    {
        return false;
    }
    let (mut shown, mut still) = (0usize, 0usize);
    for (a, b) in light.rgba.chunks(4).zip(dark.rgba.chunks(4)) {
        if !same(a, &plain) {
            shown += 1;
            still += usize::from(same(&under(a), &b[..3]));
        }
    }
    shown > 0 && still * 5 >= shown * 2
}

/// Whether some of what `old` shows in a rectangle still shows in `now`: as it was, as behind an
/// open menu, or through the shade of a dialog, which may lie over the rest of it.
pub fn remains(old: &Picture, now: &Picture, rect: Rect) -> bool {
    if (old.width, old.height) != (now.width, now.height) {
        return resembles(old, now, rect);
    }
    let Ok(part) = old.crop(rect) else { return false };
    let ground = part.background();
    let (x0, y0, x1, y1) = old.bounds(rect);
    // Looked at a piece at a time, each about a letter wide.
    let piece = (y1 - y0).clamp(8, 64);
    let (mut pieces, mut still) = (0u32, 0u32);
    for top in (y0..y1).step_by(piece as usize) {
        for left in (x0..x1).step_by(piece as usize) {
            let pixels = || {
                (top..(top + piece).min(y1))
                    .flat_map(move |y| (left..(left + piece).min(x1)).map(move |x| ((y * old.width + x) * 4) as usize))
            };
            let shown = |i: usize| !same(&old.rgba[i..i + 3], &ground[..3]);
            if pixels().filter(|i| shown(*i)).count() * 50 < pixels().count() {
                continue;
            }
            pieces += 1;
            // How dark the shade is, by the lighter of the two colours here.
            let sum = |p: &Picture, i: usize| p.rgba[i..i + 3].iter().map(|c| u32::from(*c)).sum::<u32>();
            let lightest = pixels().map(|i| sum(old, i)).max().unwrap_or_default();
            let mut shades: Vec<f64> = pixels()
                .filter(|i| sum(old, *i) * 10 >= lightest * 9)
                .map(|i| f64::from(sum(now, i)) / f64::from(sum(old, i).max(1)))
                .collect();
            shades.sort_by(f64::total_cmp);
            let by = shades.get(shades.len() / 2).copied().unwrap_or_default();
            if !(0.15..=1.05).contains(&by) {
                continue;
            }
            // Its words and what is around them, both.
            let (mut words, mut around) = ((0u32, 0u32), (0u32, 0u32));
            for i in pixels() {
                let under = [0, 1, 2].map(|c| (f64::from(old.rgba[i + c]) * by).min(255.0) as u8);
                let of = if shown(i) { &mut words } else { &mut around };
                of.0 += 1;
                of.1 += u32::from(same(&under, &now.rgba[i..i + 3]));
            }
            let kept = |(all, same): (u32, u32)| same * 10 >= all * 7;
            still += u32::from(kept(words) && kept(around));
        }
    }
    still > 0 && still * 5 >= pieces
}

/// As [`remains`] where one picture is finer than the other, so that no pixel is another's: whether
/// light and dark go in `now` as they do in `old`'s rectangle, somewhere in it, whatever the shade.
/// Told from a few pixels at a time, it takes words much like the old ones for them, too.
fn resembles(old: &Picture, now: &Picture, rect: Rect) -> bool {
    let by = f64::from(now.width) / f64::from(old.width.max(1));
    if (f64::from(old.height) * by - f64::from(now.height)).abs() > 2.0 * by.max(1.0) {
        return false; // A screen of another shape.
    }
    // Three pixels in the coarser of the two.
    let cell = 3.0 * (1.0 / by).max(1.0);
    let light = |p: &Picture, x: f64, y: f64, side: f64| {
        let (x0, y0, x1, y1) = p.bounds(Rect { x: x.round(), y: y.round(), width: side.round(), height: side.round() });
        let mut sum = 0.0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * p.width + x) * 4) as usize;
                sum += p.rgba[i..i + 3].iter().map(|c| f64::from(*c)).sum::<f64>();
            }
        }
        sum / f64::from(((x1 - x0) * (y1 - y0)).max(1))
    };
    let (x0, y0, x1, y1) = old.bounds(rect);
    let (across, down) = ((f64::from(x1 - x0) / cell) as u32, (f64::from(y1 - y0) / cell) as u32);
    let cells: Vec<Vec<(f64, f64)>> = (0..down.max(1))
        .map(|j| {
            let at = |i: u32| (f64::from(x0) + f64::from(i) * cell, f64::from(y0) + f64::from(j) * cell);
            (0..across.max(1))
                .map(at)
                .map(|(x, y)| (light(old, x, y, cell), light(now, x * by, y * by, cell * by)))
                .collect()
        })
        .collect();
    // A piece at a time, for something may lie over the rest.
    cells.chunks(8).any(|rows| {
        (0..across.max(1) as usize).step_by(12).any(|i| {
            let piece: Vec<(f64, f64)> = rows.iter().flat_map(|r| r.iter().skip(i).take(12)).copied().collect();
            goes_with(&piece)
        })
    })
}

/// Whether the second of each pair is high where the first is, and low where it is low.
fn goes_with(pairs: &[(f64, f64)]) -> bool {
    let n = pairs.len().max(1) as f64;
    let (a, b) = pairs.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
    let of = |f: &dyn Fn(f64, f64) -> f64| pairs.iter().map(|(x, y)| f(x - a, y - b)).sum::<f64>() / n;
    let (old, now) = (of(&|x, _| x * x), of(&|_, y| y * y));
    // Nothing shown in one of them is nothing alike.
    old > 9.0 && now > 9.0 && of(&|x, y| x * y) > 0.6 * (old * now).sqrt()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Picture {
        let f = &f;
        let rgba = (0..h).flat_map(|y| (0..w).flat_map(move |x| f(x, y))).collect();
        Picture { width: w, height: h, rgba }
    }

    #[test]
    fn a_platform_views_place_is_taken_from_the_other_picture() {
        let black = [0, 0, 0, 255];
        let white = [255, 255, 255, 255];
        let mut app = picture(6, 4, |_, _| black);
        // The other picture is smaller: what falls outside it is left as it was.
        let device = picture(5, 4, |_, _| white);
        app.paste_from(&device, Rect { x: 2.0, y: 1.0, width: 10.0, height: 2.0 }, (0, 0));
        let at = |x: u32, y: u32| app.rgba[((y * 6 + x) * 4) as usize];
        assert_eq!([at(1, 1), at(2, 1), at(4, 2), at(5, 2), at(2, 3)], [0, 255, 255, 0, 0]);
    }

    #[test]
    fn a_view_away_from_the_screens_corner_takes_its_place_from_where_it_is() {
        let mut app = picture(4, 2, |_, _| [0, 0, 0, 255]);
        // The app's view is the lower half of a 4 by 4 screen whose rows are numbered.
        let screen = picture(4, 4, |_, y| [y as u8, 0, 0, 255]);
        app.paste_from(&screen, Rect { x: 1.0, y: 0.0, width: 2.0, height: 2.0 }, (0, 2));
        let at = |x: u32, y: u32| app.rgba[((y * 4 + x) * 4) as usize];
        assert_eq!([at(0, 0), at(1, 0), at(2, 1), at(3, 1)], [0, 2, 3, 0], "the screen's rows 2 and 3");
    }

    #[test]
    fn a_picture_goes_to_png_and_back() {
        let p = picture(3, 2, |x, y| [x as u8 * 50, y as u8 * 90, 7, 255]);
        assert_eq!(Picture::from_png(&p.to_png().unwrap()).unwrap(), p);
    }

    #[test]
    fn cut_to_a_rectangle_clipped_to_the_picture() {
        let p = picture(10, 10, |x, y| [x as u8, y as u8, 0, 255]);
        let c = p.crop(Rect { x: 2.0, y: 3.0, width: 4.0, height: 2.0 }).unwrap();
        assert_eq!((c.width, c.height), (4, 2));
        assert_eq!(&c.rgba[..4], &[2, 3, 0, 255]);
        let clipped = p.crop(Rect { x: 8.0, y: 8.0, width: 10.0, height: 10.0 }).unwrap();
        assert_eq!((clipped.width, clipped.height), (2, 2));
        assert!(p.crop(Rect { x: 20.0, y: 0.0, width: 5.0, height: 5.0 }).is_err());
    }

    #[test]
    fn a_dialogs_shade_is_told_from_a_darker_screen() {
        let (white, ink) = ([255, 255, 255, 255], [20, 20, 20, 255]);
        let line = |at: u32| picture(40, 40, move |_, y| if y == at { ink } else { white });
        // The same line under the shade, and a white box over the rest.
        let dialog = picture(40, 40, |x, y| match (x, y) {
            (_, 3) => [9, 9, 9, 255],
            (12..28, 15..25) => white,
            _ => [117, 117, 117, 255],
        });
        assert!(shaded(&line(3), &dialog));
        assert!(!shaded(&line(30), &dialog), "another screen, on a darker background");
        assert!(!shaded(&dialog, &line(3)), "lighter, not darker");
        assert!(!shaded(&line(3), &line(3)), "the same screen has no shade");
    }

    /// Words, as a screen has them: marks two pixels wide whose places `seed` chooses, on `ground`.
    fn words(p: &mut Picture, at: Rect, seed: u32, ground: [u8; 4], ink: [u8; 4]) {
        p.fill(at, ground);
        let (x0, y0, x1, y1) = p.bounds(at);
        for y in y0 + 3..y1.saturating_sub(3) {
            for x in x0 + 3..x1.saturating_sub(3) {
                if (x / 2 * 7 + y / 2 * 13 + seed * (x / 2 + 3 * (y / 2))) % 11 < 4 {
                    p.set(x, y, ink);
                }
            }
        }
    }

    const NAME: Rect = Rect { x: 10.0, y: 10.0, width: 120.0, height: 20.0 };
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const INK: [u8; 4] = [20, 20, 24, 255];

    fn page(seed: u32) -> Picture {
        let mut p = picture(200, 100, |_, _| WHITE);
        words(&mut p, NAME, seed, WHITE, INK);
        p
    }

    #[test]
    fn a_blur_says_nothing_of_what_was_there() {
        let blurred = |seed: u32| {
            let mut p = page(seed);
            p.blur(NAME, 1.0);
            p
        };
        // Two names, one picture: nothing to work back from, however close one looks.
        assert_eq!(blurred(1), blurred(5));
        assert_ne!(page(1), page(5));
        let p = blurred(1);
        let at = |x: u32, y: u32| p.rgba[((y * p.width + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(180, 80), WHITE, "the rest as it was");
        let shades: std::collections::BTreeSet<Vec<u8>> =
            (12..128).step_by(4).map(|x| at(x, 20)).filter(|c| *c != WHITE).collect();
        assert!(shades.len() > 2, "blocks of several shades, seen to be a blur: {shades:?}");
        // Clipped to the picture, and an empty place too is seen to be covered.
        let mut p = picture(50, 50, |_, _| WHITE);
        p.blur(Rect { x: 40.0, y: 40.0, width: 90.0, height: 20.0 }, 1.0);
        assert_ne!(p, picture(50, 50, |_, _| WHITE));
        p.blur(Rect { x: 80.0, y: 80.0, width: 9.0, height: 9.0 }, 1.0);
    }

    #[test]
    fn what_a_dialogs_shade_lets_through_is_told_from_what_is_gone() {
        let shade = |p: &Picture, by: f64| {
            let rgba =
                p.rgba.chunks(4).flat_map(|c| [0, 1, 2].map(|i| (f64::from(c[i]) * by) as u8).into_iter().chain([255]));
            Picture { rgba: rgba.collect(), ..p.clone() }
        };
        let old = page(1);
        assert!(remains(&old, &old, NAME), "a menu's clear shade: all as it was");
        assert!(remains(&old, &shade(&old, 0.46), NAME), "under a dialog's");
        // The dialog lies over most of it: what looks out is still read.
        let mut half = shade(&old, 0.46);
        half.fill(Rect { x: 0.0, y: 0.0, width: 85.0, height: 100.0 }, WHITE);
        assert!(remains(&old, &half, NAME));
        let mut all = shade(&old, 0.46);
        all.fill(Rect { x: 0.0, y: 0.0, width: 140.0, height: 60.0 }, WHITE);
        assert!(!remains(&old, &all, NAME), "all of it behind the dialog");
        assert!(!remains(&old, &picture(200, 100, |_, _| WHITE), NAME), "an empty place on the next screen");
        assert!(!remains(&old, &page(5), NAME), "other words in the same place");
        // Light words on a dark page.
        let dark = |by: f64| {
            let mut p = picture(200, 100, |_, _| [18, 18, 20, 255]);
            words(&mut p, NAME, 1, [18, 18, 20, 255], [235, 235, 240, 255]);
            shade(&p, by)
        };
        assert!(remains(&dark(1.0), &dark(0.46), NAME));
        assert!(!remains(&dark(1.0), &picture(200, 100, |_, _| [18, 18, 20, 255]), NAME));
        assert!(!remains(&old, &picture(50, 50, |_, _| WHITE), NAME), "a screen of another size");
    }

    #[test]
    fn the_share_that_differs_ignoring_noise() {
        let a = picture(10, 10, |_, _| [100, 100, 100, 255]);
        let noisy = picture(10, 10, |_, _| [110, 95, 100, 255]);
        assert_eq!(compare(&a, &noisy).unwrap().percent, 0.0);
        assert!(compare(&a, &noisy).unwrap().area.is_none());
        let changed = picture(10, 10, |x, y| if x < 2 && y < 5 { [0, 0, 0, 255] } else { [100, 100, 100, 255] });
        let d = compare(&a, &changed).unwrap();
        assert!((d.percent - 10.0).abs() < 1e-9, "{}", d.percent);
        let area = d.area.unwrap();
        assert_eq!((area.x, area.y, area.width, area.height), (0.0, 0.0, 2.0, 5.0), "around what differs");
        assert_eq!(&d.picture.rgba[..4], &[255, 0, 0, 255], "a differing pixel in red");
        assert!(compare(&a, &picture(5, 5, |_, _| [0; 4])).unwrap_err().contains("10x10"));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod marks {
    use super::*;

    #[test]
    fn a_ring_outside_the_element_and_a_box_over_a_secret() {
        let mut p = Picture { width: 20, height: 20, rgba: vec![255; 20 * 20 * 4] };
        let red = [255, 0, 0, 255];
        p.ring(Rect { x: 5.0, y: 5.0, width: 4.0, height: 4.0 }, 2, red);
        let at = |p: &Picture, x: u32, y: u32| p.rgba[((y * 20 + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(&p, 3, 3), red, "the ring");
        assert_eq!(at(&p, 6, 6), [255; 4], "the element itself untouched");
        assert_eq!(at(&p, 12, 12), [255; 4], "beyond the ring untouched");
        p.fill(Rect { x: 0.0, y: 0.0, width: 2.0, height: 2.0 }, [0, 0, 0, 255]);
        assert_eq!(at(&p, 1, 1), [0, 0, 0, 255]);
        assert!(!p.is_blank());
        assert!(Picture { width: 2, height: 2, rgba: [0, 0, 0, 255].repeat(4) }.is_blank());
        let a = p.around(Rect { x: 5.0, y: 5.0, width: 4.0, height: 4.0 }, 3.0).unwrap();
        assert_eq!((a.width, a.height), (10, 10));
    }
}
