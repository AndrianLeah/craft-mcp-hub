//! How an action went when it wasn't done in full: what was done all the same, and what didn't work.

use super::*;
use std::fmt;

/// Why an action wasn't done, or not all of it: it tries every step it can, and says which didn't
/// work. As text it is what the command line prints; the panel says it in its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionError {
    /// What was done all the same. `None`: the action failed.
    pub done: Option<Done>,
    /// What didn't work, in the order it was tried.
    pub problems: Vec<Problem>,
}

/// What an action did, though not all of it worked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// The app is on and its server runs, but some clients couldn't be given it.
    TurnedOn { app: String },
    /// Its server is stopped, but some clients may still have it.
    TurnedOff,
    /// The hub has forgotten it, but some clients may still have it, or its server wasn't surely
    /// `stopped`.
    Removed { id: String, stopped: bool },
    /// The setting is changed, but a server didn't start again with it.
    Changed,
    /// The client is given the apps from now on, but it couldn't be given those that are on.
    ClientOn,
    /// The client is given no more apps, but it may still have some, or the servers of apps that are
    /// in no other weren't all surely `stopped`.
    ClientOff { stopped: bool },
    /// The client goes by its new description, but the hub's servers may be where the old one said, or
    /// not yet where this one says.
    DescribedAnew { id: String },
    /// The hub has forgotten the client, which may still have the hub's servers.
    Forgotten { id: String },
}

