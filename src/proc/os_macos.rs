use super::Running;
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

pub fn group_members(group: u32) -> Vec<u32> {
    let mut pids = vec![0 as libc::pid_t; 4096];
    // SAFETY: a buffer of the size given, which the system fills with process ids.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), (pids.len() * std::mem::size_of::<libc::pid_t>()) as i32) };
    pids.truncate(count.max(0) as usize);
    pids.into_iter().filter(|pid| *pid > 0).map(|pid| pid as u32).filter(|pid| bsd_info(*pid).is_some_and(|info| info.pbi_pgid == group)).collect()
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
    let name: String = bsd.pbi_name.iter().chain(bsd.pbi_comm.iter()).take_while(|c| **c != 0).map(|c| *c as u8 as char).collect();
    let name = if name.is_empty() { bsd.pbi_comm.iter().take_while(|c| **c != 0).map(|c| *c as u8 as char).collect() } else { name };
    Some(Running { pid, name, memory, started_at: bsd.pbi_start_tvsec })
}
