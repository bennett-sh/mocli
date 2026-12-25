//! Wayland keeps other apps' text cursors private, so nothing is ever found.

use anyhow::Result;

use super::{Anchor, Target};

pub struct Locator;

impl Locator {
    pub fn spawn() -> Result<Self> {
        Ok(Self)
    }

    pub fn locate(&self, _window: Target) -> Option<Anchor> {
        None
    }
}
