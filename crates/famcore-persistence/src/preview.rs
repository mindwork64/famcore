//! Bounded save-state preview thumbnails.

use crate::Error;

/// Maximum preview width in pixels.
pub const MAX_PREVIEW_WIDTH: u16 = 64;
/// Maximum preview height in pixels.
pub const MAX_PREVIEW_HEIGHT: u16 = 60;

/// A small RGBA8 thumbnail stored with a save state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Width in pixels, 1..=64.
    pub width: u16,
    /// Height in pixels, 1..=60.
    pub height: u16,
    /// `width * height * 4` RGBA bytes.
    pub rgba: Vec<u8>,
}

impl Preview {
    /// Validates an existing thumbnail.
    ///
    /// # Errors
    ///
    /// Returns [`Error::TooLarge`] for dimensions beyond the fixed bounds or [`Error::Format`] for
    /// a zero dimension or a byte length that does not match the dimensions.
    pub fn new(width: u16, height: u16, rgba: Vec<u8>) -> Result<Self, Error> {
        if width == 0 || height == 0 || width > MAX_PREVIEW_WIDTH || height > MAX_PREVIEW_HEIGHT {
            return Err(Error::Format(format!(
                "preview dimensions {width}x{height} are outside 1..={MAX_PREVIEW_WIDTH}x1..={MAX_PREVIEW_HEIGHT}"
            )));
        }
        let expected = usize::from(width) * usize::from(height) * 4;
        if rgba.len() != expected {
            return Err(Error::Format(format!(
                "preview has {} bytes; {width}x{height} needs {expected}",
                rgba.len()
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Downsamples an RGBA frame to at most 64x60 with nearest-neighbour sampling.
    ///
    /// The source frame is not resized or modified; only the preview copy is scaled.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Format`] when `frame` is not exactly `width * height * 4` bytes.
    pub fn from_frame(frame: &[u8], width: u16, height: u16) -> Result<Self, Error> {
        let expected = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| Error::Format("frame dimensions overflow".to_owned()))?;
        if width == 0 || height == 0 || frame.len() != expected {
            return Err(Error::Format(format!(
                "frame has {} bytes; {width}x{height} needs {expected}",
                frame.len()
            )));
        }
        let target_w = width.min(MAX_PREVIEW_WIDTH);
        let target_h = height.min(MAX_PREVIEW_HEIGHT);
        let mut rgba = Vec::with_capacity(usize::from(target_w) * usize::from(target_h) * 4);
        for y in 0..target_h {
            let src_y = u32::from(y) * u32::from(height) / u32::from(target_h);
            for x in 0..target_w {
                let src_x = u32::from(x) * u32::from(width) / u32::from(target_w);
                let offset = ((src_y * u32::from(width) + src_x) * 4) as usize;
                rgba.extend_from_slice(&frame[offset..offset + 4]);
            }
        }
        Self::new(target_w, target_h, rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_bounded_and_downsampled() {
        let frame = vec![0xAB; 256 * 240 * 4];
        let preview = Preview::from_frame(&frame, 256, 240).expect("preview");
        assert_eq!((preview.width, preview.height), (64, 60));
        assert_eq!(preview.rgba.len(), 64 * 60 * 4);
        assert!(preview.rgba.iter().all(|&byte| byte == 0xAB));
    }

    #[test]
    fn oversized_or_mismatched_previews_are_rejected() {
        assert!(Preview::new(65, 60, vec![0; 65 * 60 * 4]).is_err());
        assert!(Preview::new(64, 61, vec![0; 64 * 61 * 4]).is_err());
        assert!(Preview::new(2, 2, vec![0; 15]).is_err());
        assert!(Preview::new(0, 1, vec![]).is_err());
    }
}
