//! Everything that talks to Win32.

pub mod autostart;
pub mod caret;
pub mod clipboard;
pub mod clipboard_write;
pub mod dialog;
pub mod hook;
pub mod input;
pub mod installer;
pub mod keyboard;
pub mod ocr;
mod placement;
pub mod protect;
pub mod shell;
pub mod shell_image;
pub mod single_instance;
pub mod source_app;
pub mod tray;
pub mod version;
pub mod window;

use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, SPI_GETCLIENTAREAANIMATION,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
};

/// Whether Windows is set to animate, which people turn off to reduce motion.
pub fn animations_enabled() -> bool {
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: the setting is a `BOOL`, written to a valid pointer.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || enabled.as_bool()
}

/// The window that has keyboard focus.
pub fn foreground() -> HWND {
    // SAFETY: plain query.
    unsafe { GetForegroundWindow() }
}

/// The mouse pointer as an empty rectangle, for placing the popup.
pub fn cursor() -> Option<RECT> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(RECT {
        left: point.x,
        top: point.y,
        right: point.x,
        bottom: point.y,
    })
}
