//! Access lists, which say on Windows who may use a file or a folder.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

const OWNER_SECURITY_INFORMATION: u32 = 1;
const DACL_SECURITY_INFORMATION: u32 = 4;
/// The list is the file's own, and nothing its folder is opened to is added to it. The other: it is.
const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
const UNPROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x2000_0000;
const SE_FILE_OBJECT: u32 = 1;
const TOKEN_QUERY: u32 = 8;
const TOKEN_USER: u32 = 1;

#[link(name = "advapi32")]
extern "system" {
    fn GetFileSecurityW(file: *const u16, information: u32, descriptor: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn SetFileSecurityW(file: *const u16, information: u32, descriptor: *const c_void) -> i32;
    fn SetNamedSecurityInfoW(
        name: *mut u16,
        kind: u32,
        information: u32,
        owner: *const c_void,
        group: *const c_void,
        dacl: *const c_void,
        sacl: *const c_void,
    ) -> u32;
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(token: *mut c_void, class: u32, information: *mut c_void, size: u32, needed: *mut u32) -> i32;
}

extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// What the system keeps of who owns the file and who may use it, as asked for.
fn descriptor(path: &Path, information: u32) -> io::Result<Vec<u32>> {
    let path = wide(path);
    let mut needed = 0;
    // SAFETY: a NUL-terminated string and a buffer of the size given, both alive for the call;
    // the first call only asks for the size. The buffer is of `u32`, as the structure is.
    unsafe {
        GetFileSecurityW(path.as_ptr(), information, ptr::null_mut(), 0, &mut needed);
        let mut kept = vec![0u32; (needed as usize).div_ceil(4)];
        if kept.is_empty() || GetFileSecurityW(path.as_ptr(), information, kept.as_mut_ptr().cast(), needed, &mut needed) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(kept)
    }
}

/// Gives the new file `to` the access list of `from`, in the same folder. One like every new
/// file's there is left as it is: some network folders let nobody set one, and some disks have none.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let list = |path| descriptor(path, DACL_SECURITY_INFORMATION).ok();
    let Some(wanted) = list(from).filter(|wanted| list(to).as_ref() != Some(wanted)) else { return Ok(()) };
    // SAFETY: as in `descriptor`; the structure is one the system gave.
    match unsafe { SetFileSecurityW(wide(to).as_ptr(), DACL_SECURITY_INFORMATION, wanted.as_ptr().cast()) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A user or a group, by the number the system gives it (its SID).
type Who = Vec<u8>;

/// Windows itself.
const SYSTEM: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0, 0];
const EVERYBODY: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
/// Whoever makes a file in the folder, and whoever owns the file: no one else than the others here.
const CREATOR: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0];
const OWNER: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0];

/// Everything there is to do with a file.
const ALL: u32 = 0x001F_01FF;
/// The same, as a folder may say it for what is made in it.
const GENERIC_ALL: u32 = 0x1000_0000;
/// Reading a file and running it.
const RUN: u32 = 0x0012_00A9;
/// Saying who may use it.
const WRITE_DAC: u32 = 0x0004_0000;

/// One that a file is open to, and what they may do with it.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    who: Who,
    may: u32,
}

impl Entry {
    fn may(&self, what: u32) -> bool {
        self.may & what == what || self.may & GENERIC_ALL != 0
    }
}

/// Whose a file is, and those it is open to.
#[derive(Debug)]
struct Access {
    owner: Who,
    open_to: Vec<Entry>,
}

impl Access {
    fn of(path: &Path) -> io::Result<Access> {
        let kept = descriptor(path, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION)?;
        let bytes: Vec<u8> = kept.iter().flat_map(|part| part.to_ne_bytes()).collect();
        Access::read(&bytes).ok_or_else(|| io::Error::other("its access list can't be read"))
    }

