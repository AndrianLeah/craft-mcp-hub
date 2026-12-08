//! A Windows job that ends everything in it when its last handle closes.
use std::ffi::c_void;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::Child;

#[repr(C)]
#[derive(Default)]
struct BasicLimits {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    counts: [u64; 6],
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimits {
    basic: BasicLimits,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
const JOB_OBJECT_BASIC_PROCESS_ID_LIST: i32 = 3;

/// The ids of the processes in a job, as Windows lists them.
#[repr(C)]
struct IdList {
    assigned: u32,
    listed: u32,
    ids: [usize; 256],
}
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, length: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn TerminateJobObject(job: *mut c_void, exit_code: u32) -> i32;
    fn QueryInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    /// Lets every thread of a paused process run. Not in the documented API, but in every Windows
    /// since XP, and what tools such as Process Explorer use.
    fn NtResumeProcess(process: *mut c_void) -> i32;
}

/// Lets a process started paused (`CREATE_SUSPENDED`) run.
pub fn resume(child: &Child) -> io::Result<()> {
    // SAFETY: the child's own open process handle.
    let status = unsafe { NtResumeProcess(child.as_raw_handle().cast()) };
    if status < 0 {
        return Err(io::Error::other(format!("the program couldn't be resumed (NTSTATUS {status:#010x})")));
    }
    Ok(())
}

pub struct Job(*mut c_void);

// SAFETY: a job handle is a kernel handle, usable from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    /// A new job ending everything in it when it is let go, with the process in it (and every
    /// process it starts from now on).
    pub fn holding(child: &Child) -> io::Result<Job> {
        // SAFETY: each call takes plain values or a pointer to a live local; failures are
        // checked, and the handle is closed by Drop.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(handle);
            let mut limits = ExtendedLimits::default();
            limits.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = std::mem::size_of::<ExtendedLimits>() as u32;
            if SetInformationJobObject(handle, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, (&mut limits as *mut ExtendedLimits).cast(), size) == 0 {
                return Err(io::Error::last_os_error());
            }
            if AssignProcessToJobObject(handle, child.as_raw_handle().cast()) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }
    }

    /// The processes in the job now.
    pub fn members(&self) -> Vec<u32> {
        let mut list = IdList { assigned: 0, listed: 0, ids: [0; 256] };
        // SAFETY: our own open handle, and a pointer to a live local of the size given.
        let ok = unsafe {
            QueryInformationJobObject(
                self.0,
                JOB_OBJECT_BASIC_PROCESS_ID_LIST,
                (&mut list as *mut IdList).cast(),
                std::mem::size_of::<IdList>() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Vec::new();
        }
        list.ids.iter().take(list.listed as usize).map(|id| *id as u32).collect()
    }

    pub fn end(&self) {
        // SAFETY: our own open handle.
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: our own open handle, closed once; the system ends what is still in the job.
        unsafe {
            CloseHandle(self.0);
        }
    }
}
