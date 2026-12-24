//! How an app's command-line tool is started as a windowless MCP engine.

use crate::proc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

const BUILTIN: &str = include_str!("../assets/profiles.toml");

/// First port given to an app that has no default of its own.
pub const FIRST_FREE_PORT: u16 = 7830;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default = "default_args")]
    pub args: Vec<String>,
    #[serde(default)]
    pub library: bool,
    #[serde(default)]
    pub settings: Vec<String>,
    /// The flags that each take a folder the engine may use: one for reading and one for writing,
    /// or one for both. Empty for an engine that can't be confined to folders.
    #[serde(default)]
    pub root_flags: Vec<String>,
    /// Whether those flags may be repeated, for several folders.
    #[serde(default)]
    pub multi_root: bool,
    /// Whether the engine writes into one folder only, even when it reads from several.
    #[serde(default)]
    pub single_write_root: bool,
    /// Whether the engine has no file access at all unless it is given a folder.
    #[serde(default)]
    pub root_required: bool,
    /// What lifts the limit an engine keeps to without folders, so it may use any file.
    #[serde(default)]
    pub any_args: Vec<String>,
    /// The arguments are not known: work them out from the tool's help when the app is added.
    #[serde(default)]
    pub probe: bool,
    /// How the tool drives the desktop app, open on the person's screen, instead of a windowless
    /// engine; `None` when it can't.
    #[serde(default)]
    pub live: Option<LiveProfile>,
}

/// How an app's command-line tool attaches to its desktop app, for the app's `<app>-live` server.
/// The hub opens the desktop app with `--control PORT`, and the tool reaches it on that port.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveProfile {
    /// What follows the tool, with `{port}` standing for the app's control port.
    pub args: Vec<String>,
    /// Whether the desktop app takes the same folder flags as the engine, so it can be opened
    /// with the app's folders. In this mode the tool refuses them: the app enforces its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub roots: bool,
    /// The flag that takes a file holding the control token, given to both the app and the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_file: Option<String>,
    /// The environment variable that holds the control token (64 hex characters the hub makes),
    /// given to both the app and the tool: an app whose control server starts only with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_env: Option<String>,
}

impl LiveProfile {
    /// The tool's arguments for an app listening on this control port.
    pub fn args_for(&self, port: u16) -> Vec<String> {
        self.args.iter().map(|arg| arg.replace("{port}", &port.to_string())).collect()
    }
}

fn default_args() -> Vec<String> {
    vec!["mcp".to_string()]
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            port: None,
            args: default_args(),
            library: false,
            settings: Vec::new(),
            root_flags: Vec::new(),
            multi_root: false,
            single_write_root: false,
            root_required: false,
            any_args: Vec::new(),
            probe: true,
            live: None,
        }
    }
}

/// How to start an app's tool, as it is kept in the settings: everything of a [`Profile`] but the
/// port and the settings folders, which are the app's own. What isn't set is the profile's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Start {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_flags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_root: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_write_root: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_required: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any_args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<LiveProfile>,
}

// Both ways name every field, so that one added to `Profile` doesn't compile until it is kept too.
impl Start {
    pub fn of(profile: &Profile) -> Start {
        let Profile { port: _, args, library, settings: _, root_flags, multi_root, single_write_root, root_required, any_args, probe: _, live } =
            profile.clone();
        Start {
            args: Some(args),
            library: Some(library),
            root_flags: Some(root_flags),
            multi_root: Some(multi_root),
            single_write_root: single_write_root.then_some(true),
            root_required: Some(root_required),
            any_args: (!any_args.is_empty()).then_some(any_args),
            attach: live,
        }
    }

    pub fn apply(self, profile: &mut Profile) {
        let Start { args, library, root_flags, multi_root, single_write_root, root_required, any_args, attach } = self;
        fn set<T>(kept: Option<T>, field: &mut T) {
            if let Some(kept) = kept {
                *field = kept;
            }
        }
        // With its arguments known, there is nothing left to work out from its help.
        profile.probe &= args.is_none();
        set(args, &mut profile.args);
        set(library, &mut profile.library);
        set(root_flags, &mut profile.root_flags);
        set(multi_root, &mut profile.multi_root);
        set(single_write_root, &mut profile.single_write_root);
        set(root_required, &mut profile.root_required);
        set(any_args, &mut profile.any_args);
        profile.live = attach.or(profile.live.take());
    }
}