    /// Reads a SECURITY_DESCRIPTOR whose parts are all in it, each where it says.
    fn read(bytes: &[u8]) -> Option<Access> {
        let short = |at: usize| Some(usize::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)));
        let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let owner = who(bytes.get(long(4)? as usize..)?)?;
        let list = long(16)? as usize;
        // No list at all: whoever comes may do anything.
        if list == 0 {
            return Some(Access { owner, open_to: vec![Entry { who: EVERYBODY.to_vec(), may: ALL }] });
        }
        let mut open_to = Vec::new();
        let mut at = list + 8;
        for _ in 0..short(list + 4)? {
            match bytes.get(at)? {
                // Lets in, also on a condition.
                0 | 9 => open_to.push(Entry { who: who(bytes.get(at + 8..)?)?, may: long(at + 4)? }),
                // Keeps out, also on a condition.
                1 | 10 => {}
                // Files have no others. Should one have, it is somebody's we don't know.
                _ => open_to.push(Entry { who: Who::new(), may: ALL }),
            }
            at += short(at + 2)?;
        }
        Some(Access { owner, open_to })
    }

    /// Whether the file is this user's, to say who may use it: made by them, or by a program that
    /// ran as an administrator, for them. Someone else running the hub, as a sandbox does, must
    /// never close the folder to the person it belongs to.
    fn belongs_to(&self, me: &Who) -> bool {
        let system = |who: &Who| [SYSTEM, ADMINISTRATORS].contains(&who.as_slice());
        let mut people = self.open_to.iter().filter(|entry| entry.may(WRITE_DAC) && !system(&entry.who)).map(|entry| &entry.who).peekable();
        self.owner == *me || (system(&self.owner) && (people.peek().is_none() || people.any(|who| who == me)))
    }

    /// Those it is open to who aren't `ours`.
    fn others<'a>(&'a self, ours: &'a [Who]) -> impl Iterator<Item = &'a Entry> {
        let known = |who: &Who| ours.contains(who) || [CREATOR, OWNER].contains(&who.as_slice());
        self.open_to.iter().filter(move |entry| !known(&entry.who))
    }
}

/// The user or group whose number `bytes` begin with.
fn who(bytes: &[u8]) -> Option<Who> {
    bytes.get(..8 + 4 * usize::from(*bytes.get(1)?)).map(<[u8]>::to_vec)
}

/// The user this program runs as.
fn me() -> io::Result<Who> {
    let mut token = ptr::null_mut();
    // A pointer to the number, its attributes, and the number: at most 68 bytes.
    let mut user = [0u64; 16];
    let (size, mut needed) = (std::mem::size_of_val(&user) as u32, 0);
    // SAFETY: the process's own handle, which needs no closing; live locals of the sizes given; the
    // token is ours and closed before returning.
    let read = unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let read = GetTokenInformation(token, TOKEN_USER, user.as_mut_ptr().cast(), size, &mut needed);
        let failed = io::Error::last_os_error();
        CloseHandle(token);
        if read == 0 {
            Err(failed)
        } else {
            Ok(())
        }
    };
    read?;
    let start = user.as_ptr() as usize;
    let bytes: Vec<u8> = user.iter().flat_map(|part| part.to_ne_bytes()).collect();
    let pointer = usize::from_ne_bytes(bytes[..size_of::<usize>()].try_into().expect("as long as a pointer"));
    pointer.checked_sub(start).and_then(|at| who(bytes.get(at..)?)).ok_or_else(|| io::Error::other("this user has no number"))
}

/// An access list (an ACL) of these entries, passed on to what is in the folder when it is one.
fn list_of(entries: &[Entry], folder: bool) -> Vec<u32> {
    let mut bytes = vec![2, 0, 0, 0, entries.len() as u8, 0, 0, 0];
    for entry in entries {
        bytes.extend([0, if folder { 3 } else { 0 }]);
        bytes.extend((8 + entry.who.len() as u16).to_le_bytes());
        bytes.extend(entry.may.to_le_bytes());
        bytes.extend(&entry.who);
    }
    let size = (bytes.len() as u16).to_le_bytes();
    bytes[2..4].copy_from_slice(&size);
    bytes.as_chunks::<4>().0.iter().map(|part| u32::from_ne_bytes(*part)).collect()
}

