//! Wayland does not say which program a window or a copy belongs to.

use super::Target;

pub fn executable_of(_window: Target) -> Option<String> {
    None
}
