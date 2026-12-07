// kveld -- a night-light daemon for Wayland and X11
//
// SPDX-License-Identifier: MIT
// Copyright © Josep Bigorra <jjbigorra@gmail.com>

//! The daemon's command line.
//!
//! Kveld reads one configuration, applies it and stays resident so the schedule
//! can move through a fade.  The configuration comes from its own Scheme file
//! (`$XDG_CONFIG_HOME/kveld/settings.scm`, or `--config PATH`), evaluated in this
//! process by libguile: no shell has to start kveld with the right arguments.
//!
//! A flag given here wins over the file, so an invocation written for the
//! argument-only kveld of 0.1 keeps its behaviour, and a file that is saved while
//! the daemon runs is applied without a restart.  `--toggle` flips the running
//! daemon's filter over a per-user control socket and never touches the file.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;

use kveld::control::{self, Verb};
use kveld::settings::{self, Settings};
use kveld::{Config, MAX_TEMPERATURE, MIN_TEMPERATURE, Mode, parse_clock, runtime};

const HELP: &str = "\
kveld -- a night-light daemon for Wayland and X11

Usage: kveld [OPTIONS]

  --enabled                 Warm the screen according to the schedule
  --disabled                Leave the screen neutral (the default)
  --mode scheduled|always   Follow the clock or stay warm
  --temperature KELVIN      Warm colour, 1000..6500 (default 3400)
  --start HH:MM             Schedule start (default 19:00)
  --end HH:MM               Schedule end (default 07:00)
  --transition MINUTES      Fade length, 0..1440 (default 30)
  --config PATH             Read this Scheme settings file
                            (default: $XDG_CONFIG_HOME/kveld/settings.scm)
  --status                  Print the running daemon's state and exit
  --toggle                  Flip the running daemon's filter and exit
  --enable                  Turn the running daemon's filter on and exit
  --disable                 Turn the running daemon's filter off and exit
  --set-temperature KELVIN  Set the running daemon's colour temperature and exit
  --print-config            Print the normalised configuration and exit
  -h, --help                Show this help
  -V, --version             Show the version

The settings file is Scheme: `(use-modules (kveld config))` then
`(kveld! #:enabled? #t #:temperature 3400 ...)`.  A key the file leaves out keeps
kveld's own default, and a flag given on this command line wins over the file.
The file is watched: a save is applied to the running daemon, and a file that
raises is reported while the current filter stays.

`kveld --toggle` talks to the daemon that is already running, over
$XDG_RUNTIME_DIR/kveld/control.sock, and never rewrites the settings file.  With
no daemon running it says so and exits non-zero.
";

/// How long the config's directory must be quiet before a save is applied: an
/// editor writes a file in several steps, and reading it in the middle would
/// report a broken file that is not broken.
const RELOAD_DELAY: Duration = Duration::from_millis(250);

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("kveld: {message}");

            return ExitCode::from(2);
        }
    };

    match options.action {
        Action::Help => {
            print!("{HELP}");

            ExitCode::SUCCESS
        }
        Action::Version => {
            println!("kveld {}", env!("CARGO_PKG_VERSION"));

            ExitCode::SUCCESS
        }
        Action::PrintConfig => print_config(&options),
        Action::Status => ask_status(),
        Action::Toggle => ask_toggle(Verb::Toggle),
        Action::Enable => ask_toggle(Verb::Enable),
        Action::Disable => ask_toggle(Verb::Disable),
        Action::SetTemperature(kelvin) => ask_temperature(kelvin),
        Action::Run => daemon(options),
    }
}

/// `--print-config`: the policy this invocation describes, without a display
/// and without touching the daemon's socket.
fn print_config(options: &Options) -> ExitCode {
    let config = match options.load() {
        Ok(config) => config,
        Err(message) => {
            eprintln!("kveld: {message}");

            return ExitCode::FAILURE;
        }
    };

    println!(
        "enabled={} mode={} temperature={} start={:02}:{:02} end={:02}:{:02} transition={}",
        config.enabled,
        match config.mode {
            Mode::Scheduled => "scheduled",
            Mode::Always => "always",
        },
        config.temperature.clamp(MIN_TEMPERATURE, MAX_TEMPERATURE),
        config.start_minute / 60,
        config.start_minute % 60,
        config.end_minute / 60,
        config.end_minute % 60,
        config.transition_minutes,
    );

    ExitCode::SUCCESS
}

