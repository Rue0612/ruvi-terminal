//! What a display that only exists in memory shows. Xvfb keeps it in a file
//! in the format of X11's window dumps (XWD).

/// Bytes of a pixel: blue, green, red and one that says nothing.
const PIXEL_LEN: usize = 4;
/// Bytes of a color in the table that comes before the pixels.
const COLOR_LEN: usize = 12;
/// Where the numbers of the header are, counted in numbers of 4 bytes.
const HEADER_LEN: usize = 0;
const WIDTH: usize = 4;
const HEIGHT: usize = 5;
const BITS_PER_PIXEL: usize = 11;
const ROW_LEN: usize = 12;
const COLORS: usize = 19;

/// Pixels of a window in the corner of the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub width: usize,
    pub height: usize,
}

/// The pixels of a window, row after row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub area: Area,
    pub pixels: Vec<u8>,
}

impl Frame {
    /// Whether it has only one color.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        let (pixels, _) = self.pixels.as_chunks::<PIXEL_LEN>();
        pixels.iter().all(|pixel| Some(pixel) == pixels.first())
    }
}

/// The window of `area` in the dump `screen`.
///
/// # Errors
/// The window doesn't fit, or this is no such dump.
pub fn find(screen: &[u8], area: Area) -> Result<Frame, String> {
    let odd = "the display has a form that isn't known";
    let number = |index: usize| {
        let bytes = screen.get(index * 4..)?.first_chunk::<4>()?;
        usize::try_from(u32::from_be_bytes(*bytes)).ok()
    };
    let header = |index| number(index).ok_or(odd);
    if header(BITS_PER_PIXEL)? != PIXEL_LEN * 8 {
        return Err(odd.to_owned());
    }
    if area.width == 0 || area.height == 0 {
        return Err("the window is empty".to_owned());
    }
    if area.width > header(WIDTH)? || area.height > header(HEIGHT)? {
        return Err("the font is too big for a picture".to_owned());
    }
    let start = header(HEADER_LEN)? + header(COLORS)? * COLOR_LEN;
    let rows = screen.get(start..).ok_or(odd)?;
    let rows = rows.chunks_exact(header(ROW_LEN)?.max(1)).take(area.height);
    let mut pixels = Vec::with_capacity(area.width * area.height * PIXEL_LEN);
    for row in rows {
        pixels.extend_from_slice(row.get(..area.width * PIXEL_LEN).ok_or(odd)?);
    }
    if pixels.len() != area.width * area.height * PIXEL_LEN {
        return Err(odd.to_owned());
    }
    Ok(Frame { area, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A display of 3x2 with one color in its table, whose pixels count up.
    fn dump() -> Vec<u8> {
        let mut header = [0_u32; 25];
        header[HEADER_LEN] = 100;
        (header[WIDTH], header[HEIGHT]) = (3, 2);
        (header[BITS_PER_PIXEL], header[ROW_LEN], header[COLORS]) = (32, 12, 1);
        let mut dump: Vec<u8> = header.iter().flat_map(|n| n.to_be_bytes()).collect();
        dump.extend([0xff; COLOR_LEN]);
        dump.extend(0..24);
        dump
    }

    #[test]
    fn a_window_is_the_corner_of_the_display() {
        let area = Area {
            width: 2,
            height: 2,
        };
        let frame = find(&dump(), area).unwrap();
        let expected: Vec<u8> = (0..8).chain(12..20).collect();
        assert_eq!(frame.pixels, expected);
        assert!(!frame.is_blank());
        let blank = Frame {
            area,
            pixels: [1, 2, 3, 0].repeat(4),
        };
        assert!(blank.is_blank());
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let area = |width, height| Area { width, height };
        for wrong in [area(4, 1), area(1, 3), area(0, 1)] {
            find(&dump(), wrong).unwrap_err();
        }
        let whole = dump();
        for len in [0, 50, 110, whole.len() - 1] {
            find(&whole[..len], area(3, 2)).unwrap_err();
        }
    }
}
