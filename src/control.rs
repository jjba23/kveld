// kveld -- a night-light daemon for Wayland and X11
//
// SPDX-License-Identifier: MIT
// Copyright © Josep Bigorra <jjbigorra@gmail.com>

//! The control socket a running daemon answers on.
//!
//! `kveld --toggle`, `--status`, `--enable`, `--disable`, and
//! `--set-temperature` are the verbs a shell or bar calls, and they never
//! rewrite the user's Scheme file.  The daemon therefore listens on a small Unix
//! domain socket in the session's runtime directory
//! (`$XDG_RUNTIME_DIR/kveld/control.sock`) and speaks one line each way:
//!
//! ```text
//! -> status
//! <- ok enabled=true mode=scheduled temperature=3400 ...
//! -> toggle
//! <- ok enabled
//! <- ok disabled
//! -> temperature 2700
//! <- ok temperature=2700
//! <- error <reason>
//! ```
//!
//! The socket lives in a `0700` directory, is mode `0600`, and the peer uid of
//! every connection is checked with `SO_PEERCRED`, so another user on the same
//! machine cannot turn the screen warm.  The listener is a blocking accept loop
//! on a thread of its own; the work happens on the GLib main loop, because that
//! is where the engine lives.  Nothing about the daemon's configuration is
//! written back: a toggle is runtime state and a save of the settings file
//! replaces it.

use std::io::{BufRead, BufReader, ErrorKind, Write};

use crate::Mode;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

/// How long a client waits for the daemon's answer before giving up.  A toggle
/// is one line of work; a daemon that needs longer is a daemon that is gone.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a connection may stay silent before it is closed.  A shell that
/// connects and says nothing must not hold the accept loop.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

/// The verbs this daemon answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Report the daemon's current runtime policy and strength.
    Status,
    /// Flip the filter, leaving the settings file alone.
    Toggle,
    /// Turn the filter on, leaving the settings file alone.
    Enable,
    /// Turn the filter off, leaving the settings file alone.
    Disable,
    /// Set the warm colour temperature in Kelvin, leaving the settings file alone.
    Temperature(i32),
    /// Switch between scheduled and always-on modes, leaving the settings file alone.
    Mode(Mode),
}

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Verb::Status => "status",
            Verb::Toggle => "toggle",
            Verb::Enable => "enable",
            Verb::Disable => "disable",
            Verb::Temperature(_) => "temperature",
            Verb::Mode(_) => "mode",
        }
    }

    pub fn wire(self) -> String {
        match self {
            Verb::Status => "status".to_owned(),
            Verb::Toggle => "toggle".to_owned(),
            Verb::Enable => "enable".to_owned(),
            Verb::Disable => "disable".to_owned(),
            Verb::Temperature(kelvin) => format!("temperature {kelvin}"),
            Verb::Mode(Mode::Scheduled) => "mode scheduled".to_owned(),
            Verb::Mode(Mode::Always) => "mode always".to_owned(),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let trimmed = line.trim();

        match trimmed {
            "status" => Some(Verb::Status),
            "toggle" => Some(Verb::Toggle),
            "enable" => Some(Verb::Enable),
            "disable" => Some(Verb::Disable),
            _ => {
                if let Some(value) = trimmed.strip_prefix("temperature ") {
                    let value = value.trim();

                    if value.is_empty() || value.split_whitespace().count() != 1 {
                        return None;
                    }

                    return value.parse::<i32>().ok().map(Verb::Temperature);
                }

                if let Some(value) = trimmed.strip_prefix("mode ") {
                    return match value.trim() {
                        "scheduled" | "schedule" => Some(Verb::Mode(Mode::Scheduled)),
                        "always" => Some(Verb::Mode(Mode::Always)),
                        _ => None,
                    };
                }

                None
            }
        }
    }
}

/// One request, waiting for the main loop to answer it.
///
/// The answer goes back through a channel because the connection lives on the
/// accept thread and the engine lives on the main loop.  A request that is
/// dropped without an answer closes the client's connection instead of leaving
/// it waiting.
pub struct Request {
    verb: Verb,
    reply: Sender<String>,
}

impl Request {
    pub fn verb(&self) -> Verb {
        self.verb
    }

    /// Tell the client what happened, in one line.
    pub fn answer(self, text: impl Into<String>) {
        let _ = self.reply.send(text.into());
    }
}

/// The listening socket, held by the daemon for as long as it runs.
pub struct Server {
    path: PathBuf,
}

impl Server {
    /// Listen for [`Verb`]s and hand every one of them to `handler`.
    ///
    /// `handler` runs on the accept thread, so it must be `Send`; the daemon's
    /// own callback marshals the request onto the main loop and answers it
    /// there.
    pub fn bind<F>(handler: F) -> Result<Self, String>
    where
        F: Fn(Request) + Send + 'static,
    {
        let path = socket_path();

        if let Some(directory) = path.parent() {
            make_directory(directory)?;
        }

        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            // A socket file with a daemon behind it is not this daemon's to
            // take; one left behind by a killed daemon is.
            Err(error) if error.kind() == ErrorKind::AddrInUse => {
                if UnixStream::connect(&path).is_ok() {
                    return Err(format!(
                        "another kveld is already answering on {}",
                        path.display()
                    ));
                }

                std::fs::remove_file(&path).map_err(|error| {
                    format!(
                        "could not clear the stale socket {}: {error}",
                        path.display()
                    )
                })?;

                UnixListener::bind(&path)
                    .map_err(|error| format!("could not listen on {}: {error}", path.display()))?
            }
            Err(error) => {
                return Err(format!("could not listen on {}: {error}", path.display()));
            }
        };

