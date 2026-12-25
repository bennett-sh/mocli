//! The global shortcut, registered through the desktop's `GlobalShortcuts`
//! portal. On Plasma, registering opens a dialog where the person confirms or
//! changes the keys, and the shortcut then appears in System Settings.
//!
//! The popup takes keyboard focus itself, so unlike on Windows no keys or
//! clicks are watched.

use std::{
    process::Command,
    sync::{
        Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use anyhow::{Context as _, Result};
use ashpd::desktop::global_shortcuts::{
    BindShortcutsOptions, ConfigureShortcutsOptions, GlobalShortcuts, NewShortcut, Shortcut,
};
use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt as _, future};

use super::{Anchor, Target, desktop, input, shell, single_instance};
use crate::platform::{Event, hotkey::Hotkey};

const SHORTCUT: &str = "toggle";

static OPEN: AtomicBool = AtomicBool::new(false);
static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();
static COMMANDS: OnceLock<Sender<Request>> = OnceLock::new();
/// The keys the desktop says are bound, in its own words.
static TRIGGER: Mutex<String> = Mutex::new(String::new());

enum Request {
    /// The shortcut in the settings changed.
    Rebind(Hotkey),
    /// Show the desktop's dialog for changing it.
    Configure,
}

pub fn open() {
    OPEN.store(true, Ordering::SeqCst);
}

pub fn close() {
    OPEN.store(false, Ordering::SeqCst);
}

pub fn target() -> Target {
    Target
}

/// Clicks are not watched, so there is nothing to remember.
pub fn set_popup_rect(_rect: Option<Anchor>) {}

pub fn configure(hotkey: Hotkey, _divert_keys: bool) {
    if let Some(commands) = COMMANDS.get() {
        let _ = commands.try_send(Request::Rebind(hotkey));
    }
}

/// The bound keys, such as "Meta+V", once the desktop has told.
pub fn trigger() -> Option<String> {
    let trigger = TRIGGER.lock().unwrap_or_else(PoisonError::into_inner);
    (!trigger.is_empty()).then(|| trigger.clone())
}

pub fn configure_shortcut() {
    if let Some(commands) = COMMANDS.get() {
        let _ = commands.try_send(Request::Configure);
    }
}

fn toggle() {
    let Some(events) = EVENTS.get() else { return };
    let event = if OPEN.fetch_xor(true, Ordering::SeqCst) {
        Event::Hide
    } else {
        Event::Show
    };
    // The channel is unbounded, so this only fails during shutdown.
    let _ = events.try_send(event);
}

/// Starts listening. Registering waits for the person, so it does not hold up
/// the start; a desktop without the portal still has `mocli toggle`.
pub fn spawn(hotkey: Hotkey, _divert_keys: bool, events: Sender<Event>) -> Result<()> {
    let _ = EVENTS.set(events);
    single_instance::serve(|request| match request {
        single_instance::Request::Toggle => toggle(),
        single_instance::Request::Show => {
            if !OPEN.load(Ordering::SeqCst) {
                toggle();
            }
        }
    })?;

    let (commands, incoming) = async_channel::unbounded();
    let _ = COMMANDS.set(commands);
    thread::Builder::new()
        .name("global-shortcut".into())
        .spawn(move || {
            if let Err(error) = future::block_on(listen(hotkey, incoming)) {
                tracing::error!(
                    error = format!("{error:#}"),
                    "no global shortcut; bind `mocli toggle` to keys in the system settings"
                );
                // Pasting still needs its permission.
                input::authorize();
            }
        })?;
    Ok(())
}

/// A shortcut as the XDG specification writes it, such as `LOGO+v`.
fn portal_trigger(hotkey: Hotkey) -> String {
    let mut parts = Vec::new();
    for (held, name) in [
        (hotkey.mods.ctrl, "CTRL"),
        (hotkey.mods.alt, "ALT"),
        (hotkey.mods.shift, "SHIFT"),
        (hotkey.mods.win, "LOGO"),
    ] {
        if held {
            parts.push(name.to_owned());
        }
    }
    let key = match hotkey.to_string().rsplit('+').next() {
        Some("Space") => "space".to_owned(),
        Some(key) if key.len() == 1 => key.to_ascii_lowercase(),
        Some(key) => key.to_owned(),
        None => String::new(),
    };
    parts.push(key);
    parts.join("+")
}

fn remember(shortcuts: &[Shortcut]) {
    if let Some(shortcut) = shortcuts.iter().find(|s| s.id() == SHORTCUT) {
        tracing::info!(keys = shortcut.trigger_description(), "global shortcut");
        shortcut
            .trigger_description()
            .clone_into(&mut TRIGGER.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

enum Wake {
    Activated(String),
    Changed(Vec<Shortcut>),
    Command(Request),
    End,
}

async fn listen(mut hotkey: Hotkey, commands: Receiver<Request>) -> Result<()> {
    let connection = desktop::portal_connection().await?;
    let portal = GlobalShortcuts::with_connection(connection)
        .await
        .context("the desktop has no global shortcuts portal")?;
    let mut activated = portal.receive_activated().await?;
    let mut changed = portal.receive_shortcuts_changed().await?;
    let mut authorized = false;

    'session: loop {
        let session = portal.create_session(Default::default()).await?;
        let trigger = portal_trigger(hotkey);
        let shortcut = NewShortcut::new(SHORTCUT, "Show or hide the clipboard history")
            .preferred_trigger(trigger.as_str());
        let bound = portal
            .bind_shortcuts(&session, &[shortcut], None, BindShortcutsOptions::default())
            .await?
            .response()
            .context("the shortcut was not registered")?;
        remember(bound.shortcuts());
        // After the shortcut's dialog, so the two do not open on top of each other.
        if !std::mem::replace(&mut authorized, true) {
            thread::spawn(input::authorize);
        }

        loop {
            let activation = async {
                activated.next().await.map_or(Wake::End, |event| {
                    Wake::Activated(event.shortcut_id().to_owned())
                })
            };
            let change = async {
                changed
                    .next()
                    .await
                    .map_or(Wake::End, |event| Wake::Changed(event.shortcuts().to_vec()))
            };
            let command = async { commands.recv().await.map_or(Wake::End, Wake::Command) };
            match future::or(activation, future::or(change, command)).await {
                Wake::Activated(id) if id == SHORTCUT => toggle(),
                Wake::Activated(_) => {}
                Wake::Changed(shortcuts) => remember(&shortcuts),
                Wake::Command(Request::Rebind(new)) => {
                    if new != hotkey {
                        hotkey = new;
                        session.close().await?;
                        continue 'session;
                    }
                }
                Wake::Command(Request::Configure) => {
                    let shown = portal.version() >= 2
                        && portal
                            .configure_shortcuts(
                                &session,
                                None,
                                ConfigureShortcutsOptions::default(),
                            )
                            .await
                            .inspect_err(|error| tracing::warn!(%error, "no shortcut dialog"))
                            .is_ok();
                    if !shown
                        && let Err(error) =
                            shell::run(Command::new("systemsettings").arg("kcm_keys"))
                    {
                        tracing::warn!(%error, "could not open the shortcut settings");
                    }
                }
                Wake::End => return Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::portal_trigger;

    #[test]
    fn writes_shortcuts_the_portal_way() {
        for (ours, theirs) in [
            ("Win+V", "LOGO+v"),
            ("Ctrl+Alt+Shift+9", "CTRL+ALT+SHIFT+9"),
            ("Ctrl+Space", "CTRL+space"),
            ("Alt+Insert", "ALT+Insert"),
            ("F12", "F12"),
        ] {
            assert_eq!(portal_trigger(ours.parse().unwrap()), theirs);
        }
    }
}
