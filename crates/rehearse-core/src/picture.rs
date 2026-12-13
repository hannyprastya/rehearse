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

/// How two pictures of one size compare.
#[derive(Debug, Clone)]
pub struct Difference {
    /// The share of pixels that differ, in percent.
    pub percent: f64,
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
    const NOISE: i32 = 24;
    let mut differing = 0usize;
    let mut out = Vec::with_capacity(now.rgba.len());
    for (a, b) in kept.rgba.chunks(4).zip(now.rgba.chunks(4)) {
        let off = a.iter().zip(b).any(|(x, y)| (i32::from(*x) - i32::from(*y)).abs() > NOISE);
        if off {
            differing += 1;
            out.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            out.extend(b[..3].iter().map(|c| 128 + c / 2));
            out.push(255);
        }
    }
    let total = (now.width * now.height).max(1) as f64;
    Ok(Difference {
        percent: differing as f64 * 100.0 / total,
        picture: Picture { width: now.width, height: now.height, rgba: out },
    })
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
    fn the_share_that_differs_ignoring_noise() {
        let a = picture(10, 10, |_, _| [100, 100, 100, 255]);
        let noisy = picture(10, 10, |_, _| [110, 95, 100, 255]);
        assert_eq!(compare(&a, &noisy).unwrap().percent, 0.0);
        let changed = picture(10, 10, |x, y| if x < 2 && y < 5 { [0, 0, 0, 255] } else { [100, 100, 100, 255] });
        let d = compare(&a, &changed).unwrap();
        assert!((d.percent - 10.0).abs() < 1e-9, "{}", d.percent);
        assert_eq!(&d.picture.rgba[..4], &[255, 0, 0, 255], "a differing pixel in red");
        assert!(compare(&a, &picture(5, 5, |_, _| [0; 4])).unwrap_err().contains("10x10"));
    }
}
