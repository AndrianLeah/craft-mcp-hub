//! Downloads, all with the system's `curl` and over https only, also where an address sends on to
//! another.

use crate::{paths, proc};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Downloads a file as text. One larger than `max` bytes is refused.
pub fn text(url: &str, max: usize) -> Result<String, String> {
    curl(url, 30, &["-fsSL".as_ref(), "--max-filesize".as_ref(), max.to_string().as_ref()]).map_err(|why| format!("could not download {url}: {why}"))
}

/// Downloads a file of any size into `to`.
pub fn to_file(url: &str, to: &Path) -> Result<(), String> {
    curl(url, 15 * 60, &["-fsSL".as_ref(), "-o".as_ref(), to.as_os_str()]).map(|_| ()).map_err(|why| format!("could not download {url}: {why}"))
}

/// The headers an address answers with; it isn't followed when it sends on to another.
pub fn headers(url: &str) -> Result<String, String> {
    curl(url, 10, &["-sSI".as_ref()])
}

/// Whether a version can be part of an address and of a file's name: digits, letters, `.`, `-`, `+`.
pub fn plain_version(version: &str) -> bool {
    !version.is_empty() && version.len() < 40 && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

fn curl(url: &str, seconds: u64, options: &[&OsStr]) -> Result<String, String> {
    let on_path = paths::find_in_path("curl");
    let curl = on_path.or_else(|| Some(PathBuf::from("/usr/bin/curl")).filter(|curl| curl.is_file())).ok_or("curl was not found on this computer")?;
    // curl gives up by itself; the minute more is only in case it hangs past that.
    let out = proc::run_for(&curl, &arguments(url, seconds, options), Duration::from_secs(seconds + 60));
    if out.ok {
        Ok(out.stdout)
    } else {
        Err(out.text)
    }
}

fn arguments(url: &str, seconds: u64, options: &[&OsStr]) -> Vec<OsString> {
    let mut all: Vec<OsString> = options.iter().map(OsString::from).collect();
    all.extend(["--proto", "=https", "--max-time", &seconds.to_string(), url].map(OsString::from));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_downloaded_but_over_https() {
        let asked = arguments("https://example.com/a", 30, &["-fsSL".as_ref()]);
        assert_eq!(asked, ["-fsSL", "--proto", "=https", "--max-time", "30", "https://example.com/a"]);
        // What curl makes of it, without going anywhere: it refuses the address itself.
        let refused = text("http://127.0.0.1:9/a", 10).unwrap_err();
        assert!(refused.starts_with("could not download http://127.0.0.1:9/a: "), "{refused}");
        assert!(refused.contains("rotocol") || refused.contains("not found on this computer"), "{refused}");
    }

    #[test]
    fn versions_must_be_plain() {
        assert!(plain_version("0.21.1"));
        assert!(plain_version("1.0.0-beta.2"));
        assert!(plain_version("1.0.0+3"));
        assert!(!plain_version("0.1/../../x"));
        assert!(!plain_version("0.1?x=1"));
        assert!(!plain_version(""));
    }
}
