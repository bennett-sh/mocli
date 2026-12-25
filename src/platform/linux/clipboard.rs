//! Watches and sets the clipboard through the data control protocols that
//! compositors offer to clipboard managers, on a dedicated thread.
//!
//! Content marked as private by its app is dropped before it is read.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read as _, Write as _},
    os::fd::AsFd as _,
    path::PathBuf,
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result};
use calloop::{
    EventLoop, LoopHandle, RegistrationToken,
    channel::{self, Channel},
    timer::{TimeoutAction, Timer},
};
use calloop_wayland_source::WaylandSource;
use image::{ImageFormat, ImageReader};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    pipe::{PipeFlags, pipe_with},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    backend::ObjectId,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use super::Target;
use super::data_control::{Change, Device, Listener, Manager, Offer, Source, dispatch};
use crate::{
    capture::{RawImage, Snapshot},
    config::SharedConfig,
    ingest::now_millis,
    platform::Content,
};

/// A type only mocli offers, on content it puts back from the history.
const SELF_MARKER: &str = "application/x-mocli-self";
/// What KDE apps and password managers mark secrets with.
const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";
const URI_LIST: &str = "text/uri-list";
const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
const IMAGE_TYPES: [&str; 5] = [
    "image/png",
    "image/webp",
    "image/jpeg",
    "image/bmp",
    "image/gif",
];
const RTF_TYPES: [&str; 2] = ["text/rtf", "application/rtf"];
/// Apps can fill the clipboard in several steps, so wait for it to settle.
const SETTLE: Duration = Duration::from_millis(80);
/// How long the owner of the clipboard has to hand over one format.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_TEXT_BYTES: usize = 20 * 1024 * 1024;
const MAX_FORMAT_BYTES: usize = 5 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;

enum Command {
    Write(Vec<(String, Vec<u8>)>, bool, mpsc::Sender<()>),
    Current(mpsc::Sender<Option<Snapshot>>),
}

static COMMANDS: OnceLock<channel::Sender<Command>> = OnceLock::new();

/// Content mocli put on the clipboard and still serves.
struct Owned {
    source: Source,
    formats: Vec<(String, Vec<u8>)>,
}

struct State {
    connection: Connection,
    manager: Manager,
    device: Device,
    qh: QueueHandle<State>,
    handle: LoopHandle<'static, State>,
    config: SharedConfig,
    snapshots: mpsc::Sender<Snapshot>,
    /// The types each announced offer has.
    offers: HashMap<ObjectId, Vec<String>>,
    selection: Option<Offer>,
    /// The first selection was there before mocli ran.
    started: bool,
    settling: Option<RegistrationToken>,
    owned: Option<Owned>,
    /// The same content as the primary selection, which some apps paste.
    primary: Option<Owned>,
    finished: bool,
}

/// Starts watching and returns once changes are being observed.
pub fn spawn(config: SharedConfig, snapshots: mpsc::Sender<Snapshot>) -> Result<()> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let (commands, incoming) = channel::channel();
    thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || match start(config, snapshots, incoming) {
            Ok((mut events, mut state)) => {
                let _ = ready_tx.send(Ok(()));
                while !state.finished {
                    if let Err(error) = events.dispatch(None, &mut state) {
                        tracing::error!(%error, "lost the clipboard");
                        break;
                    }
                }
            }
            Err(error) => {
                let _ = ready_tx.send(Err(error));
            }
        })?;
    ready_rx
        .recv()
        .context("the clipboard thread exited early")??;
    let _ = COMMANDS.set(commands);
    Ok(())
}

