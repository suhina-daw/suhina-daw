// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Options › System settings…: the program that shows the operating system's own settings
//! (`docs/spec/ui-settings.md` › System settings). Suhina keeps no OS-level settings of its own;
//! this only finds the program that does. Running it is the app's job
//! (`App::take_system_settings_request`), so a test never starts one.

/// The variable that names the program on Linux and the other systems without a settings URL:
/// a command line, split like a shell would split it, but run without a shell.
pub const ENV: &str = "SUHINA_SYSTEM_SETTINGS_CMD";

/// Which way the system's settings are opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// `open x-apple.systempreferences:`.
    MacOs,
    /// `explorer ms-settings:`.
    Windows,
    /// The command in [`ENV`], when it is set.
    Other,
}

impl Platform {
    /// The platform this build runs on.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Other
        }
    }
}

/// The program and its arguments that open the system's settings on `platform`, with `env` as
/// [`ENV`]'s value: `Ok(None)` when there is none (the entry is hidden), an error when [`ENV`]
/// cannot be read as a command line.
pub fn command(platform: Platform, env: Option<&str>) -> Result<Option<Vec<String>>, String> {
    match platform {
        Platform::MacOs => Ok(Some(vec!["open".into(), "x-apple.systempreferences:".into()])),
        Platform::Windows => Ok(Some(vec!["explorer".into(), "ms-settings:".into()])),
        Platform::Other => match env {
            None => Ok(None),
            Some(line) => {
                let words = split(line).map_err(|e| format!("{ENV}: {e}"))?;
                Ok(if words.is_empty() { None } else { Some(words) })
            }
        },
    }
}

/// Whether Options › System settings… shows on `platform` with `env` as [`ENV`]'s value: when
/// there is a program, and also when [`ENV`] is set but malformed, so choosing it says what is
/// wrong.
pub fn available(platform: Platform, env: Option<&str>) -> bool {
    !matches!(command(platform, env), Ok(None))
}

/// [`ENV`] as this process has it; a value that is not Unicode is read as malformed text.
pub fn env_value() -> Option<String> {
    std::env::var_os(ENV).map(|value| value.to_string_lossy().into_owned())
}

/// Whether Options › System settings… shows for this process.
pub fn available_here() -> bool {
    available(Platform::current(), env_value().as_deref())
}

/// Starts the program that shows the system's settings, without waiting for it: a thread of its
/// own waits for it to end, so the window never does. The error says what could not be started.
pub fn open() -> Result<(), String> {
    let words = command(Platform::current(), env_value().as_deref())?
        .ok_or_else(|| format!("no system settings program: set {ENV}"))?;
    let Some((program, args)) = words.split_first() else {
        return Err(format!("no system settings program: set {ENV}"));
    };
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("could not open the system settings ({program}): {e}"))?;
    // Waited for on a thread, so the finished program does not linger as a zombie.
    std::thread::Builder::new()
        .name("suhina-system-settings".into())
        .spawn(move || {
            let _ended = child.wait();
        })
        .map(|_| ())
        .map_err(|e| format!("could not open the system settings: {e}"))
}

/// Splits `line` into words the way a POSIX shell does, without expanding anything: blanks
/// separate words, `'…'` keeps everything literally, `"…"` keeps everything but a backslash
/// before `"`, `\`, `$` or `` ` ``, and a backslash outside quotes keeps the next character.
pub fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    // Whether a word has begun: `''` is an empty word, blanks alone are none.
    let mut started = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' | '\r' => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("a single quote is not closed".into()),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\' | '$' | '`')) => word.push(c),
                            Some('\n') => {}
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err("a double quote is not closed".into()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("a double quote is not closed".into()),
                    }
                }
            }
            '\\' => {
                started = true;
                match chars.next() {
                    Some('\n') => {}
                    Some(c) => word.push(c),
                    None => return Err("the line ends with a backslash".into()),
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

#[cfg(test)]
#[path = "system_settings_tests.rs"]
mod tests;