/// `--status`: ask the running daemon for its current policy and strength.
fn ask_status() -> ExitCode {
    match control::ask(Verb::Status) {
        Ok(answer) => {
            let status = answer.strip_prefix("ok ").unwrap_or(&answer);

            println!("{status}");

            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("kveld: {message}");

            ExitCode::FAILURE
        }
    }
}

/// `--toggle`, `--enable`, `--disable`: ask the running daemon to change state.
fn ask_toggle(verb: Verb) -> ExitCode {
    match control::ask(verb) {
        Ok(answer) => {
            let state = answer.strip_prefix("ok ").unwrap_or(&answer);

            println!("kveld: filter {state}");

            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("kveld: {message}");

            ExitCode::FAILURE
        }
    }
}

/// `--set-temperature`: ask the running daemon to change colour temperature.
fn ask_temperature(kelvin: i32) -> ExitCode {
    match control::ask(Verb::Temperature(kelvin)) {
        Ok(answer) => {
            let value = answer.strip_prefix("ok ").unwrap_or(&answer);

            println!("kveld: {value}");

            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("kveld: {message}");

            ExitCode::FAILURE
        }
    }
}

/// The resident daemon: apply the configuration, watch it, answer `--toggle`
/// and stay up until a signal arrives.
fn daemon(options: Options) -> ExitCode {
    let daemon = Rc::new(Daemon::new(options));
    let config = daemon.initial();

    daemon.use_config(config.clone());
    install_current(&daemon);

    runtime::start(config);

    daemon.watch();
    daemon.listen();

    let loop_ = glib::MainLoop::new(None, false);

    install_signals();

    let quitting = loop_.clone();

    glib::timeout_add_local(Duration::from_millis(200), move || {
        if STOP.load(Ordering::Relaxed) {
            quitting.quit();

            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });

    loop_.run();
    runtime::stop();

    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// The running daemon
// ---------------------------------------------------------------------------

struct Daemon {
    /// The settings file this daemon reads.
    config_path: PathBuf,
    /// The flags the command line gave, which win over the file.
    overrides: Overrides,
    /// The Guile runtime, created once on the main thread.  `None` when Guile
    /// could not start; the daemon then runs on the command line alone.
    settings: Option<Settings>,
    /// The policy currently applied.  A toggle changes this and nothing else.
    config: RefCell<Config>,
    /// The settings directory's watch, so a save is applied without a shell to
    /// tell the daemon.  Dropping the monitor stops the watch.
    watch: RefCell<Option<(gtk::gio::FileMonitor, glib::SignalHandlerId)>>,
    /// The pending re-read, so one save is one reload.
    reload: RefCell<Option<glib::SourceId>>,
    /// The control socket `--toggle` reaches this daemon on.
    control: RefCell<Option<control::Server>>,
}

impl Daemon {
    fn new(options: Options) -> Self {
        let settings = match Settings::open() {
            Ok(settings) => Some(settings),
            Err(message) => {
                eprintln!("kveld: {message}; only the command line configures this run");

                None
            }
        };

        Self {
            config_path: options.config,
            overrides: options.overrides,
            settings,
            config: RefCell::new(Config::default()),
            watch: RefCell::new(None),
            reload: RefCell::new(None),
            control: RefCell::new(None),
        }
    }

    /// The policy this run starts with: the file, then the flags.
    fn initial(&self) -> Config {
        match self.read() {
            Ok(Some(config)) => self.overrides.apply(config),
            Ok(None) => {
                eprintln!(
                    "kveld: no settings file at {}; the command line and kveld's defaults decide",
                    self.config_path.display()
                );

                self.overrides.apply(Config::default())
            }
            Err(message) => {
                eprintln!("kveld: {message}; the filter uses kveld's defaults for now");

                self.overrides.apply(Config::default())
            }
        }
    }

    /// The settings file's policy, or `Ok(None)` when there is no file.
    fn read(&self) -> Result<Option<Config>, String> {
        let Some(settings) = self.settings.as_ref() else {
            return Err("Guile could not be started, so no settings file can be read".to_owned());
        };

        if !self.config_path.is_file() {
            return Ok(None);
        }

        settings.read(&self.config_path).map(Some)
    }

    fn use_config(&self, config: Config) {
        *self.config.borrow_mut() = config;
    }

    /// Re-read the file and apply it.  A file that raises leaves the filter
    /// alone: a daemon that goes neutral because of a typo is a daemon that
    /// looks broken.
    fn reload(self: &Rc<Self>) {
        match self.read() {
            Ok(Some(config)) => {
                let config = self.overrides.apply(config);

                eprintln!("kveld: {} reloaded", self.config_path.display());

                self.use_config(config.clone());
                runtime::update(config);
            }
            Ok(None) => eprintln!(
                "kveld: {} is gone; the filter keeps what it has",
                self.config_path.display()
            ),
            Err(message) => eprintln!("kveld: {message}; the filter keeps what it has"),
        }
    }

    /// Watch the settings file's directory.
    ///
    /// The directory, not the file: a renderer saves by writing a temporary file
    /// and renaming it over the settings file, which leaves a monitor on the old
    /// file watching an inode nobody will write to again.
    fn watch(self: &Rc<Self>) {
        let Some(directory) = self.config_path.parent().map(PathBuf::from) else {
            return;
        };

        if !directory.is_dir() {
            eprintln!(
                "kveld: {} does not exist, so a settings file saved there needs a restart",
                directory.display()
            );

            return;
        }

        let monitor = match gtk::gio::File::for_path(&directory).monitor_directory(
            gtk::gio::FileMonitorFlags::WATCH_MOVES,
            None::<&gtk::gio::Cancellable>,
        ) {
            Ok(monitor) => monitor,
            Err(error) => {
                eprintln!(
                    "kveld: cannot watch {}: {error}; a saved settings file needs a restart",
                    directory.display()
                );

                return;
            }
        };

        let name = self.config_path.file_name().map(|name| name.to_os_string());
        let weak = Rc::downgrade(self);
        let handler = monitor.connect_changed(move |_, file, other, _| {
            // A save by rename arrives as one `Renamed` event whose source is
            // the temporary file and whose destination is the settings file, so
            // either name counts as the file this watch is about.
            let names_settings = |candidate: &gtk::gio::File| {
                candidate
                    .basename()
                    .is_some_and(|basename| basename.file_name() == name.as_deref())
            };

            if !names_settings(file) && !other.is_some_and(names_settings) {
                return;
            }

            if let Some(daemon) = weak.upgrade() {
                daemon.schedule_reload();
            }
        });

        *self.watch.borrow_mut() = Some((monitor, handler));
    }

    /// One save is several events: wait until the directory is quiet, then read
    /// the file once.
    fn schedule_reload(self: &Rc<Self>) {
        if self.reload.borrow().is_some() {
            return;
        }

        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(RELOAD_DELAY, move || {
            if let Some(daemon) = weak.upgrade() {
                *daemon.reload.borrow_mut() = None;
                daemon.reload();
            }
        });

        *self.reload.borrow_mut() = Some(source);
    }

    /// Open the control socket and answer every verb on the main loop, where the
    /// engine lives.
    fn listen(self: &Rc<Self>) {
        let context = glib::MainContext::default();
        let server = control::Server::bind(move |request| {
            context.invoke(move || {
                let Some(daemon) = current() else {
                    request.answer("error the daemon is going away");

                    return;
                };

                daemon.answer(request);
            });
        });

        match server {
            Ok(server) => {
                eprintln!("kveld: control socket at {}", server.path().display());

                *self.control.borrow_mut() = Some(server);
            }
            Err(message) => {
                eprintln!("kveld: {message}; this daemon runs without a control socket")
            }
        }
    }

    fn answer(&self, request: control::Request) {
        match request.verb() {
            Verb::Status => request.answer(format!("ok {}", self.status())),
            Verb::Toggle => request.answer(format!("ok {}", self.toggle())),
            Verb::Enable => request.answer(format!("ok {}", self.set_enabled(true))),
            Verb::Disable => request.answer(format!("ok {}", self.set_enabled(false))),
            Verb::Temperature(kelvin) => {
                request.answer(format!("ok temperature={}", self.set_temperature(kelvin)))
            }
            Verb::Mode(mode) => request.answer(format!("ok mode={}", self.set_mode(mode))),
        }
    }

    fn status(&self) -> String {
        let config = self.config.borrow().clone();
        let strength = runtime::current_strength(&config);
        let active = config.enabled && strength > 0.0;

        format!(
            "enabled={} mode={} temperature={} active={} strength={:.2} start={:02}:{:02} end={:02}:{:02} transition={}",
            config.enabled,
            match config.mode {
                Mode::Scheduled => "scheduled",
                Mode::Always => "always",
            },
            config.temperature.clamp(MIN_TEMPERATURE, MAX_TEMPERATURE),
            active,
            strength,
            config.start_minute / 60,
            config.start_minute % 60,
            config.end_minute / 60,
            config.end_minute % 60,
            config.transition_minutes,
        )
    }

    /// Flip the filter in place.  No file is read, and none is written: the
    /// settings file belongs to the user, not to a keybinding.
    fn toggle(&self) -> &'static str {
        let enabled = !self.config.borrow().enabled;

        self.set_enabled(enabled)
    }

    fn set_enabled(&self, enabled: bool) -> &'static str {
        let config = {
            let mut config = self.config.borrow_mut();

            config.enabled = enabled;

            config.clone()
        };
        let state = if config.enabled {
            "enabled"
        } else {
            "disabled"
        };

        eprintln!("kveld: control: the filter is {state}");

        self.use_config(config.clone());
        runtime::update(config);

        state
    }

    fn set_temperature(&self, kelvin: i32) -> i32 {
        let config = {
            let mut config = self.config.borrow_mut();

            config.temperature = kelvin;
            config.normalize();

            config.clone()
        };
        let normalized = config.temperature;

        eprintln!("kveld: control: temperature is {normalized} K");

        self.use_config(config.clone());
        runtime::update(config);

        normalized
    }

    fn set_mode(&self, mode: Mode) -> &'static str {
        let config = {
            let mut config = self.config.borrow_mut();

            config.mode = mode;

            config.clone()
        };
        let name = match config.mode {
            Mode::Scheduled => "scheduled",
            Mode::Always => "always",
        };

        eprintln!("kveld: control: mode is {name}");

        self.use_config(config.clone());
        runtime::update(config);

        name
    }
}

