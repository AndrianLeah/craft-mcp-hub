use super::Running;

pub fn group_members(_group: u32) -> Vec<u32> {
    Vec::new()
}

pub fn boot_id() -> Option<String> {
    None
}

pub fn start_mark(_pid: u32) -> Option<u64> {
    None
}

pub fn running(_pid: u32) -> Option<Running> {
    None
}
