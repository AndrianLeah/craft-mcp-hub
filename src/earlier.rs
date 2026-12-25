//! The programs of version 1.3.0 and earlier, which begin a connection by presenting a token of
//! their own, kept in another file. After an update some are still running: servers, until they are
//! restarted, and the bridges of the chats that were open, until their AI client is.
//!
//! A server like that is told by what it wrote as it started, and presented that token only then.
//! What such a bridge presents is taken for two weeks after the update. Where the hub never was of
//! those versions there is no such token.

use crate::proc::{self, Seen};
use crate::sync::lock;
use crate::{greeting, paths, timefmt, token};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How long after an update what the earlier programs present is taken.
const TAKEN_FOR: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// The token the earlier programs know, if the hub ever was of their version.
pub fn token() -> Option<String> {
    // The library's own tests must not read that of whoever runs them.
    if cfg!(test) {
        return None;
    }
    token::read(&paths::earlier_token_file())
}

/// Whether to let in who presents this, as the earlier programs do.
pub fn takes(presented: &str) -> bool {
    token().is_some_and(|token| greeting::same(presented, &token)) && recent(&paths::token_file(), SystemTime::now())
}

/// Whether it is still so soon after the update: the first program of a later version made `token`.
fn recent(token: &Path, now: SystemTime) -> bool {
    let Ok(made) = fs::metadata(token).and_then(|file| file.modified()) else { return false };
    // Either way: a clock that is set right may put it a little ahead.
    now.duration_since(made).unwrap_or_else(|ahead| ahead.duration()) < TAKEN_FOR
}

/// Whether what has the port is a server of the hub's own, by its log: each has written there, as it
/// started, its port and its process, and keeps the port for as long as it runs. Asked once
/// connected to the port: a server that runs now had it then.
pub fn server_has(port: u16) -> bool {
    /// The ones found, so that whoever keeps asking doesn't read the logs each time.
    static FOUND: Mutex<BTreeMap<u16, Seen>> = Mutex::new(BTreeMap::new());
    if lock(&FOUND).get(&port).is_some_and(Seen::runs) {
        return true;
    }
    let found = server_in(&paths::log_dir(), port);
    let Some(server) = found.filter(Seen::runs) else { return false };
    lock(&FOUND).insert(port, server);
    true
}

/// The server that wrote in one of these logs that it had started on the port, if it still runs.
fn server_in(logs: &Path, port: u16) -> Option<Seen> {
    let logs = fs::read_dir(logs).ok()?.flatten().filter(|entry| entry.path().extension().is_some_and(|ending| ending == "log"));
    logs.filter_map(|log| fs::read(log.path()).ok())
        .find_map(|text| String::from_utf8_lossy(&text).lines().rev().filter_map(|line| started_on(line, port)).find_map(|(at, pid)| that_wrote(at, pid)))
}

/// When a server started on the port, and its process id, if that is what this line of a log says.
fn started_on(line: &str, port: u16) -> Option<(&str, u32)> {
    let (at, said) = line.split_once("  ")?;
    let (_version, rest) = said.strip_prefix("Server ")?.split_once(' ')?;
    let pid = rest.strip_prefix(&format!("started on 127.0.0.1:{port} (pid "))?.strip_suffix(')')?;
    Some((at, pid.parse().ok()?))
}

