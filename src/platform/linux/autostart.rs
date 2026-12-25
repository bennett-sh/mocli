//! "Start at login", through an XDG autostart entry. The file is the only
//! record of the setting.

use std::{env, fs, io::ErrorKind, path::PathBuf};

use anyhow::{Context as _, Result};

use super::{desktop, xdg_dir};

fn file() -> Result<PathBuf> {
    let config = xdg_dir("XDG_CONFIG_HOME", ".config").context("no home directory")?;
    Ok(config
        .join("autostart")
        .join(format!("{}.desktop", desktop::APP_ID)))
}

pub fn is_enabled() -> bool {
    file().is_ok_and(|file| file.is_file())
}

pub fn set(enabled: bool) -> Result<()> {
    let file = file()?;
    if !enabled {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).context("could not remove the startup entry")
            }
            _ => Ok(()),
        };
    }
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::write(file, desktop::entry(&env::current_exe()?)).context("could not add the startup entry")
}
