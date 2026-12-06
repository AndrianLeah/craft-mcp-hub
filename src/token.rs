//! The token every connection to a hub server must present first.
//!
//! The servers listen on 127.0.0.1, which any local program can reach, and a web page can make a
//! browser post to it. The token (a file only this user can read) keeps both out.

use crate::paths;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;

static TOKEN: OnceLock<String> = OnceLock::new();

pub fn get() -> &'static str {
    TOKEN.get_or_init(load_or_create)
}

/// Whether `candidate` is the hub token. Every byte is compared whatever the outcome, so how long
/// the comparison takes says nothing about how much of a guess was right.
pub fn matches(candidate: &str) -> bool {
    let (token, candidate) = (get().as_bytes(), candidate.as_bytes());
    token.len() == candidate.len() && token.iter().zip(candidate).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

fn read() -> Option<String> {
    let text = fs::read_to_string(paths::token_file()).ok()?;
    let token = text.trim();
    (token.len() >= 32).then(|| token.to_string())
}

/// Writes `token` in place of a token file that holds none, and returns the token on disk then.
/// Programs that start together all find the file broken: one replaces it, under a lock, and the
/// others wait for it, so that they all end up with the same token.
fn replace(token: &str) -> Option<String> {
    let file = paths::token_file();
    let lock = file.with_extension("replacing");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if let Some(found) = read() {
            return Some(found);
        }
        match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(_) => break,
            // Another program is replacing it; one that died doing so left its lock behind.
            Err(_) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(_) => {
                let _ = fs::remove_file(&lock);
            }
        }
    }
    let replaced = read().or_else(|| {
        // Written beside it, private from the start (the file it replaces may have let others
        // read it), then put in its place in one step: no moment without a token file.
        let temp = file.with_extension("new");
        let _ = fs::remove_file(&temp);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut written = options.open(&temp).ok()?;
        written.write_all(token.as_bytes()).ok()?;
        drop(written);
        fs::rename(&temp, &file).ok()?;
        read()
    });
    let _ = fs::remove_file(&lock);
    replaced
}

fn load_or_create() -> String {
    if let Some(token) = read() {
        return token;
    }
    let _ = fs::create_dir_all(paths::hub_home());
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        // No system randomness: still unguessable enough for a local token, and never reused.
        let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
        for (i, b) in seed.bytes().cycle().take(bytes.len() * 8).enumerate() {
            bytes[i % 32] = bytes[i % 32].rotate_left(3) ^ b;
        }
    }
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(paths::token_file()) {
        Ok(mut file) => {
            let _ = file.write_all(token.as_bytes());
            token
        }
        // Another process created it first: use theirs (it may take a moment to be written).
        // A file that still holds no token was cut short or emptied: a token is written in its
        // place, then read back, so every program uses the one on disk.
        Err(_) => read()
            .or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                read()
            })
            .or_else(|| replace(&token))
            .unwrap_or(token),
    }
}
