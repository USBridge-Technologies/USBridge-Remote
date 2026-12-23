//! Pictures as old Windows programs know them. Only new ones take PNG.

use std::io;

/// Larger ones are nothing for a clipboard.
const MOST: u64 = 512 << 20;

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn stride(width: u32, bits: u32) -> usize {
    (width as usize * bits as usize).div_ceil(32) * 4
}

/// `None` if this kind is too old, or damaged.
pub fn to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let (header, width, height) = (number(dib, 0)?, number(dib, 4)?, number(dib, 8)? as i32);
    let (bits, compression, palette) = (number(dib, 12)? >> 16, number(dib, 16)?, number(dib, 32)?);
    let rows = height.unsigned_abs();
    let masks = match (compression, bits) {
        (0, 24 | 32) => 0,
        // Masks follow a short header and are a part of a long one.
        (3, 32) if [40, 44, 48].into_iter().zip([0x00ff_0000, 0xff00, 0xff]).all(|(at, mask)| number(dib, at) == Some(mask)) => if header == 40 { 12 } else { 0 },
        _ => return None,
    };
    if width == 0 || rows == 0 || u64::from(width) * u64::from(rows) * 4 > MOST {
        return None;
    }
    let (stride, bytes) = (stride(width, bits), bits as usize / 8);
    let start = header as usize + masks + palette as usize * 4;
    let pixels = dib.get(start..start.checked_add(stride * rows as usize)?)?;
    let mut rgb = Vec::with_capacity(width as usize * rows as usize * 3);
    let mut add = |row: &[u8]| row[..width as usize * bytes].chunks_exact(bytes).for_each(|p| rgb.extend([p[2], p[1], p[0]]));
    // The last row usually comes first.
    if height > 0 { pixels.chunks_exact(stride).rev().for_each(&mut add) } else { pixels.chunks_exact(stride).for_each(&mut add) }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, rows);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(png)
}

/// What is see-through becomes white.
pub fn from_png(png: &[u8]) -> io::Result<Vec<u8>> {
    let invalid = |e: png::DecodingError| io::Error::new(io::ErrorKind::InvalidData, e);
    let mut decoder = png::Decoder::new(png);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(invalid)?;
    let (width, height) = (reader.info().width, reader.info().height);
    if u64::from(width) * u64::from(height) * 4 > MOST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).map_err(invalid)?;
    let (stride, samples) = (stride(width, 24), info.color_type.samples());
    let mut dib = Vec::with_capacity(40 + stride * height as usize);
    for field in [40, width, height, 24 << 16 | 1, 0, (stride * height as usize) as u32, 0, 0, 0, 0] {
        dib.extend(field.to_le_bytes());
    }
    for row in pixels[..info.buffer_size()].chunks_exact(info.line_size).rev() {
        for pixel in row.chunks_exact(samples) {
            let alpha = if samples % 2 == 0 { u32::from(pixel[samples - 1]) } else { 255 };
            let over_white = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8;
            let [r, g, b] = if samples < 3 { [pixel[0]; 3] } else { [pixel[0], pixel[1], pixel[2]] };
            dib.extend([b, g, r].map(over_white));
        }
        dib.resize(dib.len().next_multiple_of(4), 0);
    }
    Ok(dib)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(color: png::ColorType, width: u32, pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, 2);
        encoder.set_color(color);
        encoder.write_header().unwrap().write_image_data(pixels).unwrap();
        out
    }

    #[test]
    fn a_picture_goes_both_ways() {
        let pixels = [255, 0, 0, 0, 255, 0, 0, 0, 255, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        let dib = from_png(&png(png::ColorType::Rgb, 3, &pixels)).unwrap();
        assert_eq!(dib.len(), 40 + 2 * 12);
        assert_eq!(dib[40..49], [3, 2, 1, 6, 5, 4, 9, 8, 7], "the last row first");
        let back = to_png(&dib).unwrap();
        let mut reader = png::Decoder::new(&back[..]).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut out).unwrap();
        assert_eq!(out, pixels);
    }

    #[test]
    fn see_through_is_white_and_masks_are_skipped() {
        let dib = from_png(&png(png::ColorType::Rgba, 1, &[9, 9, 9, 0, 0, 0, 0, 255])).unwrap();
        assert_eq!((&dib[40..43], &dib[44..47]), (&[0; 3][..], &[255; 3][..]));
        let mut screenshot: Vec<u8> = [40u32, 1, (-1i32) as u32, 32 << 16 | 1, 3, 0, 0, 0, 0, 0, 0xff_0000, 0xff00, 0xff].iter().flat_map(|n| n.to_le_bytes()).collect();
        assert!(to_png(&screenshot).is_none(), "cut off");
        screenshot.extend([1, 2, 3, 0]);
        assert!(to_png(&screenshot).is_some());
        assert!(to_png(b"").is_none() && from_png(b"no").is_err());
    }
}
