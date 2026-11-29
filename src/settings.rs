// kveld -- a night-light daemon for Wayland and X11
//
// SPDX-License-Identifier: MIT
// Copyright © Josep Bigorra <jjbigorra@gmail.com>

//! The daemon's own settings: a Scheme file read by this program.
//!
//! Kveld is configured by a Scheme program, not by another process.  This module
//! is that path, and it needs no other program: libguile evaluates
//! `$XDG_CONFIG_HOME/kveld/settings.scm` (or `--config PATH`), `(kveld config)`
//! builds the alist, and [`Config::from_alist`] turns it into the policy's own
//! types.
//!
//! A missing settings file is not an error: the command line and the daemon's
//! defaults decide.  A file that raises is reported and the caller keeps what it
//! has, exactly as a bad command line is rejected.

use std::path::{Path, PathBuf};

use crate::guile::{Guile, GuileError};
use crate::{Config, Mode, parse_clock};

/// A Scheme value crossing the settings boundary.
///
/// The daemon needs Guile, but the *decoding* does not: this small vocabulary is
/// what the reader produces, so [`Config::from_alist`] stays testable without a
/// runtime or a display.
#[derive(Debug, Clone, PartialEq)]
pub enum SchemeValue {
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(String),
    Symbol(String),
    List(Vec<SchemeValue>),
    Alist(Vec<(String, SchemeValue)>),
    Other,
}

/// The settings file a daemon reads when no path is given.
pub fn default_config_path() -> PathBuf {
    config_directory().join("kveld/settings.scm")
}

/// `$XDG_CONFIG_HOME`, or `~/.config` when it is unset.
pub fn config_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(directory);
    }

    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home).join(".config");
    }

    PathBuf::from(".")
}

/// The directories `(kveld config)` may live in, most specific first.
///
/// Only paths the user or the installer chose: a packaged daemon must not load
/// whatever Scheme happens to sit beside the caller -- in particular never the
/// working directory.
pub fn scheme_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(directory) = std::env::var_os("KVELD_SCHEME_DIR").filter(|value| !value.is_empty())
    {
        candidates.push(PathBuf::from(directory));
    }

    if let Ok(executable) = std::env::current_exe()
        && let Some(bin) = executable.parent()
        && let Some(prefix) = bin.parent()
    {
        candidates.push(prefix.join("share/guile/site/3.0"));
    }

    // A development build finds the checkout's own Scheme, which is where the
    // language is written; a packaged build never has this path.
    #[cfg(debug_assertions)]
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scheme"));

    candidates.push(PathBuf::from("/usr/share/guile/site/3.0"));

    let mut paths = Vec::new();

    for candidate in candidates {
        let directory = std::fs::canonicalize(&candidate).unwrap_or(candidate);

        if directory.is_dir() && !paths.contains(&directory) {
            paths.push(directory);
        }
    }

    paths
}

/// A Guile runtime with the daemon's configuration language on its load path.
pub struct Settings {
    guile: Guile,
}

impl Settings {
    /// Start Guile and put [`scheme_paths`] first on `%load-path`.
    ///
    /// Guile is global and thread-affine, so a second call in one process is an
    /// error: the caller creates one handle and keeps it for the daemon's life,
    /// because a reload evaluates the file again on the same runtime.
    pub fn open() -> Result<Self, String> {
        let guile = Guile::init(&scheme_paths()).map_err(|error| describe("start", error))?;

        Ok(Self { guile })
    }

    /// Read `config` and return the policy it describes.
    pub fn read(&self, config: &Path) -> Result<Config, String> {
        if !config.is_file() {
            return Err(format!("no settings file at {}", config.display()));
        }

        // The language keeps the last file's answer in a variable, so every read
        // starts from kveld's own defaults: a file that stops calling `(kveld!)`,
        // or one that raises halfway through, must not inherit what the previous
        // file said.
        self.guile
            .eval("(use-modules (kveld config)) (kveld!)")
            .map_err(|error| describe("start the settings language", error))?;

        self.guile
            .load(config)
            .map_err(|error| describe(&format!("read {}", config.display()), error))?;

        let values = self
            .guile
            .settings()
            .map_err(|error| describe("read the settings", error))?;

        Ok(Config::from_alist(&values))
    }
}

