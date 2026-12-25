//! Synthetic key presses, through the desktop's `RemoteDesktop` portal. The
//! person allows this once; the desktop then remembers it.
//!
//! A session lasts a few seconds past the last paste, so Plasma does not show a
//! remote control indicator all day.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use ashpd::{
    desktop::{
        PersistMode, Session,
        remote_desktop::{DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions},
    },
    enumflags2::BitFlags,
};
use futures_lite::future::block_on;

use super::desktop;
use crate::{paths, platform::hotkey::PasteKeys};

/// How long a session is kept after it was last used.
const IDLE: Duration = Duration::from_secs(10);
/// A start slower than this asked the person something, after which the focus
/// may be anywhere.
const UNATTENDED: Duration = Duration::from_secs(3);
/// Lets keys still held from the popup come up.
const RELEASE_DELAY: Duration = Duration::from_millis(100);

struct Live {
    portal: RemoteDesktop,
    session: Session<RemoteDesktop>,
    used: Instant,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

/// Where the desktop's proof of the permission is kept.
fn token_file() -> Result<PathBuf> {
    Ok(paths::data_dir()?.join("input.token"))
}

async fn start() -> Result<Live> {
    let connection = desktop::portal_connection().await?;
    let portal = RemoteDesktop::with_connection(connection)
        .await
        .context("the desktop has no remote desktop portal")?;
    let session = portal.create_session(Default::default()).await?;
    let file = token_file()?;
    let token = fs::read_to_string(&file).ok();
    portal
        .select_devices(
            &session,
            SelectDevicesOptions::default()
                .set_devices(BitFlags::from(DeviceType::Keyboard))
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref()),
        )
        .await?
        .response()?;
    let started = portal
        .start(&session, None, Default::default())
        .await?
        .response()
        .context("sending key presses was not allowed")?;
    // Each token works once; the next one replaces it.
    if let Some(token) = started.restore_token()
        && let Err(error) = fs::write(&file, token)
    {
        tracing::warn!(%error, "could not remember the permission to paste");
    }
    Ok(Live {
        portal,
        session,
        used: Instant::now(),
    })
}

/// Asks for the permission at start, when a dialog is no surprise, rather than
/// in the middle of the first paste.
pub fn authorize() {
    if token_file().is_ok_and(|file| file.exists()) {
        return;
    }
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    match block_on(start()) {
        Ok(started) => {
            *live = Some(started);
            drop(live);
            close_when_idle();
        }
        Err(error) => tracing::warn!(error = format!("{error:#}"), "cannot paste"),
    }
}

fn close_when_idle() {
    thread::spawn(|| {
        thread::sleep(IDLE);
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        // A later use has its own timer.
        if let Some(idle) = live.take_if(|live| live.used.elapsed() >= IDLE)
            && let Err(error) = block_on(idle.session.close())
        {
            tracing::debug!(%error, "could not end the input session");
        }
    });
}

/// The X keysym for a virtual-key code; symbols rather than key positions, so
/// the keyboard layout does not matter.
fn keysym(vk: u16) -> i32 {
    match vk {
        0x20 => 0x20,
        // Insert.
        0x2D => 0xFF63,
        // F1 onwards.
        0x70..=0x87 => 0xFFBE + i32::from(vk - 0x70),
        other => i32::from((other as u8).to_ascii_lowercase()),
    }
}

/// Presses the paste keys in the focused app. Blocks, so call it off the UI
/// thread.
pub fn paste(PasteKeys(keys): PasteKeys) -> Result<()> {
    let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    let live = match &mut *live {
        Some(live) => live,
        slot => {
            let began = Instant::now();
            let started = slot.insert(block_on(start())?);
            anyhow::ensure!(
                began.elapsed() < UNATTENDED,
                "waited for a permission, so the entry was only copied"
            );
            started
        }
    };
    thread::sleep(RELEASE_DELAY);

    let strokes: Vec<i32> = [
        // Super, Control, Alt and Shift, the left ones.
        (keys.mods.win, 0xFFEB),
        (keys.mods.ctrl, 0xFFE3),
        (keys.mods.alt, 0xFFE9),
        (keys.mods.shift, 0xFFE1),
    ]
    .into_iter()
    .filter_map(|(held, sym)| held.then_some(sym))
    .chain([keysym(keys.vk)])
    .collect();

    let press = |sym: i32, state: KeyState| {
        block_on(
            live.portal
                .notify_keyboard_keysym(&live.session, sym, state, Default::default()),
        )
    };
    let pressed: Result<(), ashpd::Error> = strokes
        .iter()
        .try_for_each(|&sym| press(sym, KeyState::Pressed));
    // Release even after a failure, so no key stays stuck.
    for &sym in strokes.iter().rev() {
        let _ = press(sym, KeyState::Released);
    }
    live.used = Instant::now();
    close_when_idle();
    pressed.context("the desktop refused the key presses")
}

#[cfg(test)]
mod tests {
    use super::keysym;

    #[test]
    fn keys_become_symbols() {
        assert_eq!(keysym(u16::from(b'V')), 0x76);
        assert_eq!(keysym(0x2D), 0xFF63);
        assert_eq!(keysym(0x7B), 0xFFC9);
    }
}