        // The directory already belongs to this user; the socket is opened no
        // wider than the session needs, so a second user cannot ask for a
        // toggle even if the directory somehow allows it.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("could not restrict {}: {error}", path.display()))?;

        std::thread::spawn(move || serve(&listener, &handler));

        Ok(Self { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The socket is this process's own; a stale file would make the next
        // daemon's bind look like a collision.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// `$XDG_RUNTIME_DIR/kveld/control.sock`, or a per-user directory under `TMPDIR`
/// when the session has no runtime directory.
pub fn socket_path() -> PathBuf {
    runtime_directory().join("control.sock")
}

/// The directory this user's daemon keeps its socket in.
pub fn runtime_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("XDG_RUNTIME_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(directory).join("kveld");
    }

    let temporary = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    // SAFETY: `geteuid` takes no arguments and cannot fail.
    let uid = unsafe { libc::geteuid() };

    temporary.join(format!("kveld-{uid}"))
}

/// Ask the running daemon to do one thing and answer what it said.
///
/// A daemon that is not there is not an error to hide: the caller reports it
/// and exits non-zero, because a keybinding that silently did nothing is worse
/// than one that says so.
pub fn ask(verb: Verb) -> Result<String, String> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path).map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => format!(
            "no kveld is running (no control socket at {}), so there is nothing to {}",
            path.display(),
            verb.name()
        ),
        _ => format!("could not reach the daemon at {}: {error}", path.display()),
    })?;

    stream
        .set_read_timeout(Some(REPLY_TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(REPLY_TIMEOUT)))
        .map_err(|error| format!("could not prepare the control socket: {error}"))?;

    writeln!(stream, "{}", verb.wire())
        .map_err(|error| format!("could not send '{}': {error}", verb.name()))?;

    let mut answer = String::new();

    BufReader::new(stream)
        .read_line(&mut answer)
        .map_err(|error| format!("the daemon did not answer: {error}"))?;

    let answer = answer.trim().to_owned();

    if let Some(reason) = answer.strip_prefix("error ") {
        Err(reason.to_owned())
    } else if answer.is_empty() {
        Err("the daemon closed the connection without an answer".to_owned())
    } else {
        Ok(answer)
    }
}

fn serve<F>(listener: &UnixListener, handler: &F)
where
    F: Fn(Request),
{
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            continue;
        };

        // One bad connection is one lost verb, not a dead socket.
        let _ = handle(stream, handler);
    }
}

fn handle<F>(mut stream: UnixStream, handler: &F) -> std::io::Result<()>
where
    F: Fn(Request),
{
    if peer_uid(&stream) != Some(euid()) {
        return writeln!(stream, "error this socket belongs to another user");
    }

    stream.set_read_timeout(Some(REQUEST_TIMEOUT))?;
    stream.set_write_timeout(Some(REPLY_TIMEOUT))?;

    let mut line = String::new();

    BufReader::new(stream.try_clone()?).read_line(&mut line)?;

    let Some(verb) = Verb::parse(&line) else {
        return writeln!(stream, "error unknown request '{}'", line.trim());
    };

    let (reply, answer) = mpsc::channel();
    let request = Request { verb, reply };

    // The handler hands the request to the main loop and returns; the answer
    // arrives here when the engine has moved.
    handler(request);

    let text = answer
        .recv_timeout(REPLY_TIMEOUT)
        .unwrap_or_else(|_| "error the daemon did not answer in time".to_owned());

    writeln!(stream, "{text}")
}

/// The user id this process runs as.
fn euid() -> u32 {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

/// The uid on the other end of a connection, from `SO_PEERCRED`.
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut credentials = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;

    // SAFETY: `credentials` and `length` are live, initialized, and exactly the
    // sizes the kernel writes; `getsockopt` reads nothing else.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };

    (result == 0).then_some(credentials.uid)
}

fn make_directory(directory: &Path) -> Result<(), String> {
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
        .map_err(|error| format!("could not restrict {}: {error}", directory.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_lives_in_the_runtime_directory() {
        let path = socket_path();

        assert!(path.is_absolute(), "{} is relative", path.display());
        assert!(path.ends_with("control.sock"));
    }

    #[test]
    fn the_verbs_round_trip_through_their_own_names() {
        assert_eq!(Verb::parse("status"), Some(Verb::Status));
        assert_eq!(Verb::parse("toggle"), Some(Verb::Toggle));
        assert_eq!(Verb::parse(" toggle\n"), Some(Verb::Toggle));
        assert_eq!(Verb::parse("enable"), Some(Verb::Enable));
        assert_eq!(Verb::parse("disable"), Some(Verb::Disable));
        assert_eq!(
            Verb::parse("temperature 3400\n"),
            Some(Verb::Temperature(3400))
        );
        assert_eq!(Verb::parse("mode always"), Some(Verb::Mode(Mode::Always)));
        assert_eq!(
            Verb::parse("mode scheduled"),
            Some(Verb::Mode(Mode::Scheduled))
        );
        assert_eq!(Verb::parse("mode sometimes"), None);
        assert_eq!(Verb::parse("toggle please"), None);
        assert_eq!(Verb::parse("temperature"), None);
        assert_eq!(Verb::parse("temperature warm"), None);
        assert_eq!(Verb::parse("temperature 3400 extra"), None);
        assert_eq!(Verb::Toggle.name(), "toggle");
        assert_eq!(Verb::Temperature(2700).wire(), "temperature 2700");
        assert_eq!(Verb::Mode(Mode::Always).wire(), "mode always");
    }
}
