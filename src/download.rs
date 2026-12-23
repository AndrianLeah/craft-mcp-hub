//! Downloads, all with the system's `curl` and over https only, also where an address sends on to
//! another.

use crate::{paths, proc};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Why nothing was downloaded. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// This computer has no curl.
    NoCurl,
    /// The address gave nothing: why, in curl's words.
    Failed { url: String, why: String },
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            DownloadError::NoCurl => f.write_str("curl was not found on this computer"),
            DownloadError::Failed { url, why } => write!(f, "could not download {url}: {why}"),
        }
    }
}

impl From<DownloadError> for String {
    fn from(error: DownloadError) -> String {
        error.to_string()
    }
}

/// Downloads a file as text. One larger than `max` bytes is refused.
pub fn text(url: &str, max: usize) -> Result<String, DownloadError> {
    let max = max.to_string();
    run(curl(), url, 30, &["-fsSL".as_ref(), "--max-filesize".as_ref(), max.as_ref()])
}

/// Downloads a file of any size into `to`.
pub fn to_file(url: &str, to: &Path) -> Result<(), DownloadError> {
    run(curl(), url, 15 * 60, &["-fsSL".as_ref(), "-o".as_ref(), to.as_os_str()]).map(|_| ())
}

/// The headers an address answers with; it isn't followed when it sends on to another. `failed` is
/// what comes before curl's reason when there are none.
pub fn headers(url: &str, failed: &str) -> Result<String, String> {
    run(curl(), url, 10, &["-sSI".as_ref()]).map_err(|error| match error {
        DownloadError::Failed { why, .. } => format!("{failed}: {why}"),
        DownloadError::NoCurl => error.to_string(),
    })
}

/// Whether a version can be part of an address and of a file's name: digits, letters, `.`, `-`, `+`.
pub fn plain_version(version: &str) -> bool {
    !version.is_empty() && version.len() < 40 && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

fn curl() -> Option<PathBuf> {
    paths::find_in_path("curl").or_else(|| Some(PathBuf::from("/usr/bin/curl")).filter(|curl| curl.is_file()))
}

fn run(curl: Option<PathBuf>, url: &str, seconds: u64, options: &[&OsStr]) -> Result<String, DownloadError> {
    let curl = curl.ok_or(DownloadError::NoCurl)?;
    // curl gives up by itself; the minute more is only in case it hangs past that.
    let out = proc::run_for(&curl, &arguments(url, seconds, options), Duration::from_secs(seconds + 60));
    if out.ok {
        Ok(out.stdout)
    } else {
        Err(DownloadError::Failed { url: url.to_string(), why: out.text })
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
        if curl().is_some() {
            let refused = text("http://127.0.0.1:9/a", 10).unwrap_err().to_string();
            assert!(refused.starts_with("could not download http://127.0.0.1:9/a: ") && refused.contains("rotocol"), "{refused}");
        }
    }

    #[test]
    fn a_missing_curl_is_not_blamed_on_the_address() {
        assert_eq!(run(None, "https://example.com/a", 30, &[]), Err(DownloadError::NoCurl));
        assert_eq!(DownloadError::NoCurl.to_string(), "curl was not found on this computer");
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
