//! One mocli per login session. A second start can ask the running one to show
//! or toggle the popup (`mocli toggle`), which also serves desktops without the
//! global shortcuts portal.

use std::{
    env,
    fs::{self, File},
    io::{Read as _, Write as _},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::Mutex,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result};

static LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);

/// Held for the lifetime of the process. The lock goes with it, however the
/// process ends.
pub struct Instance {
    _lock: File,
}

fn runtime_file(name: &str) -> Result<PathBuf> {
    let directory = env::var_os("XDG_RUNTIME_DIR").context("$XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(directory).join(name))
}

/// What a command line asks of a running instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    Toggle,
}

impl Request {
    fn parse(text: &str) -> Option<Self> {
        match text.trim_start_matches('-') {
            "show" => Some(Self::Show),
            "toggle" => Some(Self::Toggle),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Toggle => "toggle",
        }
    }
}

/// Returns `None` if another instance runs, after passing on the request from
/// the command line.
pub fn acquire() -> Result<Option<Instance>> {
    let lock = File::create(runtime_file("mocli.lock")?)?;
    let socket = runtime_file("mocli.sock")?;
    if lock.try_lock().is_err() {
        if let Some(request) = env::args().nth(1).as_deref().and_then(Request::parse) {
            UnixStream::connect(socket)
                .and_then(|mut stream| stream.write_all(request.name().as_bytes()))
                .context("could not reach the running mocli")?;
        }
        return Ok(None);
    }
    // Left behind by an instance that did not end cleanly.
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(socket)?;
    if let Ok(mut slot) = LISTENER.lock() {
        *slot = Some(listener);
    }
    Ok(Some(Instance { _lock: lock }))
}

/// Answers later starts on a thread of its own.
pub fn serve(handle: impl Fn(Request) + Send + 'static) -> Result<()> {
    let Some(listener) = LISTENER.lock().ok().and_then(|mut slot| slot.take()) else {
        return Ok(());
    };
    thread::Builder::new()
        .name("instance-socket".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut text = String::new();
                let read = stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .and_then(|()| stream.take(16).read_to_string(&mut text));
                if read.is_ok()
                    && let Some(request) = Request::parse(&text)
                {
                    handle(request);
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Request;

    #[test]
    fn reads_requests_with_or_without_dashes() {
        assert_eq!(Request::parse("toggle"), Some(Request::Toggle));
        assert_eq!(Request::parse("--show"), Some(Request::Show));
        assert_eq!(Request::parse("quit"), None);
    }
}