fn all() -> &'static BTreeMap<String, Profile> {
    static ALL: OnceLock<BTreeMap<String, Profile>> = OnceLock::new();
    ALL.get_or_init(|| toml::from_str(BUILTIN).expect("assets/profiles.toml is valid"))
}

pub fn builtin(id: &str) -> Option<&'static Profile> {
    all().get(id)
}

/// The apps the hub knows how to start, each with a verified profile: the ones another can be
/// started like.
pub fn verified() -> impl Iterator<Item = (&'static str, &'static Profile)> {
    all().iter().filter(|(_, profile)| !profile.probe).map(|(id, profile)| (id.as_str(), profile))
}

/// The default ports of every known app, which a new app must not be given.
pub fn reserved_ports() -> Vec<u16> {
    all().values().filter_map(|p| p.port).collect()
}

/// Works out how to start a tool we have no profile for, from what its help says. `None` when
/// its help names no `mcp` command (a program that isn't such a tool, one that won't start, or
/// one that hangs): it couldn't run as an engine, and a profile made from nothing would be kept.
pub fn probe(cli: &[String]) -> Option<Profile> {
    let general = help(cli, &["--help"], HELP_WITHIN).text;
    if !lists_mcp(&general) {
        return None;
    }
    Some(from_help(&format!("{general}\n{}", help(cli, &["mcp", "--help"], HELP_WITHIN).text)))
}

/// How long a tool has to say its help when a person asked for it: as long as an engine has to start.
/// One just installed can be slow the first time it runs, as while an antivirus looks at it.
const HELP_WITHIN: Duration = Duration::from_secs(60);

/// How long it has when it is asked for [`agent_link`]. An app's server asks before it listens on
/// its port, and a chat waits 30 seconds for that.
const AGENT_LINK_WITHIN: Duration = Duration::from_secs(20);

/// Asks a tool for its help.
fn help(cli: &[String], ask: &[&str], within: Duration) -> proc::Output {
    let Some((program, prefix)) = cli.split_first() else { return proc::Output::default() };
    let args: Vec<&str> = prefix.iter().map(String::as_str).chain(ask.iter().copied()).collect();
    proc::run_for(Path::new(program), &args, within)
}

/// Whether a tool has an `mcp` command, which the hub needs to run it: its help lists one.
pub fn has_mcp(cli: &[String]) -> bool {
    lists_mcp(&help(cli, &["--help"], HELP_WITHIN).text)
}

fn lists_mcp(help: &str) -> bool {
    names(help, "mcp")
}

/// Whether the help names this command or flag, as a word of its own: `--connect-timeout` isn't
/// `--connect`.
fn names(help: &str, word: &str) -> bool {
    let between = |c: char| c.is_whitespace() || ",;:|=[](){}<>`'\"".contains(c);
    help.split(between).any(|one| one.trim_end_matches('.') == word)
}

/// The flag that keeps a tool with the agent link in its session without a window.
pub const HEADLESS: &str = "--headless";

/// Whether the tool has the Craft suite's agent link (December 2026): its plain `mcp` sends each
/// call to the app's open window while the person lets agents use the app, and works without a
/// window otherwise; `--headless` keeps it there. Its help names `--when-closed` and `--headless`.
/// The help is read once per version of the tool, which can take a while: see [`known_agent_link`].
pub fn agent_link(cli: &[String]) -> bool {
    let Some(program) = cli.first() else { return false };
    if let Some(known) = known_agent_link(cli) {
        return known;
    }
    // Some tools (LightCraft, MaterialCraft) refuse `mcp --help` and describe `mcp` in their help.
    // Both are asked at once, so that one that hangs is waited for once.
    let (mcp, general) = thread::scope(|scope| {
        let general = scope.spawn(|| help(cli, &["--help"], AGENT_LINK_WITHIN));
        (help(cli, &["mcp", "--help"], AGENT_LINK_WITHIN), general.join().expect("a tool is asked without panicking"))
    });
    let answer = said_of_agent_link(&[mcp, general]);
    match stamp_of(program) {
        Some(stamp) => help_cache::put(&crate::paths::tool_help_file(), &cli.join(" "), stamp, answer),
        None => answer.unwrap_or(false),
    }
}

