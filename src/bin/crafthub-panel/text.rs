//! Small pieces of text: names and counts in a sentence, paths, sizes and times.

use crafthub::{paths, timefmt};
use std::path::{Path, MAIN_SEPARATOR};

/// Names in a sentence: "Codex", "Codex and Cursor", "Codex, Cursor and VS Code".
pub fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => tr!("{rest} and {last}", rest = rest.join(", "), last = last),
    }
}

/// "1 app", "2 apps".
pub fn apps(n: usize) -> String {
    if n == 1 {
        tr!("1 app")
    } else {
        tr!("{n} apps", n = n)
    }
}

/// A sentence from a message that may start in lower case.
pub fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A path with the home folder written `~`.
pub fn from_home(path: &Path) -> String {
    match path.strip_prefix(paths::home_dir()) {
        Ok(rest) => format!("~{MAIN_SEPARATOR}{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A path with the home folder written `~`, and cut at the front, where it matters least, when it
/// is long.
pub fn home_as_tilde(path: &Path) -> String {
    let text = from_home(path);
    const MAX: usize = 54;
    let count = text.chars().count();
    if count <= MAX {
        return text;
    }
    let tail: String = text.chars().skip(count - (MAX - 1)).collect();
    format!("…{tail}")
}

/// The last part of a path, or all of it when it has none.
pub fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |name| name.to_string_lossy().into_owned())
}

/// "412 MB", "1.2 GB"; a dash for none.
pub fn bytes(count: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    match count as f64 / MB {
        0.0 => "—".to_string(),
        mb if mb < 1.0 => "1 MB".to_string(),
        mb if mb < 1024.0 => format!("{} MB", mb.round()),
        mb => format!("{:.1} GB", mb / 1024.0),
    }
}

/// "52 min", "2 h 10 min", since a time in seconds since the epoch.
pub fn since(started: u64) -> String {
    let now = timefmt::now_secs();
    let minutes = now.saturating_sub(started) / 60;
    match minutes {
        0 => tr!("under a minute"),
        m if m < 60 => tr!("{m} min", m = m),
        m => tr!("{h} h {m} min", h = m / 60, m = m % 60),
    }
}

/// How long a process has run, the memory it holds and its number, in words on one line:
/// "running 2 h · 412 MB · process 1234".
pub fn figures_in_words(started: u64, memory: u64, pid: u32) -> String {
    let mut parts = Vec::new();
    if started != 0 {
        parts.push(tr!("running {time}", time = since(started)));
    }
    if memory > 0 {
        parts.push(bytes(memory));
    }
    parts.push(tr!("process {pid}", pid = pid));
    parts.join(" · ")
}
