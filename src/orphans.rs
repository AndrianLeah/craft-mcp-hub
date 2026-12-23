//! Engines a server leaves running when it ends without stopping them: killed hard, or crashed.
//!
//! On Windows they can't outlive it: they run in jobs that the system ends with the server. On
//! Unix an engine normally exits once its input closes, which happens when the server goes (Linux
//! ends it then in any case), but one that doesn't, and whatever an engine started, would run on,
//! holding memory and, on macOS, keeping its app from being updated. So each server notes the
//! engines it starts (each leads a process group of its own, under its own process id), and the
//! next server for the app ends the groups of theirs that still run.

/// An engine a server has started, with what tells its process group from another that has its
/// number later.
#[cfg(any(unix, test))]
#[derive(Debug, Clone, PartialEq)]
struct Noted {
    /// The engine's process id, and its group's.
    group: u32,
    /// The engine's `proc::start_mark`; 0 for one that ended at once.
    started: u64,
    /// The session it was started in, its server's: its group stays there.
    session: u32,
    /// The run of the system it was started in: after a restart, the numbers begin again.
    boot: String,
}

#[cfg(any(unix, test))]
impl Noted {
    fn read(line: &str) -> Option<Noted> {
        let mut fields = line.split('\t');
        let mut next = || fields.next();
        Some(Noted { group: next()?.parse().ok()?, started: next()?.parse().ok()?, session: next()?.parse().ok()?, boot: next()?.to_string() })
    }

    fn line(&self) -> String {
        format!("{}\t{}\t{}\t{}\n", self.group, self.started, self.session, self.boot)
    }

    /// Whether the group that has this number now is the engine's. A number isn't given out again
    /// while its group has anyone in it, so it is when the engine still leads it. When the engine
    /// has gone, the ones it started are in its session: another program's group is in another.
    /// `leader` is the start mark of the process with the number, if one runs, `session` that of
    /// the group's members.
    fn is(&self, boot: &str, leader: Option<u64>, session: u32) -> bool {
        self.boot == boot && self.session == session && leader.is_none_or(|started| started == self.started)
    }
}

#[cfg(unix)]
mod unix {
    use super::Noted;
    use crate::{files, paths, proc, sync};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// One server writes its file from several threads (its private engines start and end on
    /// their own).
    static FILE: Mutex<()> = Mutex::new(());

    fn file(app: &str) -> PathBuf {
        paths::run_dir().join(format!("{app}.engines"))
    }

    /// The engines noted. (An earlier version's lines, a process id and a program, say too little.)
    fn read(file: &Path) -> Vec<Noted> {
        std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(Noted::read).collect()
    }

    /// Has the file say `engine`, if it is given, and nothing else of the group `pid`.
    fn change(app: &str, pid: u32, engine: Option<Noted>) {
        let _one_at_a_time = sync::lock(&FILE);
        let file = file(app);
        let mut engines = read(&file);
        engines.retain(|noted| noted.group != pid);
        engines.extend(engine);
        if engines.is_empty() {
            let _ = std::fs::remove_file(file);
            return;
        }
        let text: String = engines.iter().map(Noted::line).collect();
        let _ = files::write_atomic(&file, text.as_bytes());
    }

    pub fn note(app: &str, pid: u32) {
        let (Some(session), Some(boot)) = (proc::session_of(pid), proc::boot_id()) else { return };
        change(app, pid, Some(Noted { group: pid, started: proc::start_mark(pid).unwrap_or(0), session, boot }));
    }

    pub fn forget(app: &str, pid: u32) {
        change(app, pid, None);
    }

    pub fn end_left(app: &str) -> Vec<u32> {
        let _one_at_a_time = sync::lock(&FILE);
        let file = file(app);
        let mut ended = Vec::new();
        let boot = proc::boot_id().unwrap_or_default();
        for noted in read(&file) {
            // One that has ended and waits for its parent to take note of it holds nothing.
            let running = proc::group_members(noted.group).into_iter().find(|pid| proc::start_mark(*pid).is_some());
            let Some(session) = running.and_then(proc::session_of) else { continue };
            if noted.is(&boot, proc::start_mark(noted.group), session) {
                // SAFETY: plain values.
                unsafe {
                    libc::kill(-(noted.group as libc::pid_t), libc::SIGKILL);
                }
                ended.push(noted.group);
            }
        }
        let _ = std::fs::remove_file(&file);
        ended
    }
}

/// Notes an engine a server has started: its process id, which is its process group's.
pub fn note(app: &str, pid: u32) {
    #[cfg(unix)]
    unix::note(app, pid);
    #[cfg(not(unix))]
    let _ = (app, pid);
}

/// The engine has ended, and what it started with it.
pub fn forget(app: &str, pid: u32) {
    #[cfg(unix)]
    unix::forget(app, pid);
    #[cfg(not(unix))]
    let _ = (app, pid);
}

/// Ends the engines the app's previous server left running, with everything they started. Asked
/// by a server that has just taken the app's port, so no other server of the app runs. Returns the
/// process groups it ended.
pub fn end_left(app: &str) -> Vec<u32> {
    #[cfg(unix)]
    return unix::end_left(app);
    #[cfg(not(unix))]
    {
        let _ = app;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_is_noted_in_a_line() {
        let noted = Noted { group: 412, started: 88_123, session: 400, boot: "3f1c-90".to_string() };
        assert_eq!(noted.line(), "412\t88123\t400\t3f1c-90\n");
        assert_eq!(Noted::read("412\t88123\t400\t3f1c-90"), Some(noted));
        assert_eq!(Noted::read("412\t/opt/fake/fake-cli"), None, "an earlier version's");
        assert_eq!(Noted::read(""), None);
    }

    #[test]
    fn only_the_engines_own_group_is_ended() {
        let noted = Noted { group: 412, started: 88_123, session: 400, boot: "now".to_string() };
        assert!(noted.is("now", Some(88_123), 400), "the engine, which stayed when its input closed");
        assert!(noted.is("now", None, 400), "a program it started, whatever it is");
        assert!(!noted.is("now", Some(90_000), 400), "another program has its number");
        assert!(!noted.is("now", None, 700), "what another group's leader left in it, such as a shell's");
        assert!(!noted.is("after a restart", None, 400), "the numbers began again");
        assert!(!noted.is("", None, 400), "nobody knows");
    }
}
