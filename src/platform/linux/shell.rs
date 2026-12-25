use std::{path::Path, process::Command, thread};

use anyhow::{Context as _, Result};

/// Opens a text file with the program the desktop uses for it.
pub fn edit_text_file(path: &Path) -> Result<()> {
    run(Command::new("xdg-open").arg(path))
        .with_context(|| format!("failed to open {}", path.display()))
}

/// Starts a program and collects it when it ends.
pub fn run(command: &mut Command) -> Result<()> {
    let mut child = command.spawn()?;
    thread::spawn(move || child.wait());
    Ok(())
}
