//! Linux programs carry no version resource.

use std::path::Path;

#[derive(Debug, Default)]
#[allow(dead_code, reason = "only Windows fills this in")]
pub struct VersionInfo {
    pub description: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
    pub company: Option<String>,
}

pub fn read(_path: &Path) -> Option<VersionInfo> {
    None
}