thread_local! {
    /// The daemon the control socket's answer runs against.  The accept thread
    /// cannot hold an `Rc`, so it marshals onto the main loop and looks the
    /// daemon up here.
    static CURRENT: RefCell<Option<Weak<Daemon>>> = const { RefCell::new(None) };
}

fn install_current(daemon: &Rc<Daemon>) {
    CURRENT.with(|current| *current.borrow_mut() = Some(Rc::downgrade(daemon)));
}

fn current() -> Option<Rc<Daemon>> {
    CURRENT.with(|current| current.borrow().as_ref().and_then(Weak::upgrade))
}

// ---------------------------------------------------------------------------
// The command line
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Run,
    PrintConfig,
    Status,
    Toggle,
    Enable,
    Disable,
    SetTemperature(i32),
    Help,
    Version,
}

/// What the command line asks for, kept apart from the file's policy so the
/// flags can be re-applied to every reload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Overrides {
    enabled: Option<bool>,
    mode: Option<Mode>,
    temperature: Option<i32>,
    start_minute: Option<i32>,
    end_minute: Option<i32>,
    transition_minutes: Option<i32>,
}

impl Overrides {
    /// The file's policy with every flag that was given written over it.
    fn apply(self, config: Config) -> Config {
        let mut config = config;

        if let Some(enabled) = self.enabled {
            config.enabled = enabled;
        }

        if let Some(mode) = self.mode {
            config.mode = mode;
        }

        if let Some(temperature) = self.temperature {
            config.temperature = temperature;
        }

        if let Some(minute) = self.start_minute {
            config.start_minute = minute;
        }

        if let Some(minute) = self.end_minute {
            config.end_minute = minute;
        }

        if let Some(minutes) = self.transition_minutes {
            config.transition_minutes = minutes;
        }

        config.normalize();

        config
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    config: PathBuf,
    overrides: Overrides,
    action: Action,
}

impl Options {
    fn parse<I: Iterator<Item = String>>(arguments: I) -> Result<Self, String> {
        let mut options = Self {
            config: settings::default_config_path(),
            overrides: Overrides::default(),
            action: Action::Run,
        };
        let mut arguments = arguments;

        while let Some(argument) = arguments.next() {
            let (name, inline) = split(&argument);

            match name.as_str() {
                "--enabled" => options.overrides.enabled = Some(true),
                "--disabled" => options.overrides.enabled = Some(false),
                "--mode" => {
                    options.overrides.mode = Some(mode(&value(&name, inline, &mut arguments)?)?);
                }
                "--temperature" => {
                    options.overrides.temperature = Some(number(
                        &value(&name, inline, &mut arguments)?,
                        "--temperature",
                    )?);
                }
                "--start" => {
                    options.overrides.start_minute =
                        Some(clock(&value(&name, inline, &mut arguments)?, "--start")?);
                }
                "--end" => {
                    options.overrides.end_minute =
                        Some(clock(&value(&name, inline, &mut arguments)?, "--end")?);
                }
                "--transition" => {
                    options.overrides.transition_minutes = Some(number(
                        &value(&name, inline, &mut arguments)?,
                        "--transition",
                    )?);
                }
                "--config" => {
                    options.config = PathBuf::from(value(&name, inline, &mut arguments)?);
                }
                "--print-config" => options.action = Action::PrintConfig,
                "--status" => options.action = Action::Status,
                "--toggle" => options.action = Action::Toggle,
                "--enable" => options.action = Action::Enable,
                "--disable" => options.action = Action::Disable,
                "--set-temperature" => {
                    let kelvin =
                        number(&value(&name, inline, &mut arguments)?, "--set-temperature")?;
                    options.action = Action::SetTemperature(kelvin);
                }
                "-h" | "--help" => options.action = Action::Help,
                "-V" | "--version" => options.action = Action::Version,
                other => return Err(format!("unknown option '{other}'; try --help")),
            }
        }

        Ok(options)
    }