fn start(
    config: SharedConfig,
    snapshots: mpsc::Sender<Snapshot>,
    commands: Channel<Command>,
) -> Result<(EventLoop<'static, State>, State)> {
    let connection = Connection::connect_to_env().context("mocli needs a Wayland session")?;
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let qh = queue.handle();
    let manager = Manager::bind(&globals, &qh)?;
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).context("there is no seat")?;
    let device = manager.device(&seat, &qh);

    let events: EventLoop<'static, State> = EventLoop::try_new()?;
    let handle = events.handle();
    WaylandSource::new(connection.clone(), queue)
        .insert(handle.clone())
        .map_err(|error| anyhow::anyhow!("could not watch Wayland: {error}"))?;
    handle
        .insert_source(commands, |event, (), state: &mut State| {
            if let channel::Event::Msg(command) = event {
                state.run(command);
            }
        })
        .map_err(|error| anyhow::anyhow!("could not take commands: {error}"))?;

    let state = State {
        connection,
        manager,
        device,
        qh,
        handle,
        config,
        snapshots,
        offers: HashMap::new(),
        selection: None,
        started: false,
        settling: None,
        owned: None,
        primary: None,
        finished: false,
    };
    Ok((events, state))
}

fn request<T>(command: impl FnOnce(mpsc::Sender<T>) -> Command) -> Result<T> {
    let (reply, response) = mpsc::channel();
    COMMANDS
        .get()
        .context("the clipboard is not being watched")?
        .send(command(reply))
        .ok()
        .context("the clipboard thread has stopped")?;
    response
        .recv_timeout(READ_TIMEOUT * 5)
        .context("the clipboard did not answer")
}

pub(super) fn write(content: &Content) -> Result<()> {
    let primary = matches!(content, Content::Text { .. });
    let formats = formats(content)?;
    request(|reply| Command::Write(formats, primary, reply))
}

/// What is on the clipboard now, for putting it back later.
pub fn current(_owner: Target) -> Option<Snapshot> {
    request(Command::Current).ok().flatten()
}

/// Every type the content is offered as, with its bytes.
fn formats(content: &Content) -> Result<Vec<(String, Vec<u8>)>> {
    let mut formats = Vec::new();
    let mut offer = |name: &str, bytes: Vec<u8>| formats.push((name.to_owned(), bytes));
    match content {
        Content::Text { text, html, rtf } => {
            for name in TEXT_TYPES {
                offer(name, text.clone().into_bytes());
            }
            if let Some(html) = html {
                offer("text/html", html.clone());
            }
            if let Some(rtf) = rtf {
                for name in RTF_TYPES {
                    offer(name, rtf.clone());
                }
            }
        }
        Content::Image { png } => {
            // Checked, so a damaged picture is reported rather than pasted.
            ImageReader::with_format(std::io::Cursor::new(png), ImageFormat::Png)
                .into_dimensions()
                .context("the stored image is damaged")?;
            offer("image/png", png.clone());
        }
        Content::Files(paths) => {
            let uris: Vec<String> = paths
                .iter()
                .map(|path| {
                    url::Url::from_file_path(path)
                        .map(String::from)
                        .map_err(|()| anyhow::anyhow!("{} is not a full path", path.display()))
                })
                .collect::<Result<_>>()?;
            offer(URI_LIST, format!("{}\r\n", uris.join("\r\n")).into_bytes());
            // File managers that copy rather than link look for these.
            offer(
                "x-special/gnome-copied-files",
                format!("copy\n{}", uris.join("\n")).into_bytes(),
            );
            let names: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
            offer("text/plain;charset=utf-8", names.join("\n").into_bytes());
        }
    }
    // Tells the watcher that this change is not a new copy.
    offer(SELF_MARKER, vec![1]);
    Ok(formats)
}

/// The files of a `text/uri-list`, if every entry is a local file.
fn files(list: &[u8]) -> Vec<PathBuf> {
    String::from_utf8_lossy(list)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| url::Url::parse(line).ok()?.to_file_path().ok())
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// Reads `pipe` to its end, giving up on a slow or oversized sender.
fn drain(pipe: File, limit: usize) -> Option<Vec<u8>> {
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut pipe = pipe;
    let mut data = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let timeout = Timespec::try_from(left).ok()?;
        let mut ready = [PollFd::new(&pipe, PollFlags::IN)];
        if poll(&mut ready, Some(&timeout)).ok()? == 0 {
            return None;
        }
        match pipe.read(&mut chunk).ok()? {
            0 => return Some(data),
            read if data.len() + read > limit => return None,
            read => data.extend_from_slice(&chunk[..read]),
        }
    }
}

