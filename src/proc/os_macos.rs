use super::{is_name_of, Running};
use std::ffi::{c_void, CStr};

/// The status of a process that has ended and only waits for its parent to take note of it
/// (`SZOMB` in sys/proc.h).
const ENDED: u32 = 5;

fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
    // SAFETY: a zeroed plain struct, filled by the system up to the size given.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        (libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast::<c_void>(), size) == size).then_some(info)
    }
}

/// The name of its program. The system keeps 31 bytes of it here, and 15 in `pbi_comm`.
fn name_of(bsd: &libc::proc_bsdinfo) -> Vec<u8> {
    bsd.pbi_name.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect()
}

/// Every process there is.
fn all() -> impl Iterator<Item = u32> {
    let mut pids = vec![0 as libc::pid_t; 4096];
    // SAFETY: a buffer of the size given, which the system fills with process ids.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), (pids.len() * std::mem::size_of::<libc::pid_t>()) as i32) };
    pids.truncate(count.max(0) as usize);
    pids.into_iter().filter(|pid| *pid > 0).map(|pid| pid as u32)
}

/// Among this user's programs: the system says nothing of the others' here.
pub fn is_running(file_name: &str) -> bool {
    all().filter_map(bsd_info).any(|bsd| bsd.pbi_status != ENDED && is_name_of(&name_of(&bsd), file_name, bsd.pbi_name.len() - 1))
}

pub fn group_members(group: u32) -> Vec<u32> {
    all().filter(|pid| bsd_info(*pid).is_some_and(|info| info.pbi_pgid == group)).collect()
}

pub fn boot_id() -> Option<String> {
    let mut id = [0u8; 64];
    let mut size = id.len();
    // SAFETY: a buffer of the size given, which the system fills with a text and its end.
    let done = unsafe { libc::sysctlbyname(c"kern.bootsessionuuid".as_ptr(), id.as_mut_ptr().cast::<c_void>(), &mut size, std::ptr::null_mut(), 0) } == 0;
    let id = CStr::from_bytes_until_nul(&id).ok()?.to_str().ok()?;
    (done && !id.is_empty()).then(|| id.to_string())
}

pub fn start_mark(pid: u32) -> Option<u64> {
    let bsd = bsd_info(pid).filter(|bsd| bsd.pbi_status != ENDED)?;
    Some(bsd.pbi_start_tvsec * 1_000_000 + bsd.pbi_start_tvusec)
}

pub fn running(pid: u32) -> Option<Running> {
    let bsd = bsd_info(pid)?;
    // SAFETY: as in bsd_info.
    let memory = unsafe {
        let mut task: libc::proc_taskinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
        if libc::proc_pidinfo(pid as i32, libc::PROC_PIDTASKINFO, 0, (&mut task as *mut libc::proc_taskinfo).cast::<c_void>(), size) == size {
            task.pti_resident_size
        } else {
            0
        }
    };
    let name = String::from_utf8_lossy(&name_of(&bsd)).into_owned();
    Some(Running { pid, name, memory, started_at: bsd.pbi_start_tvsec })
}