/// One thing that didn't work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The hub knows no app by this id.
    Unknown(String),
    /// The hub knows no AI client by this id.
    UnknownClient(String),
    /// Something else is meant to have been added first: the app, or the live server, of this id.
    NotAdded {
        id: String,
        live: bool,
    },
    NotInstalled {
        app: String,
    },
    /// The app's command-line tool isn't found, and the hub has nowhere to fetch it from.
    NoTool {
        app: String,
    },
    /// The app's command-line tool isn't here, and couldn't be fetched.
    Fetch(FetchError),
    BadId(String),
    /// An app can't have an id that a live server would have.
    LiveId(String),
    /// This tool's help names no `mcp` command: the hub can't start it.
    NoEngine {
        tool: String,
    },
    /// The hub knows how to start this app, so it isn't started like another.
    OwnProfile {
        id: String,
    },
    /// How this app is started isn't known for sure, so no other can be started like it.
    NoProfile {
        like: String,
    },
    NoPort {
        id: String,
    },
    /// What has the app's port may be its server, which goes on then: see [`NoWord`].
    MayRun {
        app: String,
        port: u16,
        by: Stranger,
    },
    Port(PortConflict),
    /// As [`Problem::Port`], of the port the live server reaches the app's window on: moving the server
    /// to another doesn't help.
    ControlPort(PortConflict),
    /// No AI client is on.
    NoClient,
    /// These clients couldn't be given the app, or have it taken out, each with why.
    Clients(Vec<(&'static str, ClientError)>),
    /// The client that was asked for couldn't be given the apps, or have them taken out.
    Client(ClientError),
    /// The hub's servers couldn't be taken out of where the client's old description says they are.
    OldPlace(ClientError),
    /// The client can't be described like this, or be forgotten.
    Description(DescriptionError),
    /// The server is up, and its engine doesn't start: why, in its own words.
    EngineFailed {
        app: String,
        why: String,
    },
    /// The server didn't start, or isn't the one that answers.
    NoServer(StartError),
    /// The server that runs didn't answer as it should.
    Check(CheckError),
    /// The library its engine has open wasn't closed.
    Library(CloseError),
    NoFile(String),
    NoFolder(String),
    /// The hub doesn't look for apps in this folder, so it can't stop.
    NotLookedIn(String),
    /// The engine can't be kept to folders.
    AnyFile {
        app: String,
    },
    /// The engine takes one folder only.
    OneFolder {
        app: String,
    },
    /// The engine has no folder of its own to save into.
    SavesAnywhere {
        app: String,
    },
    /// The engine saves into one of these folders, and it was given another.
    SavesElsewhere {
        app: String,
        folders: Vec<String>,
    },
    /// The app's tool can't drive its window.
    NoLive {
        app: String,
        id: String,
    },
    /// The app's tool finds its window by itself, without a control port.
    NoControl {
        app: String,
        id: String,
    },
    /// The hub's settings couldn't be changed.
    Settings(SettingsError),
    /// The list of apps is the one there was.
    Catalog(UpdateError),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Problem::Unknown(id) => f.write_str(&unknown(id)),
            Problem::UnknownClient(id) => f.write_str(&unknown_client(id)),
            Problem::NotAdded { id, live: true } => write!(f, "{id} has not been set up yet: `crafthub on {id}`."),
            Problem::NotAdded { id, live: false } => write!(f, "{id} has not been added yet: `crafthub add {id}`."),
            Problem::NotInstalled { app } => write!(f, "{app} is not installed."),
            Problem::NoTool { app } => write!(
                f,
                "{app} is not installed (its command-line tool was not found). If it is somewhere unusual, as a portable app is, add its folder with `crafthub app-folders add <folder>`, or pass --cli <path>."
            ),
            Problem::Fetch(why) => why.fmt(f),
            Problem::BadId(id) => write!(f, "`{id}` can't be an app id: use lowercase letters, digits and dashes."),
            Problem::LiveId(id) => write!(
                f,
                "`{id}` can't be an app id: names ending in {LIVE_SUFFIX} are for the apps' live servers (`crafthub on <app>{LIVE_SUFFIX}`)."
            ),
            Problem::NoEngine { tool } => {
                write!(f, "{tool}'s help lists no `mcp` command, so it can't run as an MCP engine. Is it the app's command-line tool?")
            }
            Problem::OwnProfile { id } => write!(
                f,
                "The hub knows how to start {id}, so it can't be started like another app. A build of your own is added under an id of its own: `crafthub add my-{id} --cli <path> --like {id}`."
            ),
            Problem::NoProfile { like } => write!(f, "`{like}` has no verified profile to copy."),
            Problem::NoPort { id } => write!(f, "{id} has no port: `crafthub port {id} <port>` gives it one."),
            Problem::MayRun { app, port, by: Stranger::Silent } => {
                write!(f, "The {app} server may still run as it was: the program on port {port} does not answer.")
            }
            Problem::MayRun { app, port, by } => write!(f, "The {app} server may still run as it was: port {port} is used by {by}."),
            Problem::Port(conflict) | Problem::ControlPort(conflict) => conflict.fmt(f),
            Problem::NoClient => f.write_str(&no_client_hint()),
            Problem::Clients(clients) => f.write_str(&clients.iter().map(|(client, why)| format!("{client}: {why}")).collect::<Vec<_>>().join("\n")),
            Problem::Client(why) => why.fmt(f),
            Problem::OldPlace(why) => write!(f, "the hub's servers may still be where they were:\n{why}"),
            Problem::Description(why) => why.fmt(f),
            Problem::EngineFailed { app, why } => write!(f, "The server is up, but the {app} engine does not start: {why}"),
            Problem::NoServer(why) => why.fmt(f),
            Problem::Settings(why) => why.fmt(f),
            Problem::Catalog(why) => why.fmt(f),
            Problem::Check(why) => why.fmt(f),
            Problem::Library(why) => why.fmt(f),
            Problem::NoFile(path) => write!(f, "There is no file at {path}."),
            Problem::NoFolder(path) => write!(f, "There is no folder at {path}."),
            Problem::NotLookedIn(folder) => {
                write!(f, "The hub doesn't look for apps in {folder}: `crafthub app-folders` lists the folders it looks in.")
            }
            Problem::AnyFile { app } => write!(f, "The {app} engine can't be restricted to a folder: its command-line tool has no option for it."),
            Problem::OneFolder { app } => write!(f, "The {app} engine takes one folder only. Give it a folder that holds everything it should reach."),
            Problem::SavesAnywhere { app } => write!(f, "The {app} engine saves wherever it may use files: it has no folder of its own to save into."),
            Problem::SavesElsewhere { app, folders } => {
                write!(f, "The {app} engine saves into one of the folders it may use: give one of {}.", folders.join(", "))
            }
            Problem::NoLive { app, id } => write!(
                f,
                "{app}'s command-line tool can't drive the open app: its `mcp` command has no option to attach to it. Its windowless engine (`{id}`) is all there is."
            ),
            Problem::NoControl { app, id } => write!(
                f,
                "{app} has no control port: its tool finds the app's open window by itself, while the window lets AI agents use it. `crafthub on {}` is all it needs.",
                live_id(id)
            ),
        }
    }
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.done {
            Some(Done::TurnedOn { app }) => writeln!(f, "{app} is on, but could not be registered everywhere.")?,
            Some(Done::Removed { id, stopped: true }) => writeln!(f, "{id} is removed from the hub, but it may still be in these clients:")?,
            Some(Done::Removed { id, stopped: false }) => writeln!(f, "{id} is removed from the hub, but not everything of it may be gone:")?,
            Some(Done::DescribedAnew { id }) => write!(f, "{id} is described anew, but ")?,
            Some(Done::Forgotten { id }) => writeln!(f, "{id} is forgotten, but the hub's servers could not be taken out of it:")?,
            Some(Done::TurnedOff | Done::Changed | Done::ClientOn | Done::ClientOff { .. }) | None => {}
        }
        for (index, problem) in self.problems.iter().enumerate() {
            if index > 0 {
                f.write_str("\n")?;
                if self.done.is_none() && matches!(problem, Problem::Clients(_)) {
                    f.write_str("It could not be registered everywhere either.\n")?;
                }
            }
            problem.fmt(f)?;
        }
        Ok(())
    }
}

