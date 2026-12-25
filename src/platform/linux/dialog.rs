//! A question asked before there is any window to ask it in, through the
//! desktop's own dialog tool.

use std::process::Command;

/// Asks a yes-or-no question. With no way to ask, the answer is "no".
pub fn confirm(question: &str) -> bool {
    let kdialog = Command::new("kdialog")
        .args(["--title", "mocli", "--warningyesno", question])
        .status();
    let status = kdialog.or_else(|_| {
        Command::new("zenity")
            .args(["--question", "--title=mocli", "--default-cancel"])
            .arg(format!("--text={question}"))
            .status()
    });
    match status {
        Ok(status) => status.success(),
        Err(error) => {
            tracing::error!(%error, "neither kdialog nor zenity could ask");
            false
        }
    }
}