/// What [`agent_link`] found for this version of the tool, without running it; `None` when its
/// help is still to be read.
pub fn known_agent_link(cli: &[String]) -> Option<bool> {
    help_cache::get(&crate::paths::tool_help_file(), &cli.join(" "), stamp_of(cli.first()?)?)
}

/// The stamp of a tool's program; one given by its name alone (`flatpak`) is the one on PATH.
fn stamp_of(program: &str) -> Option<crate::paths::FileStamp> {
    crate::paths::file_stamp(Path::new(program)).or_else(|| crate::paths::file_stamp(&crate::paths::find_in_path(program)?))
}

/// What a tool's helps say of the agent link; `None` when none of them could be read. One that ended
/// well with nothing said is one of those: on a busy computer its text may come too late.
fn said_of_agent_link(helps: &[proc::Output]) -> Option<bool> {
    let linked = helps.iter().any(|help| names_agent_link(&help.text));
    let read = helps.iter().any(|help| help.ok && !help.text.trim().is_empty());
    (linked || read).then_some(linked)
}

fn names_agent_link(help: &str) -> bool {
    names(help, "--when-closed") && names(help, HEADLESS)
}

/// What each tool's help said, kept in the hub's folder by the tool's command line and the stamp of
/// its program, so listing the apps doesn't run every tool. An answer is read again after a day,
/// for a program whose stamp doesn't follow the app's updates (`flatpak`), and a help that couldn't
/// be read after ten minutes.
mod help_cache {
    use crate::paths::{self, FileStamp};
    use crate::sync;
    use serde::{Deserialize, Serialize};
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
    const UNREAD_MAX_AGE: Duration = Duration::from_secs(10 * 60);
    /// Answers about tools that are gone (an app uninstalled, or moved) leave the file after this.
    const FORGOTTEN_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);

    #[derive(Serialize, Deserialize)]
    pub(super) struct Entry {
        pub(super) modified: (u64, u32),
        pub(super) len: u64,
        pub(super) checked: u64,
        pub(super) agent_link: bool,
        /// The help couldn't be read: `agent_link` is what it said before, or a guess.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub(super) unread: bool,
    }

    fn since_epoch(time: SystemTime) -> Duration {
        time.duration_since(UNIX_EPOCH).unwrap_or_default()
    }

    type Entries = BTreeMap<String, Entry>;

    /// The answers as they were last read or written, with the file's stamp then: the panel asks
    /// about every app, every other second. One that couldn't be written is remembered here.
    static READ: Mutex<Option<(PathBuf, Option<FileStamp>, Entries)>> = Mutex::new(None);

    pub(super) fn load(file: &Path) -> Entries {
        std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub(super) fn get(file: &Path, key: &str, (modified, len): FileStamp) -> Option<bool> {
        let now = paths::file_stamp(file);
        let mut read = sync::lock(&READ);
        if !read.as_ref().is_some_and(|(path, stamp, _)| path == file && *stamp == now) {
            *read = Some((file.to_path_buf(), now, load(file)));
        }
        let entry = read.as_ref()?.2.get(key)?;
        let modified = since_epoch(modified);
        let max_age = if entry.unread { UNREAD_MAX_AGE } else { MAX_AGE };
        let fresh = since_epoch(SystemTime::now()).as_secs().saturating_sub(entry.checked) < max_age.as_secs();
        (entry.modified == (modified.as_secs(), modified.subsec_nanos()) && entry.len == len && fresh).then_some(entry.agent_link)
    }

    /// Keeps what a tool's help said, and returns what counts from now on. A help that couldn't be
    /// read (`None`: a tool that hangs, crashes, or is held up by an antivirus right after an
    /// update) is asked again a few minutes later, and what it said the last time counts until
    /// then: an engine started without `--headless` meanwhile would work in the app's open window.
    pub(super) fn put(file: &Path, key: &str, (modified, len): FileStamp, answer: Option<bool>) -> bool {
        // One answer at a time: several tools' helps are read at once.
        let mut read = sync::lock(&READ);
        let mut entries = match read.take() {
            Some((path, stamp, entries)) if path == file && stamp == paths::file_stamp(file) => entries,
            _ => load(file),
        };
        let modified = since_epoch(modified);
        let checked = since_epoch(SystemTime::now()).as_secs();
        entries.retain(|_, entry| checked.saturating_sub(entry.checked) < FORGOTTEN_AFTER.as_secs());
        let agent_link = answer.or_else(|| entries.get(key).map(|known| known.agent_link)).unwrap_or(false);
        let unread = answer.is_none();
        entries.insert(key.to_string(), Entry { modified: (modified.as_secs(), modified.subsec_nanos()), len, checked, agent_link, unread });
        if let Ok(text) = serde_json::to_string_pretty(&entries) {
            // Only a cache: an answer that can't be kept is worked out again next time.
            let _ = crate::files::write_atomic(file, text.as_bytes());
        }
        *read = Some((file.to_path_buf(), paths::file_stamp(file), entries));
        agent_link
    }
}

