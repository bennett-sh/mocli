//! Everything that talks to the operating system. The same names are offered
//! by `win` and `linux`.

pub mod hotkey;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
pub use win::*;

use std::path::PathBuf;

use gpui_kit::Keystroke;

use crate::store::Blob;

/// What goes on the clipboard.
pub enum Content {
    Text {
        text: String,
        html: Option<Vec<u8>>,
        rtf: Option<Vec<u8>>,
    },
    Image {
        png: Vec<u8>,
    },
    Files(Vec<PathBuf>),
}

/// Messages from the platform layer (and the popup view) to the app controller.
#[derive(Debug)]
pub enum Event {
    Show,
    /// Closed from the popup or with the shortcut: focus returns to the app.
    Hide,
    /// The user moved on to something else, which keeps focus.
    Dismiss,
    /// A key captured for the popup while another app keeps keyboard focus.
    #[cfg_attr(not(windows), allow(dead_code))]
    Key(Keystroke),
    /// Use a history entry, which also closes the popup.
    Activate {
        id: i64,
        how: Activation,
    },
    HistoryChanged,
    /// Put derived text on the clipboard and close, pasting it if asked.
    UseText {
        text: String,
        paste: bool,
    },
    /// Open an address or a file with its default program.
    Open(OpenTarget),
    /// Show a file in Explorer.
    Reveal(PathBuf),
    /// Open a stored picture with its default program.
    OpenStored(Blob),
    /// Ask where to keep a copy of a stored image.
    SaveImage(Blob),
    /// Stop saving what a program copies.
    IgnoreApp(String),
    TogglePrivate,
    ConfigChanged,
    OpenSettings,
    OpenConfig,
    /// The update check started or finished.
    UpdateChecked,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    Address(String),
    File(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    /// Into the focused app, with formatting.
    Paste,
    /// Into the focused app, as plain text.
    PastePlain,
    /// Onto the clipboard only.
    Copy,
}
