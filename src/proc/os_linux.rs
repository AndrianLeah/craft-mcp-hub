use super::{is_name_of, Running};
use std::fs;

/// How much of a program's name the system keeps, in bytes (`TASK_COMM_LEN`, less its end).
const NAME_KEPT: usize = 15;

/// The fields of `/proc/<pid>/stat` after the program's name, which may hold spaces and
/// brackets of its own: the state is the first.
fn stat_fields(pid: u32) -> Option<Vec<String>> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    Some(stat[stat.rfind(')')? + 1..].split_whitespace().map(str::to_string).collect())
}

/// Whether a process has ended and only waits for its parent to take note of it.
fn ended(fields: &[String]) -> bool {
    fields.first().is_some_and(|state| state == "Z" || state == "X")
}

/// Every process there is.
fn all() -> impl Iterator<Item = u32> {
    fs::read_dir("/proc").into_iter().flatten().filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
}

pub fn is_running(file_name: &str) -> bool {
    let named = |pid: u32| fs::read(format!("/proc/{pid}/comm")).is_ok_and(|name| is_name_of(name.trim_ascii_end(), file_name, NAME_KEPT));
    all().any(|pid| named(pid) && start_mark(pid).is_some())
}

pub fn group_members(group: u32) -> Vec<u32> {
    all()
        // The process group is the third field after the name.
        .filter(|pid| stat_fields(*pid).is_some_and(|fields| fields.get(2).and_then(|g| g.parse::<u32>().ok()) == Some(group)))
        .collect()
}

pub fn boot_id() -> Option<String> {
    let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(id.trim().to_string()).filter(|id| !id.is_empty())
}

pub fn start_mark(pid: u32) -> Option<u64> {
    let fields = stat_fields(pid)?;
    if ended(&fields) {
        return None;
    }
    // The start, in clock ticks after the system started: the 20th field after the name.
    fields.get(19)?.parse().ok()
}

pub fn running(pid: u32) -> Option<Running> {
    let fields = stat_fields(pid)?;
    if ended(&fields) {
        return None;
    }
    // SAFETY: sysconf only reads system settings.
    let (page, ticks) = unsafe { (libc::sysconf(libc::_SC_PAGESIZE).max(1) as u64, libc::sysconf(libc::_SC_CLK_TCK).max(1) as u64) };
    let resident = fs::read_to_string(format!("/proc/{pid}/statm")).ok().and_then(|statm| statm.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0);
    let name = fs::read_to_string(format!("/proc/{pid}/comm")).map(|name| name.trim().to_string()).unwrap_or_default();
    // The start, in clock ticks after the system started (the 20th field after the name).
    let boot = fs::read_to_string("/proc/stat").ok().and_then(|stat| stat.lines().find_map(|line| line.strip_prefix("btime ")?.trim().parse::<u64>().ok()));
    let started_at = match (boot, fields.get(19).and_then(|ticks| ticks.parse::<u64>().ok())) {
        (Some(boot), Some(after)) => boot + after / ticks,
        _ => 0,
    };
    Some(Running { pid, name, memory: resident * page, started_at })
}
