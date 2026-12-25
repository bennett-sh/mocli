//! Text recognition with Tesseract, if it is installed.

use std::{
    io::Write as _,
    process::{Command, Stdio},
    thread,
};

use anyhow::{Context as _, Result};
use image::{ImageFormat, RgbaImage};

pub fn init_thread() {}

pub struct Recognizer {
    /// Such as "eng+deu".
    languages: String,
}

impl Recognizer {
    /// Fails if Tesseract or its language data is missing.
    pub fn new() -> Result<Self> {
        let listed = Command::new("tesseract")
            .arg("--list-langs")
            .output()
            .context("text recognition needs tesseract")?;
        // The first line is a heading; "osd" only detects orientation.
        let languages = String::from_utf8_lossy(&listed.stdout)
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|language| !language.is_empty() && *language != "osd")
            .collect::<Vec<_>>()
            .join("+");
        anyhow::ensure!(!languages.is_empty(), "tesseract has no language data");
        Ok(Self { languages })
    }

    /// The text in `picture`, one line per line, possibly empty.
    pub fn read(&self, picture: &RgbaImage) -> Result<String> {
        let mut png = std::io::Cursor::new(Vec::new());
        on_white(picture).write_to(&mut png, ImageFormat::Png)?;
        let mut child = Command::new("tesseract")
            .args(["stdin", "stdout", "-l", &self.languages])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().context("no input pipe")?;
        let writer = thread::spawn(move || input.write_all(png.get_ref()));
        let output = child.wait_with_output()?;
        let _ = writer.join();
        anyhow::ensure!(output.status.success(), "tesseract failed");
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

/// Transparent parts would otherwise read as black.
fn on_white(picture: &RgbaImage) -> RgbaImage {
    let mut flat = picture.clone();
    for pixel in flat.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
    flat
}