fn from_help(help: &str) -> Profile {
    let mut profile = Profile { probe: false, ..Profile::default() };
    let takes = |flag: &str| names(help, flag);
    // Some tools look for the desktop app first unless told to run on their own.
    if takes(HEADLESS) {
        profile.args.push(HEADLESS.to_string());
    }
    profile.library = help.contains("--library DIR") || help.contains("--library <");
    if profile.library && takes("--compact") {
        profile.args.push("--compact".to_string());
    }
    if takes("--automation-read-root") && takes("--automation-write-root") {
        profile.root_flags = vec!["--automation-read-root".to_string(), "--automation-write-root".to_string()];
        // How the tools that take several folders say so.
        profile.multi_root = ["more than once", "Repeat either flag", "repeatable"].iter().any(|phrase| help.contains(phrase));
        // Or each flag says so for itself: PhotoCraft's reads from several folders, and writes to one.
        let repeats = |flag: &str| describes(help, flag).contains("repeat for more");
        if repeats("--automation-read-root") {
            profile.multi_root = true;
            profile.single_write_root = !repeats("--automation-write-root");
        }
        profile.root_required = help.contains("an omitted root denies");
    } else if takes("--allow-path") {
        // One flag for both directions, given once per folder. Without it the tool keeps to
        // folders of its own, and another flag lifts that.
        profile.root_flags = vec!["--allow-path".to_string()];
        profile.multi_root = true;
        if takes("--allow-any-path") {
            profile.any_args = vec!["--allow-any-path".to_string()];
        }
    }
    profile.live = live_from_help(help);
    profile
}

/// What the help says of a flag where it lists the options: from its line to the next empty one.
fn describes<'a>(help: &'a str, flag: &str) -> &'a str {
    let line = help.split_inclusive('\n').find(|line| line.trim_start().starts_with(flag));
    let Some(line) = line else { return "" };
    let from = &help[line.as_ptr() as usize - help.as_ptr() as usize..];
    from.split("\n\n").next().unwrap_or(from)
}

