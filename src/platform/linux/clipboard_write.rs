//! Puts a history entry back on the clipboard. The clipboard thread does it,
//! because on Wayland the content is served by its owner for as long as it
//! stays on the clipboard.

use anyhow::Result;

use super::{Target, clipboard};
pub use crate::platform::Content;

/// Replaces the clipboard.
pub fn write(_owner: Target, content: &Content) -> Result<()> {
    clipboard::write(content)
}
