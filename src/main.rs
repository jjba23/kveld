// dusk -- a night-light daemon for Wayland and X11
//
// SPDX-License-Identifier: MIT
// Copyright © Josep Bigorra <jjbigorra@gmail.com>

//! The daemon's command line.
//!
//! Dusk reads one configuration, applies it and stays resident so the schedule
//! can move through a fade.  A host that changes the setting starts a new dusk;
//! there is no shared state, socket or library boundary between them.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk::glib;
use gtk4 as gtk;

use dusk::{Config, MAX_TEMPERATURE, MIN_TEMPERATURE, Mode, parse_clock, runtime};

const HELP: &str = "\
dusk -- a night-light daemon for Wayland and X11

Usage: dusk [OPTIONS]

  --enabled                 Warm the screen according to the schedule
  --disabled                Leave the screen neutral (the default)
  --mode scheduled|always   Follow the clock or stay warm
  --temperature KELVIN      Warm colour, 1000..6500 (default 3400)
  --start HH:MM             Schedule start (default 19:00)
  --end HH:MM               Schedule end (default 07:00)
  --transition MINUTES      Fade length, 0..1440 (default 30)
  --print-config            Print the normalised configuration and exit
  -h, --help                Show this help
  -V, --version             Show the version
";

fn main() -> ExitCode {
    let mut config = Config::default();

    if let Err(message) = parse_args(&mut config) {
        eprintln!("dusk: {message}");

        return ExitCode::from(2);
    }

    config.normalize();

    let loop_ = glib::MainLoop::new(None, false);

    runtime::start(config);

    // SAFETY: the handler only stores to a static atomic, which is
    // async-signal-safe.  SIGINT and SIGTERM are installed for the process's
    // lifetime, and the timeout below turns the flag into a clean GLib quit so
    // the display backends restore their gamma tables.
    unsafe {
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
    }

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

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_signal: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn parse_args(config: &mut Config) -> Result<(), String> {
    let mut args = std::env::args().skip(1);

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--enabled" => config.enabled = true,
            "--disabled" => config.enabled = false,
            "--mode" => {
                config.mode = match args.next().as_deref() {
                    Some("scheduled" | "schedule") => Mode::Scheduled,
                    Some("always") => Mode::Always,
                    _ => return Err("--mode needs scheduled or always".to_owned()),
                };
            }
            "--temperature" => {
                config.temperature = number(args.next(), "--temperature")?;
            }
            "--start" => {
                config.start_minute = clock(args.next(), "--start")?;
            }
            "--end" => {
                config.end_minute = clock(args.next(), "--end")?;
            }
            "--transition" => {
                config.transition_minutes = number(args.next(), "--transition")?;
            }
            "--print-config" => {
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

                std::process::exit(0);
            }
            "-h" | "--help" => {
                print!("{HELP}");

                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("dusk {}", env!("CARGO_PKG_VERSION"));

                std::process::exit(0);
            }
            other => return Err(format!("unknown option '{other}'; try --help")),
        }
    }

    Ok(())
}

fn number(value: Option<String>, option: &str) -> Result<i32, String> {
    value
        .ok_or_else(|| format!("{option} needs a number"))?
        .parse()
        .map_err(|_| format!("{option} needs a number"))
}

fn clock(value: Option<String>, option: &str) -> Result<i32, String> {
    value
        .as_deref()
        .and_then(parse_clock)
        .ok_or_else(|| format!("{option} needs a time such as 19:30"))
}
