use super::Running;
use std::ffi::c_void;

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_VM_READ: u32 = 0x0010;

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

extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut MemoryCounters, size: u32) -> i32;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn GetProcessTimes(process: *mut c_void, creation: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

pub fn start_mark(pid: u32) -> Option<u64> {
    // SAFETY: plain values and pointers to live locals; the handle is ours and closed before
    // returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
        let known = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) != 0;
        CloseHandle(handle);
        known.then_some(creation)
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
