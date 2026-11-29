// kveld -- a night-light daemon for Wayland and X11
//
// SPDX-License-Identifier: MIT
// Copyright © Josep Bigorra <jjbigorra@gmail.com>

//! The daemon's own Scheme configuration, read without a shell and without a
//! display: the entry point, every key the language exposes, and the errors a
//! broken file produces.

use std::path::{Path, PathBuf};

use kveld::settings::Settings;
use kveld::{Config, Mode, settings};

fn write(directory: &Path, body: &str) -> PathBuf {
    let path = directory.join("settings.scm");

    std::fs::write(&path, body).expect("write the settings file");

    path
}

fn main() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let guile = Settings::open().expect("Guile starts");

    // A complete configuration: every key the language exposes.
    let config = write(
        directory.path(),
        r#"
(use-modules (kveld config))
(kveld!
 #:enabled? #t
 #:mode 'always
 #:temperature 2700
 #:start "18:45"
 #:end "06:15"
 #:transition 45)
"#,
    );
    let read = guile.read(&config).expect("the configuration is read");

    assert!(read.configured);
    assert!(read.enabled);
    assert_eq!(read.mode, Mode::Always);
    assert_eq!(read.temperature, 2_700);
    assert_eq!(read.start_minute, 18 * 60 + 45);
    assert_eq!(read.end_minute, 6 * 60 + 15);
    assert_eq!(read.transition_minutes, 45);

    // A file that says nothing keeps kveld's own defaults, so an empty settings
    // file is a neutral, scheduled filter -- and it does not inherit the file
    // that was read before it (the language keeps the last answer in a
    // variable, and a daemon reads its file again on every save).
    let silent = write(directory.path(), "(use-modules (kveld config))\n");
    let read = guile.read(&silent).expect("an empty file is read");

    assert!(!read.enabled);
    assert_eq!(read.mode, Mode::Scheduled);
    assert_eq!(read.temperature, 3_400);
    assert_eq!(read.start_minute, 19 * 60);
    assert_eq!(read.end_minute, 7 * 60);
    assert_eq!(read.transition_minutes, 30);

    // `#f` means unset, and a key this version does not know is ignored rather
    // than fatal.
    let partial = write(
        directory.path(),
        r#"
(use-modules (kveld config))
(kveld! #:enabled? #t
       #:temperature #f
       #:start "20:00"
       #:a-key-from-a-newer-kveld 1)
"#,
    );
    let read = guile.read(&partial).expect("an unfinished file is read");

    assert!(read.enabled);
    assert_eq!(read.temperature, Config::default().temperature);
    assert_eq!(read.start_minute, 20 * 60);
    assert_eq!(read.end_minute, Config::default().end_minute);

    // A time of day may also be written as minutes since midnight.
    let minutes = write(
        directory.path(),
        "(use-modules (kveld config)) (kveld! #:start 1140 #:end 420)",
    );
    let read = guile.read(&minutes).expect("minutes are read");

    assert_eq!(read.start_minute, 19 * 60);
    assert_eq!(read.end_minute, 7 * 60);

    // Out-of-range numbers are normalized by the policy, not rejected.
    let extreme = write(
        directory.path(),
        "(use-modules (kveld config)) (kveld! #:temperature 99000 #:transition -5)",
    );
    let read = guile.read(&extreme).expect("an extreme file is read");

    assert_eq!(read.temperature, kveld::MAX_TEMPERATURE);
    assert_eq!(read.transition_minutes, 0);

    // A file that raises is an error, not a panic.
    let broken = write(
        directory.path(),
        "(use-modules (kveld config)) (kveld! #:temperature (",
    );

    assert!(guile.read(&broken).is_err());

    // So is a file that imports a module that is not there.
    let unknown = write(directory.path(), "(use-modules (kveld nonsense))");

    assert!(guile.read(&unknown).is_err());

    // A missing file is an error the caller can report; the daemon decides to
    // use its own defaults instead.
    assert!(guile.read(&directory.path().join("absent.scm")).is_err());

    // The default path is the one the help text names, and no Scheme is ever
    // loaded from the working directory.
    assert!(settings::default_config_path().ends_with("kveld/settings.scm"));

    let paths = settings::scheme_paths();

    for path in &paths {
        assert!(path.is_absolute(), "{} is relative", path.display());
    }

    // Somewhere on that path is the language this test just used: a checkout in
    // a debug build, an installed prefix otherwise.
    assert!(
        paths
            .iter()
            .any(|path| path.join("kveld/config.scm").is_file()),
        "no (kveld config) on {paths:?}"
    );

    // And the working directory is not one of them, even when this binary is
    // run from a directory that holds a `kveld` module.
    let cwd = std::env::current_dir().expect("a working directory");

    assert!(!paths.iter().any(|path| path == &cwd));

    println!("kveld config: ok");
}
