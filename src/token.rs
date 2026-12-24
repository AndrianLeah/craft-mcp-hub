//! The token every connection to a hub server must present first, and the ones the live servers
//! share with their desktop apps.
//!
//! The servers listen on 127.0.0.1, which any local program can reach, and a web page can make a
//! browser post to it. The token (a file only this user can read) keeps both out.

use crate::{files, lock, paths};
use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

static TOKEN: OnceLock<String> = OnceLock::new();

/// The hub's token, made the first time. Says why when it can't be read or kept.
pub fn load() -> Result<&'static str, String> {
    // The library's own tests must neither read nor make that of whoever runs them.
    if cfg!(test) {
        return Ok("the token of the library's tests");
    }
    if let Some(token) = TOKEN.get() {
        return Ok(token);
    }
    let token = load_or_create(&paths::token_file())?;
    Ok(TOKEN.get_or_init(|| token))
}

/// The hub's token, or nothing, which no server takes, when it can't be read or kept.
pub fn get() -> &'static str {
    load().unwrap_or_default()
}

/// Whether `candidate` is the hub token. Every byte is compared whatever the outcome, so how long
/// the comparison takes says nothing about how much of a guess was right.
pub fn matches(candidate: &str) -> bool {
    let Ok(token) = load() else { return false };
    let (token, candidate) = (token.as_bytes(), candidate.as_bytes());
    token.len() == candidate.len() && token.iter().zip(candidate).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// The token in `file`: 64 hex characters, made and kept there, for this user only, when it holds
/// none. Programs that start together all find it missing, or cut short: one of them makes it, under
/// a lock, and they all return the one on disk.
pub fn load_or_create(file: &Path) -> Result<String, String> {
    if let Some(token) = read(file) {
        return Ok(token);
    }
    let failed = |why: &dyn Display| format!("cannot keep a token in {}: {why}", file.display());
    let _lock = lock::take(&file.with_file_name("token.lock"), Duration::from_secs(5))
        .map_err(|e| failed(&e))?
        .ok_or_else(|| failed(&"another program is making it, and doesn't finish"))?;
    if let Some(token) = read(file) {
        return Ok(token);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| failed(&e))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    files::write_private(file, token.as_bytes()).map_err(|e| failed(&e))?;
    Ok(token)
}

fn read(file: &Path) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    let token = text.trim();
    (token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).then(|| token.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;
    use std::time::Instant;

    #[test]
    fn everyone_gets_the_token_on_disk_whatever_was_there() {
        for (name, there) in [("missing", None), ("empty", Some("")), ("cut-short", Some("0123456789abcdef0123456789abcdef0123"))] {
            let dir = Folder::new(&format!("token-{name}"));
            let file = dir.join("hub").join("token");
            if let Some(there) = there {
                fs::create_dir(dir.join("hub")).unwrap();
                fs::write(&file, there).unwrap();
            }
            let asked: Vec<_> = (0..12)
                .map(|_| {
                    let file = file.clone();
                    std::thread::spawn(move || load_or_create(&file).unwrap())
                })
                .collect();
            let tokens: Vec<String> = asked.into_iter().map(|one| one.join().unwrap()).collect();
            let kept = fs::read_to_string(&file).unwrap();
            assert!(kept.len() == 64 && kept.bytes().all(|b| b.is_ascii_hexdigit()), "{name}: {kept:?}");
            assert!(tokens.iter().all(|token| *token == kept), "{name}: {tokens:?}, on disk {kept}");
            assert_eq!(load_or_create(&file).unwrap(), kept, "the same one the next time");
        }
    }

    #[test]
    fn a_token_that_cant_be_kept_is_said_at_once() {
        let dir = Folder::new("token-nowhere");
        // The hub's folder can't be made: a file has its name.
        fs::write(dir.join("hub"), "").unwrap();
        let began = Instant::now();
        let why = load_or_create(&dir.join("hub").join("token")).unwrap_err();
        assert!(why.contains("cannot keep a token in") && began.elapsed() < Duration::from_secs(4), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn a_token_is_the_user_s_alone_also_in_place_of_a_file_that_wasn_t() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("token-mode");
        let file = dir.join("token");
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        load_or_create(&file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
