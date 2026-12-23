//! The copies of a client's settings that the hub keeps before it changes them, in its backup
//! folder: `<client>-<when>-<file>`, the five newest of each client, and always the newest one
//! from before the hub was in it, which is the way back.

use crate::files;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How many copies of a client's settings are kept.
const KEPT: usize = 5;

/// Keeps `text`, the settings of `client` as they are before a change, under the settings file's
/// `name`. A copy never takes another's place: of those made in the same second, each is numbered
/// after the last (also when an earlier one has been deleted since).
pub fn keep(dir: &Path, client: &str, when: &str, name: &str, text: &str) -> io::Result<()> {
    files::create_private_dir(dir)?;
    let mut nth = copies(dir, client).into_iter().filter(|((made, _), _)| made == when).map(|((_, nth), _)| nth).max().unwrap_or(0) + 1;
    let mut copy = loop {
        let same_second = if nth == 1 { String::new() } else { format!(".{nth}") };
        match files::private_options().write(true).create_new(true).open(dir.join(format!("{client}-{when}{same_second}-{name}"))) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => nth += 1,
            opened => break opened?,
        }
    };
    copy.write_all(text.as_bytes())?;
    copy.sync_all()
}

/// Deletes the client's older copies: all but the newest ones, and the newest from before the hub
/// was in the client (`from_before` tells one by its text).
pub fn prune(dir: &Path, client: &str, from_before: impl Fn(&str) -> bool) {
    let mut copies = copies(dir, client);
    copies.sort_by(|a, b| b.cmp(a));
    let is_from_before = |copy: &PathBuf| fs::read_to_string(copy).is_ok_and(|text| from_before(&text));
    let mut way_back = copies.iter().take(KEPT).any(|(_, copy)| is_from_before(copy));
    for (_, old) in copies.iter().skip(KEPT) {
        if !way_back && is_from_before(old) {
            way_back = true;
        } else {
            let _ = fs::remove_file(old);
        }
    }
}

/// The client's copies, each with when it was made (see [`made`]).
fn copies(dir: &Path, client: &str) -> Vec<((String, u32), PathBuf)> {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.filter_map(|entry| Some((made(&entry.file_name().to_string_lossy(), client)?, entry.path()))).collect()
}

/// When a file of the backup folder was made, and which of that second it is, if it is a copy of
/// this client's settings: `<client>-20261223-101500-<file>`, or `<client>-20261223-101500.2-<file>`.
/// Another client's id may start with this one's (`editor` and `editor-2`): the time tells them apart.
fn made(file: &str, client: &str) -> Option<(String, u32)> {
    let rest = file.strip_prefix(client)?.strip_prefix('-')?;
    let (day, rest) = rest.split_once('-')?;
    let (time, _) = rest.split_once('-')?;
    let (time, nth) = match time.split_once('.') {
        Some((time, nth)) => (time, nth.parse().ok()?),
        None => (time, 1),
    };
    let digits = |text: &str, length: usize| text.len() == length && text.bytes().all(|b| b.is_ascii_digit());
    (digits(day, 8) && digits(time, 6)).then(|| (format!("{day}-{time}"), nth))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A backup folder of the test's own, deleted when it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let dir = std::env::temp_dir().join(format!("crafthub-backup-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Folder(dir)
        }

        /// The texts kept, by file name.
        fn texts(&self) -> Vec<(String, String)> {
            let mut texts: Vec<(String, String)> = fs::read_dir(&self.0)
                .unwrap()
                .flatten()
                .map(|entry| (entry.file_name().to_string_lossy().into_owned(), fs::read_to_string(entry.path()).unwrap()))
                .collect();
            texts.sort();
            texts
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn no_hub(text: &str) -> bool {
        !text.contains("crafthub")
    }

    #[test]
    fn copies_made_in_the_same_second_are_all_kept() {
        let folder = Folder::new("same-second");
        for text in ["the original", "crafthub 1", "crafthub 2"] {
            keep(&folder.0, "cursor", "20261223-101500", "mcp.json", text).unwrap();
        }
        let texts = folder.texts();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(texts[0], ("cursor-20261223-101500-mcp.json".to_string(), "the original".to_string()));
    }

    #[test]
    fn the_newest_copy_from_before_the_hub_is_never_deleted() {
        let folder = Folder::new("original");
        keep(&folder.0, "cursor", "20250101-000000", "mcp.json", "an older one").unwrap();
        keep(&folder.0, "cursor", "20261223-101500", "mcp.json", "the original").unwrap();
        for n in 0..12 {
            keep(&folder.0, "cursor", "20261223-101501", "mcp.json", &format!("crafthub {n}")).unwrap();
            prune(&folder.0, "cursor", no_hub);
        }
        let mut texts: Vec<String> = folder.texts().into_iter().map(|(_, text)| text).collect();
        texts.sort();
        // The way back, and the five newest: the twelfth of a second is newer than its second.
        assert_eq!(texts, ["crafthub 10", "crafthub 11", "crafthub 7", "crafthub 8", "crafthub 9", "the original"]);
    }

    #[test]
    fn a_clients_copies_are_its_own_only() {
        let when = |file, client| made(file, client).map(|(when, nth)| format!("{when} {nth}"));
        assert_eq!(when("claude-code-20261206-101500-figcraft.json", "claude-code").as_deref(), Some("20261206-101500 1"));
        assert_eq!(when("claude-20261206-101500.12-settings.json", "claude").as_deref(), Some("20261206-101500 12"));
        // A custom client called `claude` doesn't prune Claude Code's or Claude Desktop's copies,
        // nor `editor` those of `editor-2`.
        assert_eq!(when("claude-code-20261206-101500-figcraft.json", "claude"), None);
        assert_eq!(when("claude-desktop-20261206-101500-claude_desktop_config.json", "claude"), None);
        assert_eq!(when("editor-2-20261206-101500-mcp.json", "editor"), None);
        assert_eq!(when("editor-notes.txt", "editor"), None);
    }
}
