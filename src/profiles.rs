//! How an app's command-line tool is started as a windowless MCP engine.

use crate::proc;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

const BUILTIN: &str = include_str!("../assets/profiles.toml");

/// First port given to an app that has no default of its own.
pub const FIRST_FREE_PORT: u16 = 7830;

#[derive(Debug, Clone, PartialEq, Deserialize)]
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

fn all() -> &'static BTreeMap<String, Profile> {
    static ALL: OnceLock<BTreeMap<String, Profile>> = OnceLock::new();
    ALL.get_or_init(|| toml::from_str(BUILTIN).expect("assets/profiles.toml is valid"))
}

pub fn builtin(id: &str) -> Option<&'static Profile> {
    all().get(id)
}

/// The default ports of every known app, which a new app must not be given.
pub fn reserved_ports() -> Vec<u16> {
    all().values().filter_map(|p| p.port).collect()
}

/// Works out how to start a tool we have no profile for, from what its help says. Refused when
/// its help names no `mcp` command (a program that isn't such a tool, one that won't start, or
/// one that hangs): it couldn't run as an engine, and a profile made from nothing would be kept.
pub fn probe(cli: &[String]) -> Result<Profile, String> {
    let Some((program, prefix)) = cli.split_first() else { return Err("no program to start".to_string()) };
    let help = |extra: &[&str]| {
        let args: Vec<String> = prefix.iter().cloned().chain(extra.iter().map(|s| s.to_string())).collect();
        proc::run_for(Path::new(program), &args, std::time::Duration::from_secs(20)).text
    };
    let general = help(&["--help"]);
    if !lists_mcp(&general) {
        let name = Path::new(program).file_name().map_or_else(|| program.clone(), |name| name.to_string_lossy().into_owned());
        return Err(format!("{name}'s help lists no `mcp` command, so it can't run as an MCP engine. Is it the app's command-line tool?"));
    }
    Ok(from_help(&format!("{general}\n{}", help(&["mcp", "--help"]))))
}

/// Whether a tool has an `mcp` command, which the hub needs to run it: its help lists one.
pub fn has_mcp(cli: &[String]) -> bool {
    let Some((program, prefix)) = cli.split_first() else { return false };
    let args: Vec<String> = prefix.iter().cloned().chain(["--help".to_string()]).collect();
    lists_mcp(&proc::run(Path::new(program), &args).text)
}

fn lists_mcp(help: &str) -> bool {
    help.split(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | '[' | ']' | '{' | '}' | '(' | ')' | ':')).any(|word| word == "mcp")
}

fn from_help(help: &str) -> Profile {
    let mut profile = Profile { probe: false, ..Profile::default() };
    // Some tools look for the desktop app first unless told to run on their own.
    if help.contains("--headless") {
        profile.args.push("--headless".to_string());
    }
    profile.library = help.contains("--library DIR") || help.contains("--library <");
    if profile.library && help.contains("--compact") {
        profile.args.push("--compact".to_string());
    }
    if help.contains("--automation-read-root") && help.contains("--automation-write-root") {
        profile.root_flags = vec!["--automation-read-root".to_string(), "--automation-write-root".to_string()];
        // How the tools that take several folders say so.
        profile.multi_root = ["more than once", "Repeat either flag", "repeatable"].iter().any(|phrase| help.contains(phrase));
        profile.root_required = help.contains("an omitted root denies");
    } else if takes(help, "--allow-path") {
        // One flag for both directions, given once per folder. Without it the tool keeps to
        // folders of its own, and another flag lifts that.
        profile.root_flags = vec!["--allow-path".to_string()];
        profile.multi_root = true;
        if takes(help, "--allow-any-path") {
            profile.any_args = vec!["--allow-any-path".to_string()];
        }
    }
    profile.live = live_from_help(help);
    profile
}

/// Whether the help names this flag, as a word of its own.
fn takes(help: &str, flag: &str) -> bool {
    help.split(|c: char| c.is_whitespace() || matches!(c, '[' | ']' | '|' | ',' | '=')).any(|word| word == flag)
}

/// How a tool attaches to its running desktop app, from the way its help names the option. The
/// desktop app's own options are not known, so it is opened without folders.
fn live_from_help(help: &str) -> Option<LiveProfile> {
    let takes = |flag: &str| takes(help, flag);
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

    #[test]
    fn a_program_without_an_mcp_command_is_refused() {
        let cli: Vec<String> = if cfg!(windows) {
            vec!["cmd".into(), "/C".into(), "echo".into(), "usage: tool [--verbose]".into()]
        } else {
            vec!["sh".into(), "-c".into(), "echo usage: tool --verbose".into()]
        };
        let refused = probe(&cli).unwrap_err();
        assert!(refused.contains("lists no `mcp` command"), "{refused}");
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
            // PhotoCraft and AniCraft read from several folders but save into one.
            assert_eq!(profile.single_write_root, matches!(app, "photocraft" | "anicraft"), "{app}");
        }
        // MailCraft's one folder is for both directions, and without it the tool takes no file path.
        let mailcraft = builtin("mailcraft").unwrap();
        assert_eq!((mailcraft.root_flags.as_slice(), mailcraft.multi_root, mailcraft.root_required), (&["--files".to_string()][..], false, true));
        let solidcraft = builtin("solidcraft").unwrap();
        assert_eq!((solidcraft.root_flags.as_slice(), solidcraft.multi_root, solidcraft.probe), (&["--allow-path".to_string()][..], true, false));
        assert_eq!(solidcraft.any_args, ["--allow-any-path"]);
        let shapecraft = builtin("shapecraft").unwrap();
        assert_eq!((shapecraft.port, shapecraft.args.as_slice(), shapecraft.probe), (Some(7821), &["mcp".to_string()][..], false));
        for app in ["gridcraft", "lightcraft", "craft-anything", "shapecraft", "filmcraft"] {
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
        ];
        for (app, roots) in std::iter::once(("vectorcraft", true)).chain(apps.map(|app| (app, false))) {
            let live = builtin(app).unwrap().live.clone().unwrap_or_else(|| panic!("{app} has a live profile"));
            assert_eq!(live.roots, roots, "{app}");
            assert!(live.args.iter().any(|arg| arg.contains("{port}")), "{app}");
        }
        assert_eq!(builtin("cadcraft").unwrap().live.clone().unwrap().args_for(7716), ["mcp", "--connect", "127.0.0.1:7716", "--lazy"]);
        // Their tools' `mcp` can't attach to the app; AniCraft's wants folders the hub doesn't give a live tool.
        for app in ["lightcraft", "pdfcraft", "gridcraft", "craft-anything", "anicraft"] {
            assert_eq!(builtin(app).unwrap().live, None, "{app}");
        }
    }
}