    /// The policy this invocation describes: the settings file first, then the
    /// flags.  A missing file is not an error; a file that raises is.
    fn load(&self) -> Result<Config, String> {
        if !self.config.is_file() {
            eprintln!(
                "kveld: no settings file at {}; the command line and kveld's defaults decide",
                self.config.display()
            );

            return Ok(self.overrides.apply(Config::default()));
        }

        let settings = Settings::open()?;
        let config = settings.read(&self.config)?;

        Ok(self.overrides.apply(config))
    }
}

/// `--flag=value` is one argument; `--flag value` is two.
fn split(argument: &str) -> (String, Option<String>) {
    match argument.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name.to_owned(), Some(value.to_owned())),
        _ => (argument.to_owned(), None),
    }
}

fn value(
    name: &str,
    inline: Option<String>,
    arguments: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    match inline {
        Some(value) if !value.is_empty() => Ok(value),
        _ => arguments
            .next()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("'{name}' needs a value")),
    }
}

fn mode(text: &str) -> Result<Mode, String> {
    match text {
        "scheduled" | "schedule" => Ok(Mode::Scheduled),
        "always" => Ok(Mode::Always),
        _ => Err("--mode needs scheduled or always".to_owned()),
    }
}

fn number(text: &str, option: &str) -> Result<i32, String> {
    text.parse().map_err(|_| format!("{option} needs a number"))
}