/// How a tool attaches to its running desktop app, from the way its help names the option. The
/// desktop app's own options are not known, so it is opened without folders.
fn live_from_help(help: &str) -> Option<LiveProfile> {
    let takes = |flag: &str| names(help, flag);
    let args = if takes("--attach") {
        vec!["mcp", "--attach", "{port}"]
    } else if takes("--bridge") {
        vec!["mcp", "--bridge", "127.0.0.1:{port}"]
    } else if takes("--connect") {
        vec!["mcp", "--connect", "127.0.0.1:{port}"]
    } else {
        return None;
    };
    let token_file = takes("--control-token-file").then(|| "--control-token-file".to_string());
    Some(LiveProfile { args: args.into_iter().map(String::from).collect(), roots: false, token_file, token_env: None })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_program_without_an_mcp_command_is_refused() {
        let cli: Vec<String> = if cfg!(windows) {
            vec!["cmd".into(), "/C".into(), "echo".into(), "usage: tool [--verbose]".into()]
        } else {
            vec!["sh".into(), "-c".into(), "echo usage: tool --verbose".into()]
        };
        assert!(probe(&cli).is_none());
    }

    /// A key written wrong in assets/profiles.toml would leave the app without what it says, such as
    /// the flags that keep its engine to its folders.
    #[test]
    fn every_key_of_a_built_in_profile_is_one_the_hub_knows() {
        assert!(toml::from_str::<Profile>("port = 7801\nmulti_rot = true").is_err());
        let written: BTreeMap<String, toml::Table> = toml::from_str(BUILTIN).unwrap();
        for (id, profile) in &written {
            // `live` is read from people's settings too, where a key of a newer hub stops nothing.
            let Some(live) = &builtin(id).unwrap().live else { continue };
            assert_eq!(toml::Value::try_from(live).unwrap(), profile["live"], "{id}");
        }
    }

    #[test]
    fn builtin_profiles_parse() {
        assert_eq!(builtin("vectorcraft").unwrap().args, ["mcp", "--headless"]);
        assert!(builtin("lightcraft").unwrap().library);
        assert_eq!(builtin("pdfcraft").unwrap().args, ["mcp"]);
        assert!(!builtin("pdfcraft").unwrap().probe);
        assert!(!builtin("filmcraft").unwrap().probe);
        let mut ports = reserved_ports();
        ports.sort_unstable();
        ports.dedup();
        assert_eq!(ports.len(), reserved_ports().len(), "default ports are unique");
    }

    #[test]
    fn probes_from_help_text() {
        let library = from_help("mcp [OPTIONS]\n  --compact  list only the helper tools\n  --library DIR  open a library");
        assert_eq!(library.args, ["mcp", "--compact"]);
        assert!(library.library);
        let vector = from_help("x-cli mcp [--connect ADDR | --headless]");
        assert_eq!(vector.args, ["mcp", "--headless"]);
        assert!(!vector.library);
        // The three ways the tools describe their folder options.
        let photo = from_help("--automation-read-root <DIR> --automation-write-root <DIR> Headless: each automation root grants that direction of file access; an omitted root denies it.");
        assert!(photo.root_flags.len() == 2 && photo.root_required && !photo.multi_root);
        let deck = from_help("mcp [--automation-read-root DIR]... [--automation-write-root DIR]... Repeat either flag to grant access to more folders");
        assert!(deck.root_flags.len() == 2 && deck.multi_root && !deck.root_required);
        let word = from_help("mcp [--automation-read-root DIR] [--automation-write-root DIR] a root left out grants none of its access.");
        assert!(word.root_flags.len() == 2 && !word.multi_root && !word.root_required);
        assert!(library.root_flags.is_empty());
        // One flag for both directions, and one that lifts the tool's own limit.
        let solid = from_help("solidcraft-cli mcp [--headless] [--allow-path DIR]... [--allow-any-path] [--require-allow-path]");
        assert_eq!((solid.root_flags, solid.multi_root, solid.root_required), (vec!["--allow-path".to_string()], true, false));
        assert_eq!(solid.any_args, ["--allow-any-path"]);
        assert!(library.any_args.is_empty() && deck.any_args.is_empty());
        assert_eq!(library.live, None);
        // `--connect` after the tool's own name: the desktop app is reached on its control port.
        assert_eq!(vector.live.unwrap().args_for(7702), ["mcp", "--connect", "127.0.0.1:7702"]);
    }

    /// PhotoCraft 0.24's help: a build of it is confined as it is.
    #[test]
    fn probes_a_tool_that_reads_from_several_folders_and_writes_to_one() {
        let help = "With --headless, it runs headless: each automation root grants that direction of file access; an omitted root denies it.

Usage: photocraft-cli mcp [OPTIONS]

Options:
      --automation-read-root <DIR>
          Ordered folders automation may read from; repeat for more roots (none without it)

      --automation-write-root <DIR>
          The folder automation may write to (none without it)

  -h, --help
          Print help";
        let photo = from_help(help);
        assert!(photo.multi_root && photo.single_write_root && photo.root_required, "{photo:?}");
        let both = from_help(&help.replace("The folder automation may write to", "Folders it may write to; repeat for more roots"));
        assert!(both.multi_root && !both.single_write_root, "{both:?}");
    }

    #[test]
    fn what_is_kept_of_how_a_tool_is_started_is_all_of_it() {
        for (id, profile) in verified() {
            let mut back = Profile { port: profile.port, settings: profile.settings.clone(), ..Profile::default() };
            Start::of(profile).apply(&mut back);
            assert_eq!(&back, profile, "{id}");
        }
        assert!(verified().any(|(_, profile)| profile.single_write_root));
    }

    #[test]
    fn probes_how_a_tool_attaches_to_its_app() {
        let attach = from_help(
            "Options:
      --attach <PORT>
          Attach to the app started with `x --control PORT`",
        );
        assert_eq!(attach.live.unwrap().args, ["mcp", "--attach", "{port}"]);
        let bridge = from_help(
            "--bridge <127.0.0.1:PORT>  Bridge to the app
--control-token-file <PATH>  A file holding the control token",
        );
        let bridge = bridge.live.unwrap();
        assert_eq!(bridge.args_for(9), ["mcp", "--bridge", "127.0.0.1:9"]);
        assert_eq!(bridge.token_file.as_deref(), Some("--control-token-file"));
        assert!(!bridge.roots, "the desktop app's own options are not known");
        let connect = from_help("x-cli mcp [--connect HOST:PORT | --author NAME]");
        assert_eq!(connect.live.unwrap().args, ["mcp", "--connect", "127.0.0.1:{port}"]);
        // A word that only contains the flag's name is not the flag.
        assert_eq!(from_help("--connect-timeout <S>  how long to wait").live, None);
        let near = from_help("--headless-gpu  --library DIR  --compact-view  --automation-read-roots DIR  --automation-write-roots DIR");
        assert_eq!((near.args, near.root_flags), (vec!["mcp".to_string()], Vec::new()));
        // Nor does it have to stand between spaces.
        for help in ["(--headless)", "It runs with --headless.", "Pass `--headless`: no window", "{--headless}", "\"--headless\";"] {
            assert_eq!(from_help(help).args, ["mcp", "--headless"], "{help}");
        }
    }

    #[test]
    fn knows_a_tool_with_the_agent_link_from_its_help() {
        // How the tools with it name the two options (FigCraft 0.21, WordCraft 0.21, VectorCraft
        // 0.26, LightCraft 0.23 and MaterialCraft 0.5).
        for help in [
            "Options:\n      --headless\n          Never use the open app\n      --when-closed <launch|headless|error>\n          While agents may use FigCraft but it is closed",
            "wordcraft-cli mcp [--automation-read-root DIR --automation-write-root DIR] [--headless]\n                    [--when-closed launch|headless|error] [--author NAME]",
            "vectorcraft-cli mcp [--headless] [--when-closed launch|headless|error] [--automation-read-root DIR]...",
            "        --headless        always work without a window\n        --when-closed launch|headless|error",
            "materialcraft-cli mcp [--headless] [--when-closed launch|headless|error] [--read-root <dir>] [--write-root <dir>]",
        ] {
            assert!(names_agent_link(help), "{help}");
        }
        // SolidCraft's `--headless` predates it, and the others reach the app with a port.
        for help in [
            "solidcraft-cli mcp [--headless] [--in design.sc|script.json] [--connect 127.0.0.1:PORT [--token T]]",
            "usage: deckcraft-cli mcp [--connect PORT] [--sample] [--automation-read-root DIR]...",
            "x-cli mcp [--when-closed-hint] [--headless-ish]",
            "",
        ] {
            assert!(!names_agent_link(help), "{help}");
        }
        assert!(!agent_link(&[]));
    }

    #[test]
    fn a_help_that_says_nothing_is_not_one_that_was_read() {
        let said = |ok: bool, text: &str| proc::Output { ok, stdout: String::new(), text: text.into() };
        let linked = "[--headless] [--when-closed launch|headless|error]";
        assert_eq!(said_of_agent_link(&[said(true, ""), said(true, "\n")]), None);
        assert_eq!(said_of_agent_link(&[said(false, "unknown option --help"), said(true, "")]), None);
        assert_eq!(said_of_agent_link(&[said(true, ""), said(true, "commands: mcp")]), Some(false));
        assert_eq!(said_of_agent_link(&[said(false, ""), said(false, linked)]), Some(true));
    }

    #[test]
    fn a_tools_help_is_read_again_for_another_version() {
        let dir = Folder::new("tool-help");
        let file = dir.join("tool-help.json");
        let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000);
        assert!(help_cache::put(&file, "figcraft-cli", (then, 100), Some(true)));
        assert_eq!(help_cache::get(&file, "figcraft-cli", (then, 100)), Some(true));
        // An update changes the program's size or time: its help is read again.
        assert_eq!(help_cache::get(&file, "figcraft-cli", (then, 101)), None);
        assert_eq!(help_cache::get(&file, "figcraft-cli", (then + std::time::Duration::from_micros(1), 100)), None);
        assert_eq!(help_cache::get(&file, "wordcraft-cli", (then, 100)), None);
        // So is an answer older than a day, for a program whose stamp doesn't follow the app's.
        let mut entries = help_cache::load(&file);
        entries.get_mut("figcraft-cli").unwrap().checked -= 25 * 60 * 60;
        std::fs::write(&file, serde_json::to_string(&entries).unwrap()).unwrap();
        assert_eq!(help_cache::get(&file, "figcraft-cli", (then, 100)), None);
        // One that can't be read right after an update still says what it said before it.
        assert!(help_cache::put(&file, "figcraft-cli", (then, 102), None));
        assert_eq!(help_cache::get(&file, "figcraft-cli", (then, 102)), Some(true));
        assert!(help_cache::put(&file, "figcraft-cli", (then, 103), None), "also the time after");
        // A help that couldn't be read counts for ten minutes only.
        assert!(!help_cache::put(&file, "hangs-cli", (then, 7), None), "nothing known, nothing assumed");
        assert_eq!(help_cache::get(&file, "hangs-cli", (then, 7)), Some(false));
        let mut entries = help_cache::load(&file);
        entries.get_mut("hangs-cli").unwrap().checked -= 11 * 60;
        std::fs::write(&file, serde_json::to_string(&entries).unwrap()).unwrap();
        assert_eq!(help_cache::get(&file, "hangs-cli", (then, 7)), None);
    }

    #[test]
    fn finds_the_mcp_command_in_help() {
        assert!(lists_mcp(
            "Usage: x-cli <COMMAND>

Commands:
  mcp     Serve MCP over stdio
  help"
        ));
        assert!(lists_mcp("usage: x-cli {open,mcp,export} ..."));
        assert!(!lists_mcp(
            "Usage: x-cli [OPTIONS] <FILE>
  --mcp-port is not a command"
        ));
        assert!(!lists_mcp(""));
    }

    #[test]
    fn knows_which_engines_take_folders() {
        for (app, several, required) in [
            ("photocraft", true, true),
            ("anicraft", true, true),
            ("figcraft", true, true),
            ("loopcraft", true, true),
            ("boxcraft", true, true),
            ("vectorcraft", true, false),
            ("deckcraft", true, false),
            ("designcraft", true, false),
            ("effectcraft", true, false),
            ("soundcraft", true, false),
            ("wordcraft", false, true),
            ("texturecraft", false, true),
            ("materialcraft", false, true),
            ("pdfcraft", false, false),
            ("cadcraft", false, false),
        ] {
            let profile = builtin(app).unwrap();
            assert_eq!(profile.root_flags, ["--automation-read-root", "--automation-write-root"], "{app}");
            assert_eq!((profile.multi_root, profile.root_required), (several, required), "{app}");
            // PhotoCraft, AniCraft and BoxCraft read from several folders but save into one.
            assert_eq!(profile.single_write_root, matches!(app, "photocraft" | "anicraft" | "boxcraft"), "{app}");
        }
        // MailCraft's one folder is for both directions, and without it the tool takes no file path.
        let mailcraft = builtin("mailcraft").unwrap();
        assert_eq!((mailcraft.root_flags.as_slice(), mailcraft.multi_root, mailcraft.root_required), (&["--files".to_string()][..], false, true));
        let solidcraft = builtin("solidcraft").unwrap();
        assert_eq!((solidcraft.root_flags.as_slice(), solidcraft.multi_root, solidcraft.probe), (&["--allow-path".to_string()][..], true, false));
        assert_eq!(solidcraft.any_args, ["--allow-any-path"]);
        let shapecraft = builtin("shapecraft").unwrap();
        assert_eq!((shapecraft.port, shapecraft.args.as_slice(), shapecraft.probe), (Some(7821), &["mcp".to_string()][..], false));
        for app in ["gridcraft", "lightcraft", "craft-anything", "shapecraft", "filmcraft", "stencilcraft", "notecraft"] {
            assert!(builtin(app).unwrap().root_flags.is_empty(), "{app}");
        }
    }

    #[test]
    fn knows_which_tools_drive_their_open_app() {
        let figcraft = builtin("figcraft").unwrap().live.clone().unwrap();
        assert_eq!(figcraft.args_for(7705), ["mcp", "--attach", "7705"]);
        assert!(figcraft.roots);
        let photocraft = builtin("photocraft").unwrap().live.clone().unwrap();
        assert_eq!(photocraft.args_for(7701), ["mcp", "--bridge", "127.0.0.1:7701"]);
        assert_eq!(photocraft.token_file.as_deref(), Some("--control-token-file"));
        // FilmCraft starts its control server only with a token in its environment, and its tool
        // brings the same one (checked against FilmCraft 0.21.0).
        let filmcraft = builtin("filmcraft").unwrap().live.clone().unwrap();
        assert_eq!(filmcraft.token_env.as_deref(), Some("FILMCRAFT_CONTROL_TOKEN"));
        let apps = [
            "deckcraft",
            "wordcraft",
            "solidcraft",
            "soundcraft",
            "filmcraft",
            "effectcraft",
            "designcraft",
            "cadcraft",
            "texturecraft",
            "materialcraft",
            "mailcraft",
            "stencilcraft",
            "notecraft",
        ];
        for (app, roots) in std::iter::once(("vectorcraft", true)).chain(apps.map(|app| (app, false))) {
            let live = builtin(app).unwrap().live.clone().unwrap_or_else(|| panic!("{app} has a live profile"));
            assert_eq!(live.roots, roots, "{app}");
            assert!(live.args.iter().any(|arg| arg.contains("{port}")), "{app}");
        }
        assert_eq!(builtin("cadcraft").unwrap().live.clone().unwrap().args_for(7716), ["mcp", "--connect", "127.0.0.1:7716", "--lazy"]);
        // StencilCraft's tool names the app's port as the app does, and NoteCraft's takes the port alone.
        assert_eq!(builtin("stencilcraft").unwrap().live.clone().unwrap().args_for(7722), ["mcp", "--control", "7722"]);
        assert_eq!(builtin("notecraft").unwrap().live.clone().unwrap().args_for(7723), ["mcp", "--connect", "7723"]);
        // Their tools' `mcp` can't attach to the app; AniCraft's and LoopCraft's want folders the hub doesn't give a live tool.
        for app in ["lightcraft", "pdfcraft", "gridcraft", "craft-anything", "anicraft", "loopcraft", "boxcraft"] {
            assert_eq!(builtin(app).unwrap().live, None, "{app}");
        }
    }
}
