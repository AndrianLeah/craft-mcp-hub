//! An app as the hub sees it: where it is, what it may use, and the commands that start its engine and
//! its window.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Official,
    Community,
    /// Added by the user: a fork or a build the catalog doesn't know.
    Custom,
}

#[derive(Debug, Clone)]
pub struct App {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub origin: Origin,
    pub color: [u8; 3],
    /// How to run the app's command-line tool; `None` when the app isn't installed.
    pub cli: Option<Vec<String>>,
    /// The desktop app is installed but its command-line tool isn't, and the hub can fetch it (macOS,
    /// where the ArtCraft launcher installs only the desktop app).
    pub fetchable: bool,
    pub profile: Profile,
    /// Whether the tool has the agent link, once asked (see [`App::agent_link`]).
    pub(super) agent_link: OnceLock<bool>,
    /// The port of the app's server: the configured one, else the default it would get.
    pub port: u16,
    /// Whether the app has been added to the hub.
    pub configured: bool,
    /// How long its engine may sit with no session before the server stops it; `None` never.
    pub idle_stop: Option<Duration>,
    /// How long its engine may go without a request while sessions stay connected.
    pub quiet_stop: Option<Duration>,
    /// The folders chosen for the engine; `None` or an empty list for any file.
    pub(super) roots: Option<Vec<String>>,
    /// For an engine that saves into one folder only: the one chosen, if any.
    pub(super) save_root: Option<String>,
    /// For an app's live server (`<app>-live`): the desktop app it drives.
    pub live: Option<Live>,
}

/// The files an app's engine may use, as they were chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The folders it is kept to, and everything in them; none for any file.
    pub folders: Vec<String>,
    /// For any file: the engine has no file access without folders, so it is given every drive
    /// of the computer instead, or one drive when it takes one folder only.
    pub every_drive: bool,
    /// That one drive: the home folder's.
    pub drive: Option<String>,
    /// For an engine that saves into one folder only: that folder.
    pub save: Option<String>,
}

impl Files {
    pub fn any(&self) -> bool {
        self.folders.is_empty()
    }

    /// In a few words: "any file you can open", "only D:\Photos".
    pub fn describe(&self) -> String {
        let what = match self.folders.as_slice() {
            [] if self.every_drive => match &self.drive {
                Some(drive) => format!("any file on {drive}"),
                None => "any file on this computer's drives".to_string(),
            },
            [] => "any file you can open".to_string(),
            folders => format!("only {}", folders.join(", ")),
        };
        match &self.save {
            Some(save) if self.folders.len() != 1 => format!("{what}; it saves only into {save}"),
            _ => what,
        }
    }
}

/// What an app's live server drives: the desktop app, open on the person's screen.
#[derive(Debug, Clone)]
pub struct Live {
    /// The app this is the live server of.
    pub base: String,
    /// That app's name.
    pub base_name: String,
    /// The port the hub gave out for the desktop app's control server.
    pub control: u16,
    /// How to start the desktop app; `None` when it wasn't found.
    pub desktop: Option<Vec<String>>,
    pub reach: Reach,
}

/// How an app's command-line tool reaches the open desktop app.
#[derive(Debug, Clone, PartialEq)]
pub enum Reach {
    /// The hub opens the app with its control server on the control port, which the tool attaches
    /// to in this way.
    ControlPort(LiveProfile),
    /// The agent link: the tool finds a window that accepts agents by itself, so the app is opened
    /// plainly. The window says that it does in the app's settings, in one of these folders.
    AgentLink(Vec<PathBuf>),
}

impl Live {
    /// How the tool attaches to the control port, for one that does.
    fn attach(&self) -> Option<&LiveProfile> {
        match &self.reach {
            Reach::ControlPort(attach) => Some(attach),
            Reach::AgentLink(_) => None,
        }
    }
}

impl App {
    pub fn installed(&self) -> bool {
        self.cli.is_some()
    }

    /// Whether the app can be turned on: installed, or its tool can be fetched first.
    pub fn available(&self) -> bool {
        self.installed() || self.fetchable
    }

