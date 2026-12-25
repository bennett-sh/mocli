#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod capture;
mod color;
mod config;
mod ingest;
mod logging;
mod paths;
mod platform;
mod reuse;
mod store;
mod ui;
mod update;

fn main() -> anyhow::Result<()> {
    // Before logging, so a `mocli toggle` leaves the log to the running app.
    let Some(_instance) = platform::single_instance::acquire()? else {
        return Ok(());
    };
    let _log_guard = logging::init()?;
    #[cfg(target_os = "linux")]
    {
        paths::keep_private()?;
        if let Err(error) = platform::desktop::install_entry() {
            tracing::warn!(error = format!("{error:#}"), "no desktop entry");
        }
    }

    let config = config::SharedConfig::load(paths::config_file()?);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting");

    app::run(config)
        .inspect_err(|error| tracing::error!(error = format!("{error:#}"), "fatal error"))
}
