//! Photos for import. Phone photos are often stored sideways with an orientation tag, and
//! carry location data. Loading here turns them the right way up and re-encodes them, which
//! also drops every metadata field (GPS, camera, time) before anything is saved.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::Result;

/// Longest side kept for stored page images and photos. Plenty for reading on screen and
/// for OCR, and keeps the collection small.
pub const MAX_SIDE: u32 = 2400;

pub fn load(bytes: &[u8]) -> Result<DynamicImage> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    Ok(img)
}

/// JPEG bytes with no metadata, for the media store.
pub fn to_jpeg(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    let rgb = img.to_rgb8();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    rgb.write_with_encoder(enc)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_shrinks() {
        let img = DynamicImage::new_rgb8(3000, 1000);
        let mut png = Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let loaded = load(png.get_ref()).unwrap();
        assert_eq!((loaded.width(), loaded.height()), (2400, 800));
        let jpg = to_jpeg(&loaded).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
    }

    #[test]
    fn rejects_garbage() {
        assert!(load(b"definitely not an image").is_err());
    }
}
