//! Fetching an app's command-line tool where the ArtCraft launcher doesn't install it.
//!
//! On macOS the launcher installs only the desktop app (`/Applications/<Name>.app`). The app's
//! command-line tool, which runs its MCP engine, is published next to it in the same release as
//! `<binary>-cli-<version>-macos-universal.zip`. The hub downloads the one that matches the
//! installed app's version into its tools folder, and installs it only when the download matches the
//! release's SHA256SUMS.txt and the program is signed by the app's own Apple team (from the catalog).

use crate::catalog::CatalogApp;
use crate::download::{self, plain_version, DownloadError};
use crate::{discover, files, lock, paths, proc};
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The file in a fetched tool's folder that says which version it is.
const VERSION_FILE: &str = "VERSION";

/// Why an app's command-line tool wasn't fetched. As text it is what the command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// On this system the app is installed with it.
    ComesWithApp {
        app: String,
    },
    NotInstalled {
        app: String,
    },
    /// The catalog has no repository for the app.
    NotPublished {
        app: String,
    },
    /// The app doesn't say its version, which the tool's is to match.
    NoVersion {
        app: String,
    },
    /// Another of the hub's programs is fetching it.
    Busy {
        app: String,
    },
    Download(DownloadError),
    /// The app's release has no such file.
    NotInRelease {
        app: String,
        version: String,
        asset: String,
    },
    /// What was downloaded isn't what the release says it is.
    OtherSum {
        asset: String,
    },
    NoProgram {
        asset: String,
        program: String,
    },
    /// The catalog doesn't say who signs the app's programs.
    NoDeveloper {
        app: String,
        program: String,
    },
    NotSigned {
        app: String,
        asset: String,
        program: String,
    },
    /// It couldn't be unpacked or put in this folder, for what the system says.
    Disk {
        folder: PathBuf,
        why: String,
    },
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            FetchError::ComesWithApp { app } => write!(f, "{app}'s command-line tool comes with its installer on this system."),
            FetchError::NotInstalled { app } => write!(f, "{app} is not installed: install it with the ArtCraft launcher first."),
            FetchError::NotPublished { app } => {
                write!(f, "The catalog doesn't say where {app} is published, so its command-line tool can't be fetched.")
            }
            FetchError::NoVersion { app } => write!(f, "Could not read which version of {app} is installed."),
            FetchError::Busy { app } => write!(f, "{app}'s command-line tool is already being downloaded."),
            FetchError::Download(why) => why.fmt(f),
            FetchError::NotInRelease { app, version, asset } => write!(f, "The {app} {version} release has no {asset}."),
            FetchError::OtherSum { asset } => write!(f, "The download of {asset} does not match its checksum; nothing was installed."),
            FetchError::NoProgram { asset, program } => write!(f, "{asset} has no {program} in it."),
            FetchError::NoDeveloper { app, program } => {
                write!(f, "the catalog names no developer for {app}, so who signed {program} can't be checked; nothing was installed.")
            }
            FetchError::NotSigned { app, asset, program } => {
                write!(f, "{program} in {asset} is not signed by {app}'s developer; nothing was installed.")
            }
            FetchError::Disk { folder, why } => write!(f, "could not write in {}: {why}", folder.display()),
        }
    }
}

/// The version of the desktop app installed on this computer.
pub fn desktop_version(app: &CatalogApp) -> Option<String> {
    let plist = discover::mac_bundle(app)?.join("Contents/Info.plist");
    let out = proc::run(
        Path::new("/usr/bin/plutil"),
        &[OsStr::new("-extract"), OsStr::new("CFBundleShortVersionString"), OsStr::new("raw"), OsStr::new("-o"), OsStr::new("-"), plist.as_os_str()],
    );
    let version = out.stdout.trim().to_string();
    (out.ok && plain_version(&version)).then_some(version)
}

/// The version of the tool the hub fetched for the app, if it fetched one.
pub fn fetched_version(app: &CatalogApp) -> Option<String> {
    fs::read_to_string(discover::tool_dir(app).join(VERSION_FILE)).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Whether an app's tool is one the hub fetched.
pub fn is_ours(cli: &[String]) -> bool {
    cli.first().is_some_and(|program| Path::new(program).starts_with(paths::tools_dir()))
}

/// Whether the tool the hub fetched is for another version than the desktop app now installed (the
/// launcher updated the app since).
pub fn outdated(app: &CatalogApp) -> bool {
    match (fetched_version(app), desktop_version(app)) {
        (Some(fetched), Some(desktop)) => fetched != desktop,
        _ => false,
    }
}

/// The checksum SHA256SUMS.txt gives for `asset`.
fn listed_sum(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let sum = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == asset && sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit())).then(|| sum.to_ascii_lowercase())
    })
}