impl State {
    fn types(&self) -> &[String] {
        self.selection
            .as_ref()
            .and_then(|offer| self.offers.get(&offer.id()))
            .map_or(&[], Vec::as_slice)
    }

    /// The content of the first of `wanted` the selection has.
    fn receive(&self, wanted: &[&str], limit: usize) -> Option<Vec<u8>> {
        let offer = self.selection.as_ref()?;
        let name = wanted
            .iter()
            .find(|&&wanted| self.types().iter().any(|name| name == wanted))?;
        let (read, write) = pipe_with(PipeFlags::CLOEXEC).ok()?;
        offer.receive((*name).to_owned(), write.as_fd());
        self.connection.flush().ok()?;
        drop(write);
        drain(File::from(read), limit)
    }

    fn read(&self) -> Snapshot {
        // File copies carry no other content worth keeping.
        let files = self
            .receive(&[URI_LIST], MAX_FORMAT_BYTES)
            .map(|list| files(&list))
            .unwrap_or_default();
        if !files.is_empty() {
            return Snapshot {
                files,
                ..Snapshot::default()
            };
        }
        let text = self
            .receive(&TEXT_TYPES, MAX_TEXT_BYTES)
            .map(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .trim_end_matches('\0')
                    .to_owned()
            })
            .filter(|text| !text.is_empty());
        let has_text = text.is_some();
        let image = IMAGE_TYPES.iter().find_map(|&name| {
            let bytes = self.receive(&[name], MAX_IMAGE_BYTES)?;
            png(name, bytes).map(RawImage::Png)
        });
        let rich = |names: &[&str]| {
            has_text
                .then(|| self.receive(names, MAX_FORMAT_BYTES))
                .flatten()
        };
        Snapshot {
            html: rich(&["text/html"]),
            rtf: rich(&RTF_TYPES),
            text,
            image,
            ..Snapshot::default()
        }
    }

    fn capture(&mut self, copied_at: i64) {
        let privacy = self.config.read(|config| config.privacy.clone());
        let types = self.types();
        if privacy.private_mode || types.is_empty() || types.iter().any(|name| name == SELF_MARKER)
        {
            return;
        }
        if privacy.respect_exclusion_formats
            && types.iter().any(|name| name == PASSWORD_HINT)
            // Unreadable counts as secret.
            && self
                .receive(&[PASSWORD_HINT], MAX_FORMAT_BYTES)
                .is_none_or(|hint| hint.starts_with(b"secret"))
        {
            tracing::debug!("skipped content marked as private");
            return;
        }
        let snapshot = Snapshot {
            copied_at,
            ..self.read()
        };
        // Fails only during shutdown.
        let _ = self.snapshots.send(snapshot);
    }

    /// Waits for the clipboard to stop changing, then reads it.
    fn settle(&mut self) {
        if let Some(token) = self.settling.take() {
            self.handle.remove(token);
        }
        let copied_at = now_millis();
        self.settling = self
            .handle
            .insert_source(Timer::from_duration(SETTLE), move |_, (), state| {
                state.settling = None;
                state.capture(copied_at);
                TimeoutAction::Drop
            })
            .inspect_err(|error| tracing::warn!(%error, "could not schedule a clipboard read"))
            .ok();
    }

    fn source(&self, formats: &[(String, Vec<u8>)]) -> Owned {
        let source = self.manager.source(&self.qh);
        for (name, _) in formats {
            source.offer(name.clone());
        }
        Owned {
            source,
            formats: formats.to_vec(),
        }
    }

    fn run(&mut self, command: Command) {
        match command {
            Command::Write(formats, primary, reply) => {
                let owned = self.source(&formats);
                self.device.set_selection(&owned.source);
                if let Some(old) = self.owned.replace(owned) {
                    old.source.destroy();
                }
                if primary && self.manager.has_primary() {
                    let owned = self.source(&formats);
                    self.device.set_primary_selection(&owned.source);
                    if let Some(old) = self.primary.replace(owned) {
                        old.source.destroy();
                    }
                }
                let _ = self.connection.flush();
                let _ = reply.send(());
            }
            Command::Current(reply) => {
                // Asking itself would wait for an answer only this thread can give.
                let snapshot = match &self.owned {
                    Some(owned) => own_snapshot(&owned.formats),
                    None => self.read(),
                };
                let _ = reply.send(Some(snapshot));
            }
        }
    }

    fn forget(&mut self, offer: Offer) {
        self.offers.remove(&offer.id());
        offer.destroy();
    }
}

