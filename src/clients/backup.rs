//! The copies of a client's settings that the hub keeps before it changes them, in its backup
//! folder: `<client>-<when>-<file>`, the five newest of each file, and always the newest one from
//! before the hub was in it, which is the way back.

use crate::files;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How many copies of a file of a client's are kept.
const KEPT: usize = 5;

/// Keeps `text`, the settings of `client` as they are before a change, under the settings file's
/// `name`. A copy never takes another's place: of those made in the same second, each is numbered
/// after the last (also when an earlier one has been deleted since). Returns the copy's path.
pub fn keep(dir: &Path, client: &str, when: &str, name: &str, text: &str) -> io::Result<PathBuf> {
    files::create_private_dir(dir)?;
    let mut nth = copies(dir, client, name).into_iter().filter(|((made, _), _)| made == when).map(|((_, nth), _)| nth).max().unwrap_or(0) + 1;
    let (mut copy, path) = loop {
        let same_second = if nth == 1 { String::new() } else { format!(".{nth}") };
        let path = dir.join(format!("{client}-{when}{same_second}-{name}"));
        match files::private_options().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => nth += 1,
            opened => break (opened?, path),
        }
    };
    copy.write_all(text.as_bytes())?;
    copy.sync_all()?;
    Ok(path)
}

/// The newest copy of this file of the client's from before the hub was in it.
pub fn before_the_hub(dir: &Path, client: &str, name: &str, from_before: impl Fn(&str) -> bool) -> Option<String> {
    let mut copies = copies(dir, client, name);
    copies.sort_by(|a, b| b.cmp(a));
    copies.iter().filter_map(|(_, copy)| fs::read_to_string(copy).ok()).find(|text| from_before(text))
}

/// Deletes the older copies of this file of the client's: all but the newest ones, and the newest
/// from before the hub was in it (`from_before` tells one by its text).
pub fn prune(dir: &Path, client: &str, name: &str, from_before: impl Fn(&str) -> bool) {
    let mut copies = copies(dir, client, name);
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

/// The copies of this file of the client's, each with when it was made (see [`made`]).
fn copies(dir: &Path, client: &str, name: &str) -> Vec<((String, u32), PathBuf)> {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.filter_map(|entry| Some((made(&entry.file_name().to_string_lossy(), client, name)?, entry.path()))).collect()
}

/// When a file of the backup folder was made, and which of that second it is, if it is a copy of
/// this client's file `name`: `<client>-20261223-101500-<name>`, or `<client>-20261223-101500.2-<name>`.
/// Another client's id may start with this one's (`editor` and `editor-2`): the time tells them apart.
fn made(file: &str, client: &str, name: &str) -> Option<(String, u32)> {
    let rest = file.strip_prefix(client)?.strip_prefix('-')?.strip_suffix(name)?.strip_suffix('-')?;
    let (day, time) = rest.split_once('-')?;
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
    use crate::testing::Folder;

    /// The texts kept, by file name.
    fn texts(folder: &Path) -> Vec<(String, String)> {
        let mut texts: Vec<(String, String)> = fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|entry| (entry.file_name().to_string_lossy().into_owned(), fs::read_to_string(entry.path()).unwrap()))
            .collect();
        texts.sort();
        texts
    }

    fn no_hub(text: &str) -> bool {
        !text.contains("crafthub")
    }

    #[test]
    fn copies_made_in_the_same_second_are_all_kept() {
        let folder = Folder::new("backup-same-second");
        for text in ["the original", "crafthub 1", "crafthub 2"] {
            keep(&folder, "cursor", "20261223-101500", "mcp.json", text).unwrap();
        }
        let texts = texts(&folder);
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert_eq!(texts[0], ("cursor-20261223-101500-mcp.json".to_string(), "the original".to_string()));
    }

    #[test]
    fn the_newest_copy_from_before_the_hub_is_never_deleted() {
        let folder = Folder::new("backup-original");
        keep(&folder, "cursor", "20250101-000000", "mcp.json", "an older one").unwrap();
        keep(&folder, "cursor", "20261223-101500", "mcp.json", "the original").unwrap();
        for n in 0..12 {
            keep(&folder, "cursor", "20261223-101501", "mcp.json", &format!("crafthub {n}")).unwrap();
            prune(&folder, "cursor", "mcp.json", no_hub);
        }
        let mut texts: Vec<String> = texts(&folder).into_iter().map(|(_, text)| text).collect();
        texts.sort();
        // The way back, and the five newest: the twelfth of a second is newer than its second.
        assert_eq!(texts, ["crafthub 10", "crafthub 11", "crafthub 7", "crafthub 8", "crafthub 9", "the original"]);
    }

    /// Claude Code's servers are kept one by one, a file each: one's copies don't push out another's.
    #[test]
    fn each_file_has_its_own_copies() {
        let folder = Folder::new("backup-files");
        for n in 0..8 {
            let name = format!("app{n}.json");
            let kept = keep(&folder, "claude-code", "20261223-101500", &name, "theirs").unwrap();
            prune(&folder, "claude-code", &name, no_hub);
            assert_eq!(kept, folder.join(format!("claude-code-20261223-101500-app{n}.json")));
        }
        assert_eq!(texts(&folder).len(), 8);
    }

    #[test]
    fn a_clients_copies_are_its_own_only() {
        let when = |file, client, name| made(file, client, name).map(|(when, nth)| format!("{when} {nth}"));
        assert_eq!(when("claude-code-20261206-101500-figcraft.json", "claude-code", "figcraft.json").as_deref(), Some("20261206-101500 1"));
        assert_eq!(when("claude-20261206-101500.12-settings.json", "claude", "settings.json").as_deref(), Some("20261206-101500 12"));
        // A custom client called `claude` doesn't prune Claude Code's or Claude Desktop's copies,
        // nor `editor` those of `editor-2`.
        assert_eq!(when("claude-code-20261206-101500-figcraft.json", "claude", "figcraft.json"), None);
        assert_eq!(when("claude-desktop-20261206-101500-claude_desktop_config.json", "claude", "claude_desktop_config.json"), None);
        assert_eq!(when("editor-2-20261206-101500-mcp.json", "editor", "mcp.json"), None);
        assert_eq!(when("editor-notes.txt", "editor", "notes.txt"), None);
        // Nor is a file whose name only ends like this one's a copy of it.
        assert_eq!(when("editor-20261206-101500-my-mcp.json", "editor", "mcp.json"), None);
    }
}