/// Opens the file to `entries`: to them alone, or also to those its folder is open to. With an
/// `owner`, it becomes theirs. What is in a folder follows.
fn open_to(path: &Path, entries: &[Entry], alone: bool, owner: Option<&Who>) -> io::Result<()> {
    let list = list_of(entries, path.is_dir());
    let passed_on = if alone { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    let owned = if owner.is_some() { OWNER_SECURITY_INFORMATION } else { 0 };
    let owner = owner.map_or(ptr::null(), |owner| owner.as_ptr().cast());
    // SAFETY: a NUL-terminated string, a list and a number in the system's own form, all alive for
    // the call, which keeps none of them.
    let code = unsafe {
        let information = DACL_SECURITY_INFORMATION | passed_on | owned;
        SetNamedSecurityInfoW(wide(path).as_mut_ptr(), SE_FILE_OBJECT, information, owner, ptr::null(), list.as_ptr().cast(), ptr::null())
    };
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

/// Closes `top`, a folder with all that is in it, or a file, to all but this user, Windows and the
/// computer's administrators.
///
/// Whoever could run the hub's `programs` still can, and nothing more: they hold no secret, and
/// tell a sandbox to run them outside it.
pub fn close(top: &Path, programs: &Path) -> io::Result<()> {
    let me = me()?;
    let now = Access::of(top)?;
    if !now.belongs_to(&me) {
        return Err(io::Error::other("it is another user's"));
    }
    let ours = [me, SYSTEM.to_vec(), ADMINISTRATORS.to_vec()];
    let closing = Closing { runners: runners(programs, &ours), ours, programs };
    if now.others(&closing.ours).next().is_some() {
        let mut entries: Vec<Entry> = closing.ours.iter().map(|who| Entry { who: who.clone(), may: ALL }).collect();
        if top == programs {
            entries.extend(closing.runners.iter().cloned());
        } else if programs.starts_with(top) && !closing.runners.is_empty() {
            // Before the rest: another of the hub's programs, starting now too, would find them let
            // in no longer. Should it fail, it is told below.
            let _ = open_to(programs, &closing.runners, false, None);
        }
        open_to(top, &entries, true, None)?;
    }
    if top.is_dir() {
        closing.inside(top)
    } else {
        Ok(())
    }
}

/// Those other than us who may run what is in `programs`, as what they will be let do there.
fn runners(programs: &Path, ours: &[Who]) -> Vec<Entry> {
    let Ok(now) = Access::of(programs) else { return Vec::new() };
    let mut runners: Vec<Entry> = Vec::new();
    for entry in now.others(ours).filter(|entry| entry.may(RUN) && !entry.who.is_empty()) {
        let runner = Entry { who: entry.who.clone(), may: RUN };
        if !runners.contains(&runner) {
            runners.push(runner);
        }
    }
    runners
}

struct Closing<'a> {
    /// This user, Windows and the administrators.
    ours: [Who; 3],
    programs: &'a Path,
    runners: Vec<Entry>,
}

impl Closing<'_> {
    /// Closes what is in a folder that is closed: what was opened by itself, or is another user's,
    /// who could open it again. Goes on past what it can't close, and says the first reason.
    fn inside(&self, folder: &Path) -> io::Result<()> {
        let mut outcome = Ok(());
        for entry in fs::read_dir(folder)?.flatten() {
            // What a link leads to is not in the folder.
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            let mut closed = self.one(&path);
            if kind.is_dir() {
                closed = closed.and(self.inside(&path));
            }
            // A file being written is there for a moment only.
            outcome = outcome.and(closed.or_else(|why| if path.exists() { Err(why) } else { Ok(()) }));
        }
        outcome
    }

    fn one(&self, path: &Path) -> io::Result<()> {
        let now = Access::of(path)?;
        let owner = (!self.ours.contains(&now.owner)).then_some(&self.ours[0]);
        let others: Vec<&Entry> = now.others(&self.ours).collect();
        let (right, entries) = if path == self.programs {
            let only_run = others.iter().all(|other| self.runners.contains(other));
            (only_run && self.runners.iter().all(|runner| others.contains(&runner)), self.runners.as_slice())
        } else if path.starts_with(self.programs) {
            (others.iter().all(|other| self.runners.contains(other)), [].as_slice())
        } else {
            (others.is_empty(), [].as_slice())
        };
        if right && owner.is_none() {
            Ok(())
        } else {
            open_to(path, entries, false, owner)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{access_list as list, icacls, link_to, Folder, GUESTS};

    /// Who the list lets in: `SY`, `BA`, `BG`, or a user's number.
    fn let_in(path: &Path) -> Vec<String> {
        let list = list(path);
        let mut who: Vec<String> = list
            .split('(')
            .filter(|entry| entry.starts_with("A;"))
            .map(|entry| entry.split(')').next().unwrap().rsplit(';').next().unwrap().to_string())
            .collect();
        who.sort();
        who.dedup();
        who
    }

    /// This user, Windows (`SY`) and the computer's administrators (`BA`), and nobody else.
    fn assert_closed(path: &Path) {
        let said = crate::proc::run(Path::new("whoami"), &["/user", "/fo", "csv", "/nh"]).stdout;
        let me = said.trim().rsplit(',').next().unwrap().trim_matches('"');
        // The computer's first administrator has a short name of its own.
        let me = if me.ends_with("-500") { "LA" } else { me };
        assert_eq!(let_in(path), ["BA", me, "SY"], "{}: {}", path.display(), list(path));
    }

    /// A hub's folder as a sandbox leaves it: opened to others, and with it all that is in it.
    fn opened(name: &str) -> (Folder, Vec<std::path::PathBuf>) {
        let home = Folder::new(name);
        fs::create_dir_all(home.join("logs")).unwrap();
        fs::create_dir_all(home.join("bin")).unwrap();
        let files = ["access-token", "logs/fake.log", "bin/crafthub.exe"].map(|file| home.join(file));
        files.iter().for_each(|file| fs::write(file, "x").unwrap());
        icacls(&home, &["/grant", &format!("{GUESTS}:(OI)(CI)(M)")]);
        assert!(files.iter().all(|file| list(file).contains(";;;BG)")), "the test's own work");
        (home, files.to_vec())
    }

    #[test]
    fn a_folder_opened_to_others_is_closed_with_all_that_is_in_it() {
        let (home, files) = opened("access-opened");
        close(&home, &home.join("bin")).unwrap();
        for path in [&*home, &files[0], &home.join("logs"), &files[1]] {
            assert_closed(path);
        }
        // Also to what the folder around it is opened to later.
        assert!(list(&home).starts_with("D:P"), "{}", list(&home));
        let later = home.join("logs").join("later.log");
        fs::write(&later, "x").unwrap();
        assert_closed(&later);
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), "x");
    }

    /// The programs hold no secret. One that a sandbox could no longer start couldn't say that it
    /// must be run outside it.
    #[test]
    fn who_could_run_the_programs_still_can_but_not_change_them() {
        let (home, files) = opened("access-programs");
        let programs = home.join("bin");
        for _ in 0..2 {
            close(&home, &programs).unwrap();
            assert!(list(&programs).contains("(A;OICI;0x1200a9;;;BG)"), "{}", list(&programs));
            assert!(list(&files[2]).contains("(A;ID;0x1200a9;;;BG)"), "{}", list(&files[2]));
            assert_eq!(list(&programs).matches(";BG)").count(), 1);
        }
        // Nobody is let in who wasn't.
        let (home, _) = opened("access-programs-closed");
        let programs = home.join("bin");
        icacls(&programs, &["/inheritance:d"]);
        icacls(&programs, &["/remove:g", GUESTS]);
        close(&home, &programs).unwrap();
        assert!(!list(&programs).contains(";BG)"), "{}", list(&programs));
    }

    #[test]
    fn a_secret_is_closed_also_in_a_folder_that_is_not() {
        let (home, _) = opened("access-secret");
        let secret = home.join("a-new-token");
        crate::files::write_private(&secret, b"x").unwrap();
        assert_closed(&secret);
        assert_eq!(fs::read_to_string(&secret).unwrap(), "x");
    }

    #[test]
    fn a_file_opened_by_itself_is_closed() {
        let (home, files) = opened("access-one-file");
        close(&home, &home.join("bin")).unwrap();
        icacls(&files[0], &["/grant", &format!("{GUESTS}:(R)")]);
        icacls(&files[2], &["/grant", &format!("{GUESTS}:(M)")]);
        close(&home, &home.join("bin")).unwrap();
        assert_closed(&files[0]);
        assert!(!list(&files[2]).contains("(A;;"), "{}", list(&files[2]));
    }

    /// Another user's file, as a sandbox leaves in the folder, is taken over: they could open it
    /// again. Only an administrator can give a file away, so here it was this user's before too.
    #[test]
    fn a_file_is_taken_over_as_it_is_closed() {
        let (home, files) = opened("access-owner");
        close(&home, &home.join("bin")).unwrap();
        let me = me().unwrap();
        open_to(&files[0], &[], false, Some(&me)).unwrap();
        assert_eq!(Access::of(&files[0]).unwrap().owner, me);
        assert_closed(&files[0]);
    }

    /// A sandbox can run the hub on the person's own folder.
    #[test]
    fn only_the_user_a_folder_belongs_to_closes_it() {
        let person = me().unwrap();
        let sandbox = EVERYBODY.to_vec();
        let folder = |owner: &[u8], who: &Who, may| Access { owner: owner.to_vec(), open_to: vec![Entry { who: who.clone(), may }] };
        let change = 0x0013_01BF;
        assert!(folder(&person, &person, ALL).belongs_to(&person));
        assert!(!folder(&person, &sandbox, change).belongs_to(&sandbox));
        // Made by an administrator's installer.
        assert!(folder(ADMINISTRATORS, &person, ALL).belongs_to(&person));
        // By a person who is one, or whose computer asks nothing: with no word of them.
        assert!(folder(ADMINISTRATORS, &ADMINISTRATORS.to_vec(), ALL).belongs_to(&person));
        let mut both = folder(ADMINISTRATORS, &person, ALL);
        both.open_to.push(Entry { who: sandbox.clone(), may: change });
        assert!(both.belongs_to(&person) && !both.belongs_to(&sandbox));
    }

    #[test]
    fn what_is_closed_already_stays_as_it_is() {
        let (home, files) = opened("access-closed");
        close(&home, &home.join("bin")).unwrap();
        let me = std::env::var("USERNAME").unwrap();
        // Someone may keep a file even from the administrators.
        icacls(&files[1], &["/inheritance:r", "/grant:r", &format!("{me}:F")]);
        let before = [&*home, &files[0], &files[1], &files[2]].map(list);
        close(&home, &home.join("bin")).unwrap();
        assert_eq!([&*home, &files[0], &files[1], &files[2]].map(list), before);
    }

    /// A hub's folder moved to another disk, with a link to it where it was.
    #[test]
    fn a_folder_that_a_link_leads_to_is_closed_where_it_is() {
        let (home, files) = opened("access-moved");
        let base = Folder::new("access-moved-link");
        let link = base.join(".crafthub");
        link_to(&link, &home);
        super::super::close_at(&link, &link.join("bin")).unwrap();
        for path in [&*home, &files[0], &home.join("logs"), &files[1]] {
            assert_closed(path);
        }
        assert!(list(&home.join("bin")).contains("(A;OICI;0x1200a9;;;BG)"), "{}", list(&home.join("bin")));
    }

    /// Settings kept in a folder of one's own, with a link to it, are not the hub's to close.
    #[test]
    fn what_a_link_leads_to_is_left_alone() {
        let (home, _) = opened("access-link");
        let elsewhere = Folder::new("access-elsewhere");
        fs::write(elsewhere.join("mine.txt"), "x").unwrap();
        icacls(&elsewhere, &["/grant", &format!("{GUESTS}:(OI)(CI)(M)")]);
        let before = [&*elsewhere, &elsewhere.join("mine.txt")].map(list);
        link_to(&home.join("lang"), &elsewhere);
        // Only some may make a link to a file: administrators, and who has set Windows for it.
        let _ = std::os::windows::fs::symlink_file(elsewhere.join("mine.txt"), home.join("config.toml"));
        close(&home, &home.join("bin")).unwrap();
        assert_eq!([&*elsewhere, &elsewhere.join("mine.txt")].map(list), before);
        assert_closed(&home.join("access-token"));
    }
}