fn own_snapshot(formats: &[(String, Vec<u8>)]) -> Snapshot {
    let find = |wanted: &str| {
        formats
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, bytes)| bytes.clone())
    };
    Snapshot {
        files: find(URI_LIST).map(|list| files(&list)).unwrap_or_default(),
        text: find(TEXT_TYPES[0]).and_then(|bytes| String::from_utf8(bytes).ok()),
        image: find("image/png").map(RawImage::Png),
        html: find("text/html"),
        rtf: find(RTF_TYPES[0]),
        ..Snapshot::default()
    }
}

/// The picture as PNG, which is how the history reads pictures.
fn png(name: &str, bytes: Vec<u8>) -> Option<Vec<u8>> {
    if name == "image/png" {
        return Some(bytes);
    }
    let picture = image::load_from_memory(&bytes).ok()?;
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

impl Listener for State {
    fn changed(&mut self, change: Change) {
        match change {
            Change::Offer(offer) => {
                self.offers.insert(offer.id(), Vec::new());
            }
            Change::Type(id, name) => {
                if let Some(types) = self.offers.get_mut(&id) {
                    types.push(name);
                }
            }
            Change::Selection(offer) => {
                if let Some(old) = std::mem::replace(&mut self.selection, offer) {
                    self.forget(old);
                }
                if std::mem::replace(&mut self.started, true) {
                    self.settle();
                }
            }
            Change::Primary(offer) => {
                if let Some(offer) = offer {
                    self.forget(offer);
                }
            }
            Change::Finished => self.finished = true,
            Change::Send(source, name, pipe) => {
                let bytes = [&self.owned, &self.primary]
                    .into_iter()
                    .flatten()
                    .find(|owned| owned.source.id() == source)
                    .and_then(|owned| owned.formats.iter().find(|(offered, _)| *offered == name))
                    .map(|(_, bytes)| bytes.clone());
                if let Some(bytes) = bytes {
                    // The reader may be slow; it must not stall the watcher.
                    thread::spawn(move || File::from(pipe).write_all(&bytes));
                }
            }
            Change::Cancelled(source) => {
                for slot in [&mut self.owned, &mut self.primary] {
                    if let Some(owned) = slot.take_if(|owned| owned.source.id() == source) {
                        owned.source.destroy();
                    }
                }
            }
        }
    }
}

dispatch!(
    State,
    Ext,
    ext_data_control_device_v1::ExtDataControlDeviceV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::ExtDataControlSourceV1,
    ExtDataControlManagerV1
);
dispatch!(
    State,
    Wlr,
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
    ZwlrDataControlManagerV1
);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(State: ignore wl_seat::WlSeat);

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn file_lists_read_back() {
        let paths = vec![PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/ü")];
        let offered = formats(&Content::Files(paths.clone())).unwrap();
        assert_eq!(own_snapshot(&offered).files, paths);
        assert_eq!(files(b"# c\r\nfile:///a\r\n"), [Path::new("/a")]);
        // A list with a web address is text, not files.
        assert!(files(b"file:///a\nhttps://example.com\n").is_empty());
    }

    #[test]
    fn own_content_is_marked() {
        let offered = formats(&Content::Text {
            text: "hi".into(),
            html: Some(b"<b>hi</b>".to_vec()),
            rtf: None,
        })
        .unwrap();
        assert!(offered.iter().any(|(name, _)| name == SELF_MARKER));
        let read = own_snapshot(&offered);
        assert_eq!(read.text.as_deref(), Some("hi"));
        assert_eq!(read.html.as_deref(), Some(b"<b>hi</b>".as_slice()));
    }
}
