//! How the desktop knows mocli: its application id, the `.desktop` file
//! carrying that id, and the D-Bus connections the portals are asked over.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};
use ashpd::AppID;

use super::xdg_dir;

pub const APP_ID: &str = "io.github.bennett_sh.mocli";
const ICON: &[u8] = include_bytes!("../../../assets/icon.png");

fn data_home() -> Result<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share").context("no home directory")
}

/// The text of a `.desktop` file that starts `exe`.
pub fn entry(exe: &Path) -> String {
    // Quoted as the specification asks, for paths with spaces.
    let exe = exe
        .to_string_lossy()
        .replace('\\', r"\\\\")
        .replace('"', r#"\\""#)
        .replace('$', r"\\$")
        .replace('`', r"\\`")
        .replace('%', "%%");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=mocli\n\
         Comment=Clipboard history\n\
         Exec=\"{exe}\"\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Utility;\n\
         StartupNotify=false\n"
    )
}

/// The portals only accept an application id that has a `.desktop` file, so
/// write one for a copy that nothing installed. An existing one is left alone.
pub fn install_entry() -> Result<()> {
    let name = format!("{APP_ID}.desktop");
    let data = data_home()?;
    let system =
        env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    if env::split_paths(&system)
        .chain([data.clone()])
        .any(|directory| directory.join("applications").join(&name).is_file())
    {
        return Ok(());
    }
    let applications = data.join("applications");
    fs::create_dir_all(&applications)?;
    fs::write(applications.join(name), entry(&env::current_exe()?))?;
    let icons = data.join("icons/hicolor/256x256/apps");
    fs::create_dir_all(&icons)?;
    fs::write(icons.join(format!("{APP_ID}.png")), ICON)?;
    Ok(())
}

/// A session bus connection that the portals know to be mocli's. It is separate
/// from GPUI's, because a connection can only be named before its first use.
pub async fn portal_connection() -> Result<zbus::Connection> {
    let connection = zbus::Connection::session()
        .await
        .context("there is no session bus")?;
    let id = AppID::try_from(APP_ID).context("invalid application id")?;
    // Older portals have no registry and work out the app themselves.
    if let Err(error) = ashpd::register_host_app_with_connection(connection.clone(), id).await {
        tracing::debug!(%error, "could not name the app to the portal");
    }
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_quote_the_program() {
        let text = entry(Path::new("/opt/my apps/mo$li"));
        assert!(text.contains("Exec=\"/opt/my apps/mo\\\\$li\"\n"), "{text}");
    }
}