/// The file called `name` in `dir` or one folder below it.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path()).filter(|p| p.is_dir()).map(|sub| sub.join(name)).find(|file| file.is_file())
}

fn tool(name: &str) -> PathBuf {
    paths::find_in_path(name).unwrap_or_else(|| PathBuf::from("/usr/bin").join(name))
}

/// Downloads the app's command-line tool for the installed version of its desktop app and puts it
/// in the hub's tools folder. Returns the program.
pub fn fetch_cli(app: &CatalogApp) -> Result<PathBuf, FetchError> {
    let name = || app.name.clone();
    if !cfg!(target_os = "macos") {
        return Err(FetchError::ComesWithApp { app: name() });
    }
    if discover::mac_bundle(app).is_none() {
        return Err(FetchError::NotInstalled { app: name() });
    }
    if app.repo.is_empty() {
        return Err(FetchError::NotPublished { app: name() });
    }
    let version = desktop_version(app).ok_or_else(|| FetchError::NoVersion { app: name() })?;
    let program = format!("{}-cli", app.binary_name());
    let asset = format!("{program}-{version}-macos-universal.zip");
    let base = format!("https://github.com/{}/releases/download/v{version}", app.repo);

    let tools = paths::tools_dir();
    let disk = |e: io::Error| FetchError::Disk { folder: tools.clone(), why: e.to_string() };
    files::create_private_dir(&paths::hub_home()).map_err(disk)?;
    fs::create_dir_all(&tools).map_err(disk)?;
    // One download per app at a time: the panel, a command and a server may all want it at once.
    // (Up to 1.2.2 the lock was `.<app>.lock`, and its being there meant a download was going on.)
    let _lock = lock::take(&tools.join(format!(".{}.download", app.id)), Duration::ZERO).map_err(disk)?.ok_or_else(|| FetchError::Busy { app: name() })?;
    let staging = tools.join(format!(".{}-{}", app.id, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let outcome = fs::create_dir_all(&staging).map_err(disk).and_then(|()| fetch_into(app, &staging, &base, &asset, &program, &version));
    let _ = fs::remove_dir_all(&staging);
    let program = outcome?;
    discover::forget(&app.id);
    Ok(program)
}

fn fetch_into(app: &CatalogApp, staging: &Path, base: &str, asset: &str, program: &str, version: &str) -> Result<PathBuf, FetchError> {
    let disk = |folder: &Path, why: String| FetchError::Disk { folder: folder.to_path_buf(), why };
    let sums_file = staging.join("SHA256SUMS.txt");
    download::to_file(&format!("{base}/SHA256SUMS.txt"), &sums_file).map_err(FetchError::Download)?;
    let sums = fs::read_to_string(&sums_file).map_err(|e| disk(staging, e.to_string()))?;
    let not_there = || FetchError::NotInRelease { app: app.name.clone(), version: version.to_string(), asset: asset.to_string() };
    let expected = listed_sum(&sums, asset).ok_or_else(not_there)?;

    let zip = staging.join(asset);
    download::to_file(&format!("{base}/{asset}"), &zip).map_err(FetchError::Download)?;
    let summed = proc::run(&tool("shasum"), &[OsStr::new("-a"), OsStr::new("256"), zip.as_os_str()]);
    let actual = summed.stdout.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if !summed.ok || actual != expected {
        return Err(FetchError::OtherSum { asset: asset.to_string() });
    }

    let unpacked = staging.join("unpacked");
    let out =
        proc::run_for(Path::new("/usr/bin/ditto"), &[OsStr::new("-x"), OsStr::new("-k"), zip.as_os_str(), unpacked.as_os_str()], Duration::from_secs(5 * 60));
    if !out.ok {
        return Err(disk(&unpacked, out.text));
    }
    let no_program = || FetchError::NoProgram { asset: asset.to_string(), program: program.to_string() };
    let file = find_file(&unpacked, program).ok_or_else(no_program)?;
    if app.mac_team.is_empty() {
        return Err(FetchError::NoDeveloper { app: app.name.clone(), program: program.to_string() });
    }
    {
        let verified = proc::run(Path::new("/usr/bin/codesign"), &[OsStr::new("--verify"), OsStr::new("--strict"), file.as_os_str()]);
        let signer = proc::run(Path::new("/usr/bin/codesign"), &[OsStr::new("-dv"), file.as_os_str()]);
        let team = format!("TeamIdentifier={}", app.mac_team);
        if !verified.ok || !signer.text.lines().any(|line| line.trim() == team) {
            return Err(FetchError::NotSigned { app: app.name.clone(), asset: asset.to_string(), program: program.to_string() });
        }
    }
    let folder = file.parent().ok_or_else(no_program)?.to_path_buf();
    #[allow(clippy::disallowed_methods, reason = "nobody reads the folder before it is swapped in")]
    fs::write(folder.join(VERSION_FILE), version).map_err(|e| disk(&folder, e.to_string()))?;

    // Swapped in whole: a server still running the old tool keeps it until it restarts.
    let target = discover::tool_dir(app);
    let old = staging.join("previous");
    if target.exists() {
        fs::rename(&target, &old).map_err(|e| disk(&target, e.to_string()))?;
    }
    if let Err(e) = fs::rename(&folder, &target) {
        let _ = fs::rename(&old, &target);
        return Err(disk(&target, e.to_string()));
    }
    Ok(target.join(program))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What scripts and people have read so far is printed to the letter.
    #[test]
    fn the_command_line_says_why_nothing_was_fetched_in_the_same_words_as_ever() {
        let app = || "PhotoCraft".to_string();
        let (asset, program) = (|| "photocraft-cli-0.23.1-macos-universal.zip".to_string(), || "photocraft-cli".to_string());
        let said = [
            (FetchError::ComesWithApp { app: app() }, "PhotoCraft's command-line tool comes with its installer on this system."),
            (FetchError::NotInstalled { app: app() }, "PhotoCraft is not installed: install it with the ArtCraft launcher first."),
            (FetchError::NotPublished { app: app() }, "The catalog doesn't say where PhotoCraft is published, so its command-line tool can't be fetched."),
            (FetchError::NoVersion { app: app() }, "Could not read which version of PhotoCraft is installed."),
            (FetchError::Busy { app: app() }, "PhotoCraft's command-line tool is already being downloaded."),
            (FetchError::Download(DownloadError::NoCurl), "curl was not found on this computer"),
            (
                FetchError::NotInRelease { app: app(), version: "0.23.1".to_string(), asset: asset() },
                "The PhotoCraft 0.23.1 release has no photocraft-cli-0.23.1-macos-universal.zip.",
            ),
            (
                FetchError::OtherSum { asset: asset() },
                "The download of photocraft-cli-0.23.1-macos-universal.zip does not match its checksum; nothing was installed.",
            ),
            (FetchError::NoProgram { asset: asset(), program: program() }, "photocraft-cli-0.23.1-macos-universal.zip has no photocraft-cli in it."),
            (
                FetchError::NoDeveloper { app: app(), program: program() },
                "the catalog names no developer for PhotoCraft, so who signed photocraft-cli can't be checked; nothing was installed.",
            ),
            (
                FetchError::NotSigned { app: app(), asset: asset(), program: program() },
                "photocraft-cli in photocraft-cli-0.23.1-macos-universal.zip is not signed by PhotoCraft's developer; nothing was installed.",
            ),
            (FetchError::Disk { folder: "tools".into(), why: "the disk is full".to_string() }, "could not write in tools: the disk is full"),
        ];
        for (error, text) in said {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn checksums_are_read_by_file_name() {
        let sums = "1adc9bf3d319e707e9247004db05a32a059634e3710fe79bc14f92f689ca4d4a  pdfcraft-0.21.1-macos-universal.dmg\n\
                    337A9F644744B57E10DE41C57366E53C5CCF8840A4D5DC7322B17B9B83FDC2FA *pdfcraft-cli-0.21.1-macos-universal.zip\n";
        assert_eq!(
            listed_sum(sums, "pdfcraft-cli-0.21.1-macos-universal.zip").as_deref(),
            Some("337a9f644744b57e10de41c57366e53c5ccf8840a4d5dc7322b17b9b83fdc2fa")
        );
        assert_eq!(listed_sum(sums, "pdfcraft-cli-0.21.1-macos"), None);
        assert_eq!(listed_sum("short  x.zip", "x.zip"), None);
    }
}
