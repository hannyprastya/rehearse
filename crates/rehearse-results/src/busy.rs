//! How much there is to see in each part of a picture, so that a callout can be put where it hides
//! the least.

/// The cells along a picture's longer side.
const CELLS: u32 = 48;
/// How different two pixels side by side are, of 255, for an edge: a letter's, not a shade's.
const EDGE: i32 = 24;
/// The share of a cell's pixels on an edge that is as full as text gets.
const FULL: f64 = 0.35;

/// A row of digits for each row of cells: 0 is empty, 9 as full as text. None when it is no PNG.
pub(crate) fn busy(png: &[u8]) -> Option<Vec<String>> {
    let (width, height, light) = lightness(png)?;
    let cell = width.max(height).div_ceil(CELLS).max(1);
    let at = |x: u32, y: u32| i32::from(light.get((y * width + x) as usize).copied().unwrap_or(0));
    let rows = (0..height).step_by(cell as usize).map(|top| {
        let row = (0..width).step_by(cell as usize).map(|left| {
            let (right, bottom) = ((left + cell).min(width), (top + cell).min(height));
            let pixels = f64::from((right - left) * (bottom - top));
            let edges = (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).filter(|&(x, y)| {
                let here = at(x, y);
                (x > 0 && (here - at(x - 1, y)).abs() > EDGE) || (y > 0 && (here - at(x, y - 1)).abs() > EDGE)
            });
            let full = (edges.count() as f64 / pixels / FULL * 9.0).ceil().min(9.0) as u32;
            char::from_digit(full, 10).unwrap_or('9')
        });
        row.collect()
    });
    Some(rows.collect())
}

/// A PNG's width, height, and each pixel's lightness.
fn lightness(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let grey = matches!(info.color_type, png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha);
    let of = |c: &[u8]| match c {
        [r, g, b, ..] if !grey => ((u32::from(*r) * 54 + u32::from(*g) * 183 + u32::from(*b) * 19) >> 8) as u8,
        [g, ..] => *g,
        [] => 0,
    };
    let light = buf.get(..info.buffer_size())?.chunks(info.color_type.samples()).map(of).collect();
    Some((info.width, info.height, light))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, dark: impl Fn(u32, u32) -> bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        let px = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let rgb: Vec<u8> = px.flat_map(|(x, y)| [if dark(x, y) { 20 } else { 250 }; 3]).collect();
        w.write_image_data(&rgb).unwrap();
        w.finish().unwrap();
        out
    }

    #[test]
    fn text_is_full_and_plain_colour_is_empty() {
        // Letters, near enough, at the top left; a plain dark box at the bottom right.
        let words = |x: u32, y: u32| x < 100 && y < 20 && x % 5 < 2;
        let map = busy(&png(480, 200, |x, y| words(x, y) || (x >= 300 && y >= 100))).unwrap();
        assert_eq!((map.len(), map[0].len()), (20, 48));
        assert!(map[..2].iter().all(|row| row[..10].chars().all(|d| d >= '8')), "{map:#?}");
        assert!(map[0].ends_with("000000") && map[19].ends_with("000000"), "{map:#?}");
        assert_eq!(busy(b"no picture"), None);
    }

    #[test]
    fn a_tall_pictures_cells_are_as_square_as_a_wide_ones() {
        let map = busy(&png(200, 480, |_, _| false)).unwrap();
        assert_eq!((map.len(), map[0].len()), (48, 20));
    }
}