impl ActionError {
    /// The same problems, of an action that did this all the same.
    pub(super) fn after(self, done: Done) -> ActionError {
        ActionError { done: Some(done), ..self }
    }
}

/// How the steps of an action went, all tried: `done` when some of them worked.
pub(super) fn outcome(done: Option<Done>, problems: Vec<Problem>) -> Result<(), ActionError> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ActionError { done, problems })
    }
}

impl From<Problem> for ActionError {
    fn from(problem: Problem) -> ActionError {
        ActionError { done: None, problems: vec![problem] }
    }
}

impl From<PortConflict> for ActionError {
    fn from(conflict: PortConflict) -> ActionError {
        Problem::Port(conflict).into()
    }
}

impl From<SettingsError> for ActionError {
    fn from(why: SettingsError) -> ActionError {
        Problem::Settings(why).into()
    }
}

impl From<ActionError> for String {
    fn from(error: ActionError) -> String {
        error.to_string()
    }
}

impl From<CheckError> for ActionError {
    fn from(why: CheckError) -> ActionError {
        Problem::Check(why).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_says_what_it_did_and_what_didnt_work() {
        let why = |text: &str| ClientError::Refused(text.to_string());
        let clients = || Problem::Clients(vec![("Codex", why("read-only")), ("Cursor", why("gone"))]);
        let of_each = "Codex: Claude Code did not accept the server: read-only\nCursor: Claude Code did not accept the server: gone";
        let engine = || Problem::EngineFailed { app: "FigCraft".to_string(), why: "no licence".to_string() };
        let said = |done, problems| outcome(done, problems).unwrap_err().to_string();
        assert!(outcome(None, Vec::new()).is_ok());
        assert_eq!(said(None, vec![clients()]), of_each);
        assert_eq!(
            said(Some(Done::TurnedOn { app: "FigCraft".to_string() }), vec![clients()]),
            format!("FigCraft is on, but could not be registered everywhere.\n{of_each}")
        );
        assert_eq!(
            said(None, vec![engine(), clients()]),
            format!("The server is up, but the FigCraft engine does not start: no licence\nIt could not be registered everywhere either.\n{of_each}")
        );
        assert_eq!(
            said(Some(Done::Removed { id: "figcraft".to_string(), stopped: true }), vec![clients()]),
            format!("figcraft is removed from the hub, but it may still be in these clients:\n{of_each}")
        );
        let may_run = Problem::MayRun { app: "FigCraft".to_string(), port: 7805, by: Stranger::Silent };
        assert_eq!(
            said(Some(Done::Removed { id: "figcraft".to_string(), stopped: false }), vec![clients(), may_run]),
            format!(
                "figcraft is removed from the hub, but not everything of it may be gone:\n{of_each}\n\
                 The FigCraft server may still run as it was: the program on port 7805 does not answer."
            )
        );
        let (id, refused) = (|| "mine".to_string(), "Claude Code did not accept the server: gone");
        for done in [Done::ClientOn, Done::ClientOff { stopped: true }] {
            assert_eq!(said(Some(done), vec![Problem::Client(why("gone"))]), refused);
        }
        assert_eq!(
            said(Some(Done::DescribedAnew { id: id() }), vec![Problem::OldPlace(why("gone")), Problem::Client(why("gone"))]),
            format!("mine is described anew, but the hub's servers may still be where they were:\n{refused}\n{refused}")
        );
        assert_eq!(
            said(Some(Done::Forgotten { id: id() }), vec![Problem::Client(why("gone"))]),
            format!("mine is forgotten, but the hub's servers could not be taken out of it:\n{refused}")
        );
        let two = said(Some(Done::Changed), vec![engine(), Problem::NoServer(StartError::PortUsed { port: 7805, by: Stranger::Program })]);
        assert_eq!(
            Problem::NoEngine { tool: "git.exe".to_string() }.to_string(),
            "git.exe's help lists no `mcp` command, so it can't run as an MCP engine. Is it the app's command-line tool?"
        );
        assert_eq!(
            Problem::NoTool { app: "FigCraft".to_string() }.to_string(),
            "FigCraft is not installed (its command-line tool was not found). If it is somewhere unusual, as a portable app is, add its folder with `crafthub app-folders add <folder>`, or pass --cli <path>."
        );
        assert_eq!(Problem::NoProfile { like: "fork".to_string() }.to_string(), "`fork` has no verified profile to copy.");
        assert_eq!(
            Problem::NotLookedIn("D:/x".to_string()).to_string(),
            "The hub doesn't look for apps in D:/x: `crafthub app-folders` lists the folders it looks in."
        );
        assert_eq!(two, "The server is up, but the FigCraft engine does not start: no licence\nport 7805 is already used by another program");
    }
}