impl Config {
    /// The policy an alist from `(kveld config)` describes.
    ///
    /// Every key is optional: a key that is absent, `#f` or of a type this
    /// reader does not use keeps [`Config::default`]'s value, which is the value
    /// the command line defaults to as well.  An unknown key is ignored, so a
    /// settings file written for a newer kveld still configures this one.
    pub fn from_alist(alist: &[(String, SchemeValue)]) -> Self {
        let mut config = Self::default();

        if alist.is_empty() {
            return config;
        }

        config.configured = true;
        config.enabled = boolean(alist, "enabled?").unwrap_or(config.enabled);
        config.mode = text(alist, "mode")
            .and_then(|mode| parse_mode(&mode))
            .unwrap_or(config.mode);
        config.temperature = integer(alist, "temperature")
            .map(|temperature| temperature.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(config.temperature);
        config.start_minute = minute(alist, "start").unwrap_or(config.start_minute);
        config.end_minute = minute(alist, "end").unwrap_or(config.end_minute);
        config.transition_minutes = integer(alist, "transition")
            .map(|minutes| minutes.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
            .unwrap_or(config.transition_minutes);
        config.normalize();

        config
    }
}

/// `'scheduled` and `'always`, spelled as a symbol or as a string.
fn parse_mode(text: &str) -> Option<Mode> {
    match text {
        "scheduled" | "schedule" => Some(Mode::Scheduled),
        "always" => Some(Mode::Always),
        _ => None,
    }
}

fn value_at<'a>(alist: &'a [(String, SchemeValue)], key: &str) -> Option<&'a SchemeValue> {
    alist
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn boolean(alist: &[(String, SchemeValue)], key: &str) -> Option<bool> {
    match value_at(alist, key) {
        Some(SchemeValue::Bool(value)) => Some(*value),
        _ => None,
    }
}

fn integer(alist: &[(String, SchemeValue)], key: &str) -> Option<i64> {
    match value_at(alist, key) {
        Some(SchemeValue::Integer(value)) => Some(*value),
        Some(SchemeValue::Number(value)) if value.is_finite() && value.fract() == 0.0 => {
            Some(*value as i64)
        }
        _ => None,
    }
}

fn text(alist: &[(String, SchemeValue)], key: &str) -> Option<String> {
    match value_at(alist, key) {
        Some(SchemeValue::Text(value) | SchemeValue::Symbol(value)) => Some(value.clone()),
        _ => None,
    }
}

/// A time of day, either as `"HH:MM"` or as a count of minutes since midnight.
fn minute(alist: &[(String, SchemeValue)], key: &str) -> Option<i32> {
    match value_at(alist, key) {
        Some(SchemeValue::Text(value) | SchemeValue::Symbol(value)) => parse_clock(value),
        Some(SchemeValue::Integer(value)) => Some(*value as i32),
        Some(SchemeValue::Number(value)) if value.is_finite() && value.fract() == 0.0 => {
            Some(*value as i32)
        }
        _ => None,
    }
}

fn describe(what: &str, error: GuileError) -> String {
    format!("could not {what}: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alist(entries: &[(&str, SchemeValue)]) -> Vec<(String, SchemeValue)> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn the_default_config_path_is_under_the_config_directory() {
        let path = default_config_path();

        assert!(path.ends_with("kveld/settings.scm"));
    }

    #[test]
    fn the_scheme_paths_never_include_the_working_directory() {
        for path in scheme_paths() {
            assert!(path.is_absolute(), "{} is relative", path.display());
            assert!(path.is_dir(), "{} is not a directory", path.display());
        }
    }

    #[test]
    fn an_empty_alist_keeps_the_daemons_own_defaults() {
        let config = Config::from_alist(&[]);

        assert_eq!(config, Config::default());
    }

    #[test]
    fn every_key_is_decoded() {
        let config = Config::from_alist(&alist(&[
            ("enabled?", SchemeValue::Bool(true)),
            ("mode", SchemeValue::Symbol("always".to_owned())),
            ("temperature", SchemeValue::Integer(2_400)),
            ("start", SchemeValue::Text("18:45".to_owned())),
            ("end", SchemeValue::Text("06:15".to_owned())),
            ("transition", SchemeValue::Integer(45)),
        ]));

        assert!(config.configured);
        assert!(config.enabled);
        assert_eq!(config.mode, Mode::Always);
        assert_eq!(config.temperature, 2_400);
        assert_eq!(config.start_minute, 18 * 60 + 45);
        assert_eq!(config.end_minute, 6 * 60 + 15);
        assert_eq!(config.transition_minutes, 45);
    }

    #[test]
    fn a_false_value_and_an_unknown_key_mean_unset() {
        let config = Config::from_alist(&alist(&[
            ("enabled?", SchemeValue::Bool(false)),
            ("mode", SchemeValue::Bool(false)),
            ("temperature", SchemeValue::Bool(false)),
            ("start", SchemeValue::Bool(false)),
            ("end", SchemeValue::Bool(false)),
            ("transition", SchemeValue::Bool(false)),
            ("future-key", SchemeValue::Integer(7)),
        ]));

        assert!(!config.enabled);
        assert_eq!(config.mode, Mode::Scheduled);
        assert_eq!(config.temperature, Config::default().temperature);
        assert_eq!(config.start_minute, Config::default().start_minute);
        assert_eq!(config.end_minute, Config::default().end_minute);
        assert_eq!(
            config.transition_minutes,
            Config::default().transition_minutes
        );
    }

    #[test]
    fn an_out_of_range_temperature_is_normalized() {
        let config = Config::from_alist(&alist(&[
            ("temperature", SchemeValue::Integer(99_000)),
            ("transition", SchemeValue::Integer(-1)),
        ]));

        assert_eq!(config.temperature, crate::MAX_TEMPERATURE);
        assert_eq!(config.transition_minutes, 0);
    }

    #[test]
    fn minutes_may_be_given_instead_of_a_clock() {
        let config = Config::from_alist(&alist(&[("start", SchemeValue::Integer(1_140))]));

        assert_eq!(config.start_minute, 19 * 60);
    }
}
