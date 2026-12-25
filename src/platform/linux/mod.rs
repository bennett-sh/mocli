//! Everything that talks to the Linux desktop: the XDG portals, Wayland and
//! D-Bus. Written for KDE Plasma on Wayland.

pub mod autostart;
pub mod caret;
pub mod clipboard;
pub mod clipboard_write;
mod data_control;
pub mod desktop;
pub mod dialog;
pub mod hook;
pub mod input;
pub mod installer;
pub mod ocr;
pub mod protect;
pub mod shell;
pub mod shell_image;
pub mod single_instance;
pub mod source_app;
pub mod tray;
pub mod version;
pub mod window;

use std::{env, fs, path::PathBuf};

/// Wayland does not say which app has focus, so every target looks the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target;

/// Wayland tells apps neither where the pointer nor another app's caret is, so
/// there is never anything to place the popup next to.
#[derive(Clone, Copy, Debug)]
pub struct Anchor;

pub fn foreground() -> Target {
    Target
}

pub fn cursor() -> Option<Anchor> {
    None
}

/// `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME` and the like, or their default under
/// the home folder.
pub fn xdg_dir(variable: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        // The specification says to ignore relative paths.
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(fallback)))
}

/// Whether Plasma is set to animate, which people turn off to reduce motion.
pub fn animations_enabled() -> bool {
    xdg_dir("XDG_CONFIG_HOME", ".config")
        .and_then(|config| fs::read_to_string(config.join("kdeglobals")).ok())
        .is_none_or(|settings| !animations_off(&settings))
}

fn animations_off(kdeglobals: &str) -> bool {
    kdeglobals
        .lines()
        .filter_map(|line| line.trim().strip_prefix("AnimationDurationFactor="))
        .any(|factor| factor.trim().parse() == Ok(0.0_f32))
}

#[cfg(test)]
mod tests {
    use super::animations_off;

    #[test]
    fn reads_whether_plasma_animates() {
        assert!(animations_off("[KDE]\nAnimationDurationFactor=0\n"));
        assert!(!animations_off("[KDE]\nAnimationDurationFactor=0.5\n"));
        assert!(!animations_off(""));
    }
}