fn clock(text: &str, option: &str) -> Result<i32, String> {
    parse_clock(text).ok_or_else(|| format!("{option} needs a time such as 19:30"))
}

// ---------------------------------------------------------------------------
// Termination
// ---------------------------------------------------------------------------

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_signal: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Install SIGINT and SIGTERM, which only set a flag the main loop polls: a
/// clean quit is what hands the gamma tables back.
fn install_signals() {
    // SAFETY: the handler only stores to a static atomic, which is
    // async-signal-safe.  SIGINT and SIGTERM are installed for the process's
    // lifetime, and the timeout in `daemon` turns the flag into a GLib quit so
    // the display backends restore their gamma tables.
    unsafe {
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Options, String> {
        Options::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn no_arguments_runs_the_daemon_with_the_default_file() {
        let options = parse(&[]).expect("the defaults parse");

        assert_eq!(options.action, Action::Run);
        assert_eq!(options.config, settings::default_config_path());
        assert_eq!(options.overrides, Overrides::default());
    }

    #[test]
    fn every_flag_is_parsed() {
        let options = parse(&[
            "--enabled",
            "--mode",
            "always",
            "--temperature",
            "2700",
            "--start",
            "18:30",
            "--end",
            "06:15",
            "--transition",
            "45",
            "--config",
            "/tmp/kveld.scm",
        ])
        .expect("the flags parse");

        assert_eq!(
            options.overrides,
            Overrides {
                enabled: Some(true),
                mode: Some(Mode::Always),
                temperature: Some(2_700),
                start_minute: Some(18 * 60 + 30),
                end_minute: Some(6 * 60 + 15),
                transition_minutes: Some(45),
            }
        );
        assert_eq!(options.config, PathBuf::from("/tmp/kveld.scm"));
    }

    #[test]
    fn flags_also_accept_their_value_after_an_equals_sign() {
        let options = parse(&["--temperature=2700", "--config=/tmp/x.scm", "--disabled"])
            .expect("the inline flags parse");

        assert_eq!(options.overrides.temperature, Some(2_700));
        assert_eq!(options.overrides.enabled, Some(false));
        assert_eq!(options.config, PathBuf::from("/tmp/x.scm"));
    }

    #[test]
    fn the_two_verbs_are_actions() {
        assert_eq!(parse(&["--status"]).unwrap().action, Action::Status);
        assert_eq!(parse(&["--toggle"]).unwrap().action, Action::Toggle);
        assert_eq!(parse(&["--enable"]).unwrap().action, Action::Enable);
        assert_eq!(parse(&["--disable"]).unwrap().action, Action::Disable);
        assert_eq!(
            parse(&["--set-temperature", "2900"]).unwrap().action,
            Action::SetTemperature(2900)
        );
        assert_eq!(
            parse(&["--print-config"]).unwrap().action,
            Action::PrintConfig
        );
    }

    #[test]
    fn a_flag_without_a_value_is_an_error() {
        assert!(parse(&["--mode"]).is_err());
        assert!(parse(&["--mode", "sometimes"]).is_err());
        assert!(parse(&["--temperature", "warm"]).is_err());
        assert!(parse(&["--start", "19"]).is_err());
        assert!(parse(&["--nonsense"]).is_err());
    }

    #[test]
    fn a_flag_wins_over_the_file() {
        let file = Config {
            configured: true,
            enabled: true,
            mode: Mode::Always,
            temperature: 2_000,
            start_minute: 20 * 60,
            end_minute: 5 * 60,
            transition_minutes: 10,
        };
        let overrides = Overrides {
            temperature: Some(3_000),
            ..Overrides::default()
        };
        let config = overrides.apply(file);

        // The file's own keys survive, and the flag replaces the one it names.
        assert!(config.enabled);
        assert_eq!(config.mode, Mode::Always);
        assert_eq!(config.temperature, 3_000);
        assert_eq!(config.start_minute, 20 * 60);
        assert_eq!(config.transition_minutes, 10);
    }
}