    /// Whether the engine can be told which folders it may read and write. For a live server: the
    /// desktop app, when the hub opens it; or the tool with the agent link that needs them.
    pub fn confinable(&self) -> bool {
        !self.profile.root_flags.is_empty() && self.live.as_ref().is_none_or(|live| live.attach().map_or(self.profile.root_required, |attach| attach.roots))
    }

    /// [`App::can_go_live`] as far as it is known without running the app's tool; `None` when its
    /// help has to be read first (see [`read_tools`]).
    pub fn known_to_go_live(&self) -> Option<bool> {
        if self.live.is_some() || self.profile.live.is_some() || !self.installed() {
            return Some(self.live.is_none() && self.profile.live.is_some());
        }
        let known = self.agent_link.get().copied().or_else(|| profiles::known_agent_link(self.cli.as_deref()?))?;
        Some(*self.agent_link.get_or_init(|| known))
    }

    /// The app whose settings this server uses: the app itself, or the one this is the live server of.
    pub fn base_id(&self) -> &str {
        self.live.as_ref().map_or(&self.id, |live| &live.base)
    }

    /// That app's name.
    pub fn base_name(&self) -> &str {
        self.live.as_ref().map_or(&self.name, |live| &live.base_name)
    }

    /// Whether the app's tool can also drive its desktop app, through a live server.
    pub fn can_go_live(&self) -> bool {
        self.live.is_none() && self.drives_window()
    }

    /// Whether the tool has the agent link (see [`profiles::agent_link`]): its plain `mcp` works in
    /// the app's open window. Asked once for each app listed, and the first time for a version of
    /// the tool it runs it, which can take seconds: not for a window's drawing thread.
    pub fn agent_link(&self) -> bool {
        *self.agent_link.get_or_init(|| self.cli.as_deref().is_some_and(profiles::agent_link))
    }

    /// Whether the app's tool can drive its open window: with the agent link, or the profile's way.
    pub fn drives_window(&self) -> bool {
        self.profile.live.is_some() || self.agent_link()
    }

    /// The files the engine may use: `None` for an engine that can't be confined.
    ///
    /// Until folders are chosen it is any file, as when the app's tool runs on its own.
    pub fn files(&self) -> Option<Files> {
        if !self.confinable() {
            return None;
        }
        let profile = &self.profile;
        let mut folders = self.roots.clone().unwrap_or_default();
        if !profile.multi_root {
            folders.truncate(1);
        }
        let every_drive = folders.is_empty() && profile.root_required;
        let drive = (every_drive && !profile.multi_root).then(paths::home_drive);
        // An engine left free to use any file has no folder to save into.
        let save = (profile.single_write_root && (!folders.is_empty() || every_drive)).then(|| {
            let chosen = self.save_root.as_ref();
            match folders.first() {
                None => chosen.cloned().unwrap_or_else(paths::home_drive),
                // The one of the folders that was chosen, however it was written.
                Some(first) => chosen.and_then(|save| folders.iter().find(|folder| paths::same_path(folder, save))).unwrap_or(first).clone(),
            }
        });
        Some(Files { folders, every_drive, drive, save })
    }

    /// The folder options that are given every drive of the computer: for any file, an engine that
    /// has no file access without folders. An engine that saves into one folder is given that one.
    pub(super) fn every_drive_flags(&self) -> &[String] {
        let flags = self.profile.root_flags.as_slice();
        match self.files() {
            Some(files) if files.every_drive && files.drive.is_none() => &flags[..if files.save.is_some() { 1 } else { flags.len() }],
            _ => &[],
        }
    }

    /// The folders the engine is given, to read from and to write to: none for any file, unless
    /// it has no file access without folders.
    fn given_folders(&self) -> Option<(Vec<String>, Vec<String>)> {
        let files = self.files()?;
        let mut read = match files.folders {
            _ if files.every_drive => files.drive.map_or_else(paths::drives, |drive| vec![drive]),
            folders => folders,
        };
        let write = match &files.save {
            Some(save) => vec![save.clone()],
            None => read.clone(),
        };
        // What it saves, it may open again.
        for folder in &write {
            let covered = read.iter().any(|reading| Path::new(folder).starts_with(reading));
            if !covered && self.profile.multi_root {
                read.push(folder.clone());
            }
        }
        Some((read, write))
    }

