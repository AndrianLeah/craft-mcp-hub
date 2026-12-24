use super::Running;
use std::ffi::c_void;

const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_VM_READ: u32 = 0x0010;
const SYNCHRONIZE: u32 = 0x0010_0000;
/// What a wait answers when the process hasn't ended.
const WAIT_TIMEOUT: u32 = 258;

#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
    size: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota_peak_paged_pool: usize,
    quota_paged_pool: usize,
    quota_peak_non_paged_pool: usize,
    quota_non_paged_pool: usize,
    pagefile: usize,
    peak_pagefile: usize,
}

const TH32CS_SNAPPROCESS: u32 = 2;

/// One program of a snapshot of all that run (`PROCESSENTRY32W`).
#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    default_heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file_name: [u16; 260],
}

extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn TerminateProcess(process: *mut c_void, exit_code: u32) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut MemoryCounters, size: u32) -> i32;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn GetProcessTimes(process: *mut c_void, creation: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

pub fn is_running(file_name: &str) -> bool {
    let wanted = file_name.to_lowercase();
    let mut entry = ProcessEntry {
        size: std::mem::size_of::<ProcessEntry>() as u32,
        usage: 0,
        pid: 0,
        default_heap: 0,
        module: 0,
        threads: 0,
        parent: 0,
        priority: 0,
        flags: 0,
        file_name: [0; 260],
    };
    // SAFETY: plain values and a pointer to a live local that says its own size; the snapshot is
    // ours and closed before returning.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        // INVALID_HANDLE_VALUE.
        if snapshot as isize == -1 {
            return false;
        }
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        let mut found = false;
        while more && !found {
            let length = entry.file_name.iter().position(|unit| *unit == 0).unwrap_or(entry.file_name.len());
            // One with no thread has ended, and is only still held open by another program.
            found = entry.threads > 0 && String::from_utf16_lossy(&entry.file_name[..length]).to_lowercase() == wanted;
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}

pub fn start_mark(pid: u32) -> Option<u64> {
    // SAFETY: the handle is ours and closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mark = mark_of(handle);
        CloseHandle(handle);
        mark
    }
}

/// When a process started, while it runs.
///
/// # Safety
/// `process` is a handle that may query the process and wait for it.
unsafe fn mark_of(process: *mut c_void) -> Option<u64> {
    let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
    // An ended process can still be opened for as long as anyone holds a handle of it.
    let runs = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
    let known = runs && GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) != 0;
    known.then_some(creation)
}

/// Ends the process with this number, if it is the one that started then.
pub fn end(pid: u32, started: u64) {
    // SAFETY: the handle is ours and closed before returning. It stays the same process's, also
    // when its number is given to another.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return;
        }
        if mark_of(handle) == Some(started) {
            TerminateProcess(handle, 1);
        }
        CloseHandle(handle);
    }
}

pub fn running(pid: u32) -> Option<Running> {
    // SAFETY: plain values and pointers to live locals of the sizes given; the handle is ours
    // and closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters = MemoryCounters { size: std::mem::size_of::<MemoryCounters>() as u32, ..MemoryCounters::default() };
        let memory = if K32GetProcessMemoryInfo(handle, &mut counters, counters.size) != 0 { counters.working_set as u64 } else { 0 };
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let name = if QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) != 0 {
            let path = String::from_utf16_lossy(&path[..length as usize]);
            path.rsplit(['\\', '/']).next().unwrap_or_default().to_string()
        } else {
            String::new()
        };
        let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
        // Hundreds of nanoseconds since 1601.
        let started_at = if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0 {
            (creation / 10_000_000).saturating_sub(11_644_473_600)
        } else {
            0
        };
        CloseHandle(handle);
        Some(Running { pid, name, memory, started_at })
    }
}