/// The hub's program that has this process id, if it is the one that wrote a line `at` that time:
/// one that began later has the id of another that has ended.
fn that_wrote(at: &str, pid: u32) -> Option<Seen> {
    /// How much later than it wrote the system may say that it began: in whole seconds, and by a
    /// clock that may have been set right since.
    const APART: u64 = 2;
    let seen = Seen::now(pid)?;
    let program = proc::running(pid)?;
    let before = program.started_at > 0 && timefmt::utc(program.started_at.saturating_sub(APART)).as_str() <= at;
    (before && program.name.starts_with("crafthub")).then_some(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    /// Whatever the version: these are the lines of 0.7.0 to 1.3.0.
    #[test]
    fn a_servers_first_line_says_its_port_and_its_process() {
        let line = "2026-12-25 00:03:34.753Z  Server 1.3.0 started on 127.0.0.1:7801 (pid 8096)";
        assert_eq!(started_on(line, 7801), Some(("2026-12-25 00:03:34.753Z", 8096)));
        assert_eq!(started_on(line, 780), None);
        assert_eq!(started_on(line, 7802), None);
        for other in [
            "2026-12-25 00:03:34.753Z  Session 1 connected (Server 1.3.0 started on 127.0.0.1:7801 (pid 8096))",
            "2026-12-25 00:03:34.753Z  [w1] Server 1.3.0 started on 127.0.0.1:7801 (pid 8096)",
            "2026-12-25 00:03:34.753Z  Server 1.3.0 started on 127.0.0.1:7801 (pid 8096) again",
            "2026-12-25 00:03:34.753Z  Not started: the server on port 7801 (pid 8096) already serves photocraft",
            "Server 1.3.0 started on 127.0.0.1:7801 (pid 8096)",
        ] {
            assert_eq!(started_on(other, 7801), None, "{other}");
        }
    }

    /// This test program is named after the library, as the hub's program is.
    #[test]
    fn a_server_is_told_by_its_log_while_it_runs() {
        let me = std::process::id();
        let logs = Folder::new("earlier-server");
        let write = |name: &str, lines: &[(&str, u16, u32)]| {
            let text: String = lines.iter().map(|(at, port, pid)| format!("{at}  Server 1.3.0 started on 127.0.0.1:{port} (pid {pid})\n")).collect();
            fs::write(logs.join(name), text + "2026-12-25 00:00:00.000Z  Something else\n").unwrap();
        };
        let now = timefmt::stamp();
        // Of a process that isn't there: no system gives out this number.
        write("photocraft.log", &[(&now, 7801, me), (&now, 7801, u32::MAX - 1)]);
        assert_eq!(server_in(&logs, 7801), Seen::now(me));
        assert_eq!(server_in(&logs, 7802), None, "another port");
        // Set aside, as a long log is.
        write("figcraft.old.log", &[(&now, 7805, me)]);
        assert_eq!(server_in(&logs, 7805), Seen::now(me));
        // Written before this process began, so by another that had its number.
        write("photocraft.log", &[("2020-01-01 00:00:00.000Z", 7801, me)]);
        assert_eq!(server_in(&logs, 7801), None);
        assert_eq!(server_in(&logs.join("nowhere"), 7801), None);
    }

    /// Another program that has a server's old number, and began before the line was written.
    #[test]
    fn a_program_that_isnt_the_hubs_is_no_server() {
        let (program, args) = if cfg!(windows) { ("ping", ["-n", "60", "127.0.0.1"].as_slice()) } else { ("sleep", ["60"].as_slice()) };
        let mut other = std::process::Command::new(program).args(args).stdout(std::process::Stdio::null()).spawn().unwrap();
        let found = that_wrote(&timefmt::stamp(), other.id());
        let runs = Seen::now(other.id()).is_some();
        let _ = other.kill();
        let _ = other.wait();
        assert_eq!((runs, found), (true, None));
    }

    #[test]
    fn what_the_earlier_programs_present_is_taken_for_two_weeks() {
        let dir = Folder::new("earlier-token");
        let file = dir.join("access-token");
        assert!(!recent(&file, SystemTime::now()), "no later version has run");
        fs::write(&file, "").unwrap();
        let made = fs::metadata(&file).unwrap().modified().unwrap();
        let day = Duration::from_secs(24 * 60 * 60);
        assert!(recent(&file, made) && recent(&file, made + 13 * day) && recent(&file, made - Duration::from_secs(5)));
        assert!(!recent(&file, made + 15 * day) && !recent(&file, made - 15 * day));
    }
}
