//! A thumbnail for a copied picture file. There are no program icons to show,
//! because Wayland does not say which program a copy came from.

use std::path::Path;

use image::{ImageReader, Limits, RgbaImage};

pub fn init_thread() {}

/// Renders up to `size` pixels square. `None` if the file is not a picture.
pub fn render(path: &Path, size: u32) -> Option<RgbaImage> {
    // Opening a pipe or a device would block.
    if !path.is_file() {
        return None;
    }
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    reader.limits(Limits::default());
    Some(reader.decode().ok()?.thumbnail(size, size).into_rgba8())
}
