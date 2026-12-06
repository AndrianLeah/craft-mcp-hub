//! Engines a server leaves running when it ends without stopping them: killed hard, or crashed.
//!
//! On Windows they can't outlive it: they run in jobs that the system ends with the server. On
//! Unix nothing ends them. An engine normally exits once its input closes, which happens when the
//! server goes, but one that doesn't, and whatever an engine started, would run on, holding memory
//! and, on macOS, keeping its app from being updated. So each server notes the engines it starts
//! (each leads a process group of its own, under its own process id), and the next server for the
//! app ends the groups still running that a noted engine's program is in.

#[cfg(unix)]
mod unix {
    use crate::{files, paths, proc};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    /// One server writes its file from several threads (its private engines start and end on
    /// their own).
    static FILE: Mutex<()> = Mutex::new(());

    fn file(app: &str) -> PathBuf {
        paths::hub_home().join("run").join(format!("{app}.engines"))
    }

    /// The engines noted, as (process id, program).
    fn read(file: &Path) -> Vec<(u32, String)> {
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let (pid, program) = line.split_once('\t')?;
                Some((pid.parse().ok()?, program.to_string()))
            })
            .collect()
    }

    fn write(file: &Path, engines: &[(u32, String)]) {
        if engines.is_empty() {
            let _ = std::fs::remove_file(file);
            return;
        }
        let text: String = engines.iter().map(|(pid, program)| format!("{pid}\t{program}\n")).collect();
        let _ = files::write_atomic(file, text.as_bytes());
    }

    pub fn note(app: &str, pid: u32, program: &str) {
        let _one_at_a_time = FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let file = file(app);
        let mut engines = read(&file);
        engines.retain(|(noted, _)| *noted != pid);
        engines.push((pid, program.to_string()));
        write(&file, &engines);
    }

    pub fn forget(app: &str, pid: u32) {
        let _one_at_a_time = FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let file = file(app);
        let mut engines = read(&file);
        engines.retain(|(noted, _)| *noted != pid);
        write(&file, &engines);
    }

    pub fn end_left(app: &str) -> Vec<u32> {
        let _one_at_a_time = FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let file = file(app);
        let engines = read(&file);
        if engines.is_empty() {
            return Vec::new();
        }
        // Every process with its group and command line, once.
        let listed = proc::run_for(Path::new("ps"), &["-A", "-o", "pgid=,command="], Duration::from_secs(10));
        let rows: Vec<(u32, &str)> = listed
            .stdout
            .lines()
            .filter_map(|line| {
                let line = line.trim_start();
                let (group, command) = line.split_once(char::is_whitespace)?;
                Some((group.parse().ok()?, command.trim_start()))
            })
            .collect();
        let mut ended = Vec::new();
        for (group, program) in engines {
            // The group is still there and still ours: a noted engine's program runs in it. (A
            // number reused by another program's group is left alone.)
            if rows.iter().any(|(in_group, command)| *in_group == group && command.starts_with(program.as_str())) {
                // SAFETY: plain values.
                unsafe {
                    libc::kill(-(group as libc::pid_t), libc::SIGKILL);
                }
                ended.push(group);
            }
        }
        let _ = std::fs::remove_file(&file);
        ended
    }
}

/// Notes an engine a server has started: its process id, which is its process group's, and its
/// program.
pub fn note(app: &str, pid: u32, program: &str) {
    #[cfg(unix)]
    unix::note(app, pid, program);
    #[cfg(not(unix))]
    let _ = (app, pid, program);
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