    /// Every folder the engine is given, to read or to write; none for any file. They are its
    /// answer to `roots/list`.
    pub fn given_roots(&self) -> Vec<String> {
        let (mut folders, write) = self.given_folders().unwrap_or_default();
        for folder in write {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// The engine's folder options for the files it may use.
    fn root_args(&self) -> Vec<String> {
        let Some((read, write)) = self.given_folders() else { return Vec::new() };
        if read.is_empty() && write.is_empty() {
            // Any file: an engine that keeps to folders of its own is told not to.
            return self.profile.any_args.clone();
        }
        let given = |flag: &String, folders: Vec<String>| folders.into_iter().flat_map(|folder| [flag.clone(), folder]).collect::<Vec<_>>();
        match self.profile.root_flags.as_slice() {
            // One flag for both directions.
            [both] => given(both, self.given_roots()),
            // Always both directions: an engine given one kind of root has no access of the other kind.
            [reading, writing, ..] => [given(reading, read), given(writing, write)].concat(),
            [] => Vec::new(),
        }
    }

    /// The full command line of the app's windowless MCP engine; for a live server, the tool
    /// attached to the desktop app.
    pub fn engine_command(&self) -> Option<Vec<String>> {
        let cli = self.cli.as_ref()?;
        let mut command = cli.clone();
        let reach = self.live.as_ref().map(|live| &live.reach);
        if let Some(Reach::AgentLink(_)) = reach {
            // The hub opens the app when no window accepts agents, so the tool neither opens it nor
            // works without it. Some tools want the folders, and check that the window's agent
            // folders lie inside them; others would work without a window if given them.
            command.extend(self.profile.args.iter().filter(|arg| *arg != profiles::HEADLESS).cloned());
            command.extend(["--when-closed", "error"].map(String::from));
            if self.profile.root_required {
                command.extend(self.root_args());
            }
            return Some(command);
        }
        if let (Some(live), Some(Reach::ControlPort(attach))) = (&self.live, reach) {
            command.extend(attach.args_for(live.control));
            command.extend(self.token_args());
            return Some(command);
        }
        command.extend(self.profile.args.iter().cloned());
        // A tool with the agent link would send the calls to the app's open window, or open it,
        // once the person lets agents use the app: this server's engine is the windowless one.
        if self.agent_link() && !self.profile.args.iter().any(|arg| arg == profiles::HEADLESS) {
            command.push(profiles::HEADLESS.to_string());
        }
        command.extend(self.root_args());
        Some(command)
    }

    /// For a live server: how the hub opens the desktop app, with its control server on the
    /// control port and, when it takes them, the app's folders. `None` when it wasn't found.
    pub fn desktop_command(&self) -> Option<Vec<String>> {
        let live = self.live.as_ref()?;
        let mut command = live.desktop.clone()?;
        // A window started with a control port never accepts agents.
        let Some(attach) = live.attach() else { return Some(command) };
        command.extend(["--control".to_string(), live.control.to_string()]);
        if attach.roots {
            command.extend(self.root_args());
        }
        command.extend(self.token_args());
        Some(command)
    }

    /// What the engine and the desktop app are given in their environment: for an app whose
    /// control server starts only with a token there, the token, made the first time.
    pub fn control_env(&self) -> Vec<(String, String)> {
        match self.live.as_ref().and_then(Live::attach).and_then(|attach| attach.token_env.as_ref()) {
            Some(name) => live_token(self.base_id()).map(|token| vec![(name.clone(), token)]).unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// The control token's file, given to both the desktop app and the tool, for apps whose
    /// control server wants one.
    fn token_args(&self) -> Vec<String> {
        match self.live.as_ref().and_then(Live::attach).and_then(|attach| attach.token_file.as_ref()) {
            Some(flag) => vec![flag.clone(), live_token_file(self.base_id()).to_string_lossy().into_owned()],
            None => Vec::new(),
        }
    }

    /// The app's settings files that list its recent libraries.
    pub fn recent_files(&self) -> Vec<PathBuf> {
        let base = paths::app_config_dir();
        self.profile.settings.iter().flat_map(|folder| ["ui.json", "recent-catalogs.json"].map(|file| base.join(folder).join(file))).collect()
    }
}

/// Asks these apps' tools for the agent link, side by side: the ones whose help hasn't been read
/// yet are run for it. Asking an app after this is free.
pub fn read_tools(apps: &[App]) {
    thread::scope(|scope| {
        for app in apps.iter().filter(|app| app.agent_link.get().is_none()) {
            scope.spawn(|| app.agent_link());
        }
    });
}

pub(super) fn cli_exists(cli: &[String]) -> bool {
    cli.first().is_some_and(|program| Path::new(program).is_file() || paths::find_in_path(program).is_some())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// An app with its built-in profile, kept to these folders (`None`: none chosen).
    pub(crate) fn app_with(id: &str, roots: Option<Vec<String>>) -> App {
        App {
            id: id.into(),
            name: id.into(),
            tagline: String::new(),
            origin: Origin::Official,
            color: [0, 0, 0],
            cli: Some(vec![format!("{id}-cli")]),
            fetchable: false,
            profile: profiles::builtin(id).unwrap().clone(),
            agent_link: OnceLock::from(false),
            port: 7801,
            configured: true,
            idle_stop: None,
            quiet_stop: None,
            roots,
            save_root: None,
            live: None,
        }
    }

    fn two_folders() -> Option<Vec<String>> {
        Some(vec!["/photos".into(), "/more".into()])
    }

    /// Each folder after its flag.
    fn given(flag: &str, folders: &[String]) -> Vec<String> {
        folders.iter().flat_map(|folder| [flag.to_string(), folder.clone()]).collect()
    }

    #[test]
    fn engine_command_adds_profile_arguments_and_roots() {
        // An engine that takes several folders gets each of them, for reading and for writing.
        let mut vectorcraft = app_with("vectorcraft", two_folders());
        assert_eq!(
            vectorcraft.engine_command().unwrap(),
            [
                "vectorcraft-cli",
                "mcp",
                "--headless",
                "--automation-read-root",
                "/photos",
                "--automation-read-root",
                "/more",
                "--automation-write-root",
                "/photos",
                "--automation-write-root",
                "/more"
            ]
        );
        assert_eq!(vectorcraft.given_roots(), ["/photos", "/more"]);
        // Any file, chosen or not yet: no folder options, as when its tool runs on its own.
        for roots in [None, Some(Vec::new())] {
            vectorcraft.roots = roots;
            assert_eq!(vectorcraft.engine_command().unwrap(), ["vectorcraft-cli", "mcp", "--headless"]);
            assert!(vectorcraft.files().unwrap().any());
            assert_eq!(vectorcraft.files().unwrap().describe(), "any file you can open");
            assert!(vectorcraft.given_roots().is_empty());
        }
        // An engine that takes one folder gets the first.
        let mut wordcraft = app_with("wordcraft", two_folders());
        assert_eq!(wordcraft.engine_command().unwrap(), ["wordcraft-cli", "mcp", "--automation-read-root", "/photos", "--automation-write-root", "/photos"]);
        // A tool with the agent link is told to stay out of the app's window, once.
        (wordcraft.agent_link, vectorcraft.agent_link) = (OnceLock::from(true), OnceLock::from(true));
        assert_eq!(wordcraft.engine_command().unwrap()[..3], ["wordcraft-cli", "mcp", "--headless"]);
        assert_eq!(vectorcraft.engine_command().unwrap(), ["vectorcraft-cli", "mcp", "--headless"]);
        assert_eq!(wordcraft.files().unwrap().describe(), "only /photos");
        // An engine with no such option is left alone.
        let gridcraft = app_with("gridcraft", two_folders());
        assert_eq!(gridcraft.files(), None);
        assert_eq!(gridcraft.engine_command().unwrap(), ["gridcraft-cli", "mcp"]);
    }

    #[test]
    fn an_engine_that_needs_folders_gets_every_drive_for_any_file() {
        let drives = paths::drives();
        let figcraft = app_with("figcraft", None);
        assert!(figcraft.files().unwrap().every_drive);
        assert_eq!(figcraft.files().unwrap().describe(), "any file on this computer's drives");
        assert_eq!(figcraft.engine_command().unwrap()[2..], [given("--automation-read-root", &drives), given("--automation-write-root", &drives)].concat());

        // PhotoCraft reads from every drive and saves into one folder: the home folder's drive,
        // until another one is chosen.
        let mut photocraft = app_with("photocraft", None);
        let home = paths::home_drive();
        assert_eq!(photocraft.files().unwrap().save, Some(home.clone()));
        assert_eq!(
            photocraft.engine_command().unwrap()[2..],
            [given("--automation-read-root", &drives), given("--automation-write-root", std::slice::from_ref(&home))].concat()
        );
        photocraft.save_root = Some("/saved".into());
        assert_eq!(photocraft.engine_command().unwrap().last().map(String::as_str), Some("/saved"));
        assert!(photocraft.files().unwrap().describe().ends_with("it saves only into /saved"));

        // WordCraft takes one folder only: the home folder's drive.
        let wordcraft = app_with("wordcraft", None);
        assert_eq!(wordcraft.files().unwrap().describe(), format!("any file on {home}"));
        assert_eq!(wordcraft.engine_command().unwrap()[2..], ["--automation-read-root", &home, "--automation-write-root", &home]);
        assert_eq!(wordcraft.given_roots(), [home]);
    }

    #[test]
    fn an_engine_that_saves_into_one_folder_reads_from_all_of_them() {
        let mut photocraft = app_with("photocraft", two_folders());
        // Not one of the folders: the first one.
        photocraft.save_root = Some("/saved".into());
        assert_eq!(photocraft.files().unwrap().save.as_deref(), Some("/photos"));
        assert_eq!(
            photocraft.engine_command().unwrap()[2..],
            ["--automation-read-root", "/photos", "--automation-read-root", "/more", "--automation-write-root", "/photos"]
        );
        photocraft.save_root = Some("/more".into());
        assert_eq!(photocraft.engine_command().unwrap()[6..], ["--automation-write-root", "/more"]);
        assert_eq!(photocraft.files().unwrap().describe(), "only /photos, /more; it saves only into /more");
        // With one folder, saving there goes without saying.
        photocraft.roots = Some(vec!["/photos".into()]);
        assert_eq!(photocraft.files().unwrap().describe(), "only /photos");
    }

    #[test]
    fn an_engine_with_one_folder_flag_gets_it_once_per_folder() {
        let mut solidcraft = app_with("solidcraft", Some(vec!["/designs".into(), "/parts".into()]));
        assert_eq!(solidcraft.engine_command().unwrap(), ["solidcraft-cli", "mcp", "--headless", "--allow-path", "/designs", "--allow-path", "/parts"]);
        // Any file: it is told to leave the folders it keeps to without any.
        solidcraft.roots = None;
        assert_eq!(solidcraft.engine_command().unwrap(), ["solidcraft-cli", "mcp", "--headless", "--allow-any-path"]);
        assert!(solidcraft.given_roots().is_empty());
    }

    /// FigCraft's live server, as the hub resolves it, with its desktop app at `/apps/figcraft`.
    pub(crate) fn figcraft_live(roots: Option<Vec<String>>) -> App {
        let base = app_with("figcraft", roots);
        App {
            id: "figcraft-live".into(),
            name: "FigCraft Live".into(),
            port: 7905,
            live: Some(Live {
                base: "figcraft".into(),
                base_name: "FigCraft".into(),
                control: 7705,
                desktop: Some(vec!["/apps/figcraft".into()]),
                reach: Reach::ControlPort(base.profile.live.clone().unwrap()),
            }),
            ..base
        }
    }

    #[test]
    fn a_live_server_with_the_agent_link_works_in_the_window() {
        let mut live = figcraft_live(Some(vec!["/design".into()]));
        live.live.as_mut().unwrap().reach = Reach::AgentLink(vec!["/settings/FigCraft".into()]);
        // The tool finds the window itself, and neither opens the app nor works without it. FigCraft
        // wants the folders, and checks the window's agent folders against them.
        assert_eq!(
            live.engine_command().unwrap(),
            ["figcraft-cli", "mcp", "--when-closed", "error", "--automation-read-root", "/design", "--automation-write-root", "/design"]
        );
        // A window started with a control port never accepts agents: the app is opened plainly.
        assert_eq!(live.desktop_command().unwrap(), ["/apps/figcraft"]);
        assert!(live.confinable());

        // Nor the control token, which the window keeps for itself.
        let mut photocraft = live.clone();
        photocraft.profile = profiles::builtin("photocraft").unwrap().clone();
        assert_eq!(photocraft.desktop_command().unwrap(), ["/apps/figcraft"]);
        assert!(photocraft.control_env().is_empty());
        assert!(!photocraft.engine_command().unwrap().iter().any(|arg| arg.contains("token")));

        // A tool whose folders mean working without a window isn't given any, nor `--headless`.
        let mut vectorcraft = live.clone();
        vectorcraft.profile = profiles::builtin("vectorcraft").unwrap().clone();
        assert_eq!(vectorcraft.engine_command().unwrap(), ["figcraft-cli", "mcp", "--when-closed", "error"]);
        assert!(!vectorcraft.confinable());
    }

    #[test]
    fn a_live_server_attaches_to_the_app_it_opens_with_the_folders() {
        let live = figcraft_live(Some(vec!["/design".into()]));
        assert_eq!(live.base_id(), "figcraft");
        assert!(!live.can_go_live());
        // The tool attaches on the control port, and is not given the folders: it would refuse them.
        assert_eq!(live.engine_command().unwrap(), ["figcraft-cli", "mcp", "--attach", "7705"]);
        // The desktop app is, as it enforces them in this mode.
        assert_eq!(
            live.desktop_command().unwrap(),
            ["/apps/figcraft", "--control", "7705", "--automation-read-root", "/design", "--automation-write-root", "/design"]
        );
        // Any file: FigCraft takes no file at all without folders, so it is opened with every drive.
        let drives = paths::drives();
        assert_eq!(
            figcraft_live(Some(Vec::new())).desktop_command().unwrap()[3..],
            [given("--automation-read-root", &drives), given("--automation-write-root", &drives)].concat()
        );

        // A desktop app with no folder option can't be confined: the files column says so.
        let mut wordcraft = figcraft_live(Some(vec!["/docs".into()]));
        wordcraft.profile = profiles::builtin("wordcraft").unwrap().clone();
        wordcraft.live.as_mut().unwrap().reach = Reach::ControlPort(wordcraft.profile.live.clone().unwrap());
        assert!(!wordcraft.confinable());
        assert_eq!(wordcraft.files(), None);
        assert_eq!(wordcraft.desktop_command().unwrap(), ["/apps/figcraft", "--control", "7705"]);

        // No desktop app found: the server can't open it, but attaches to one opened by hand.
        let mut missing = figcraft_live(None);
        missing.live.as_mut().unwrap().desktop = None;
        assert_eq!(missing.desktop_command(), None);
        assert!(missing.engine_command().is_some());
    }

    #[test]
    fn a_live_server_shares_the_control_token_with_its_app() {
        let mut photocraft = figcraft_live(Some(vec!["/photos".into()]));
        photocraft.profile = profiles::builtin("photocraft").unwrap().clone();
        let live = photocraft.live.as_mut().unwrap();
        live.base = "photocraft".into();
        live.reach = Reach::ControlPort(photocraft.profile.live.clone().unwrap());
        let token = live_token_file("photocraft").to_string_lossy().into_owned();
        let engine = photocraft.engine_command().unwrap();
        assert_eq!(engine[1..], ["mcp", "--bridge", "127.0.0.1:7705", "--control-token-file", token.as_str()]);
        let desktop = photocraft.desktop_command().unwrap();
        assert!(desktop.ends_with(&["--control-token-file".to_string(), token.clone()]), "{desktop:?}");
    }
}
