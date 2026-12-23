//! The status document: what a hub server says it is doing (`hub/status`), which the panel, the
//! commands and `crafthub list --json` show.
//!
//! The server and who asks it may be of different versions, one still running after an update. So a
//! field that isn't there reads as nothing, one that isn't known is passed over, and a state that
//! isn't known is [`EngineState::Unknown`]: what is here can gain fields, but not rename them.

use serde::{Deserialize, Serialize};
use std::fmt;

/// What an engine is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineState {
    Starting,
    Ready,
    /// Stopped because nobody used it: the next request starts it again.
    Idle,
    Failed,
    Stopped,
    /// One this version doesn't know, or none said.
    #[default]
    #[serde(other, rename = "")]
    Unknown,
}

impl EngineState {
    pub fn as_str(self) -> &'static str {
        match self {
            EngineState::Starting => "starting",
            EngineState::Ready => "ready",
            EngineState::Idle => "idle",
            EngineState::Failed => "failed",
            EngineState::Stopped => "stopped",
            EngineState::Unknown => "",
        }
    }
}

impl fmt::Display for EngineState {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Status {
    pub app: String,
    pub port: u16,
    pub pid: u32,
    /// The memory the server itself holds, in bytes.
    pub memory: u64,
    pub version: String,
    pub started_at: u64,
    pub engine: EngineStatus,
    pub library: Option<String>,
    pub sessions: usize,
    pub session_names: Vec<String>,
    /// The sessions on the shared engine (on a live server, the app's window).
    pub chats: Vec<ChatStatus>,
    pub requests: u64,
    /// The work asked of the server minute by minute in the last hour, the oldest first.
    pub activity: Vec<u32>,
    pub pending: usize,
    pub last_error: String,
    pub stderr_tail: Vec<String>,
    /// The private workspaces: engines sessions opened to work apart from the others. The shared
    /// engine is `engine` above.
    pub workspaces: Vec<WorkspaceStatus>,
    /// For a live server: the desktop app it drives.
    pub live: Option<LiveStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineStatus {
    pub state: EngineState,
    pub pid: u32,
    pub started_at: u64,
    /// Restarts after the engine ended, for a library or for an update; not its starts after an
    /// idle stop.
    pub restarts: u64,
    /// The engine's own name and version.
    pub server: String,
    /// The command line it was started with (without a library).
    pub command: String,
    /// The seconds with no session after which the server stops the engine; 0 never.
    pub idle_stop: u64,
    /// The seconds without a request, with sessions connected, after which it stops it; 0 never.
    pub quiet_stop: u64,
    /// The memory the engine holds, in bytes; 0 while it isn't running.
    pub memory: u64,
    /// The programs the engine started, still running.
    pub programs: Vec<ProgramStatus>,
}

/// A program an engine started, as the status shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramStatus {
    pub pid: u32,
    /// Its file name.
    pub name: String,
    /// The memory it holds, in bytes.
    pub memory: u64,
    /// When it started, in seconds since the epoch; 0 when the system doesn't say.
    pub started_at: u64,
}

/// How the engine's failure is said to begin when its program couldn't be started.
pub const NO_PROGRAM: &str = "Could not start the engine";

/// Why an engine doesn't start, as far as what it said tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineFailure {
    /// Its program isn't there, or isn't one the system can run.
    NoProgram,
    /// Another program has the library open.
    LibraryInUse,
    Other,
}

impl Status {
    /// Why the shared engine failed, from its last error.
    pub fn engine_failure(&self) -> EngineFailure {
        // The engines' own words.
        if self.last_error.contains("already open") {
            EngineFailure::LibraryInUse
        } else if self.last_error.contains(NO_PROGRAM) {
            EngineFailure::NoProgram
        } else {
            EngineFailure::Other
        }
    }
}

/// A private workspace, with an engine of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkspaceStatus {
    pub name: String,
    pub state: EngineState,
    pub pid: u32,
    /// When its engine started, in seconds since the epoch.
    pub started_at: u64,
    pub sessions: usize,
    pub library: Option<String>,
    pub chats: Vec<ChatStatus>,
    /// As the shared engine's: what it holds, and the programs it started.
    pub memory: u64,
    pub programs: Vec<ProgramStatus>,
}

/// A session, as the status shows it: its AI client (the name and version it gave), whether it
/// has a request under way, and how long since it last did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatStatus {
    pub client: String,
    pub working: bool,
    /// Seconds since it last asked the engine to do something; `None` if it never did, or let go
    /// of the app since. A session that only connected never did.
    pub idle_for: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveStatus {
    /// The desktop app's control port.
    pub control: u16,
    /// Whether something listens on it: the app, open.
    pub app_open: bool,
    /// How the server opens the app (empty when it wasn't found).
    pub open: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// One of everything, each number and text its own, so that no two fields can be mistaken.
    fn full() -> Status {
        let program = |n: u32| ProgramStatus { pid: n, name: format!("kernel-{n}"), memory: u64::from(n) + 1, started_at: u64::from(n) + 2 };
        Status {
            app: "wordcraft".into(),
            port: 7806,
            pid: 10,
            memory: 11,
            version: "1.2.2".into(),
            started_at: 12,
            engine: EngineStatus {
                state: EngineState::Ready,
                pid: 20,
                started_at: 21,
                restarts: 22,
                server: "WordCraft 3.1".into(),
                command: "wordcraft-cli mcp".into(),
                idle_stop: 23,
                quiet_stop: 24,
                memory: 25,
                programs: vec![program(30)],
            },
            library: Some("C:/Books".into()),
            sessions: 40,
            session_names: vec!["claude 1".into(), "codex 2".into()],
            chats: vec![ChatStatus { client: "claude 1".into(), working: true, idle_for: Some(41) }],
            requests: 42,
            activity: vec![0, 43],
            pending: 44,
            last_error: "it broke".into(),
            stderr_tail: vec!["the last line".into()],
            workspaces: vec![WorkspaceStatus {
                name: "w1".into(),
                state: EngineState::Idle,
                pid: 50,
                started_at: 51,
                sessions: 52,
                library: None,
                chats: vec![ChatStatus { client: "codex 2".into(), working: false, idle_for: None }],
                memory: 53,
                programs: vec![program(60)],
            }],
            live: Some(LiveStatus { control: 7706, app_open: true, open: "WordCraft --control 7706".into() }),
        }
    }

    const FULL: &str = concat!(
        r#"{"app":"wordcraft","port":7806,"pid":10,"memory":11,"version":"1.2.2","startedAt":12,"#,
        r#""engine":{"state":"ready","pid":20,"startedAt":21,"restarts":22,"server":"WordCraft 3.1","command":"wordcraft-cli mcp","#,
        r#""idleStop":23,"quietStop":24,"memory":25,"programs":[{"pid":30,"name":"kernel-30","memory":31,"startedAt":32}]},"#,
        r#""library":"C:/Books","sessions":40,"sessionNames":["claude 1","codex 2"],"#,
        r#""chats":[{"client":"claude 1","working":true,"idleFor":41}],"requests":42,"activity":[0,43],"pending":44,"#,
        r#""lastError":"it broke","stderrTail":["the last line"],"#,
        r#""workspaces":[{"name":"w1","state":"idle","pid":50,"startedAt":51,"sessions":52,"library":null,"#,
        r#""chats":[{"client":"codex 2","working":false,"idleFor":null}],"memory":53,"#,
        r#""programs":[{"pid":60,"name":"kernel-60","memory":61,"startedAt":62}]}],"#,
        r#""live":{"control":7706,"appOpen":true,"open":"WordCraft --control 7706"}}"#
    );

    #[test]
    fn the_status_is_written_as_ever_and_read_back() {
        assert_eq!(serde_json::to_value(full()).unwrap().to_string(), FULL);
        assert_eq!(serde_json::from_str::<Status>(FULL).unwrap(), full());
    }

    /// A server still running from before an update says less.
    #[test]
    fn an_older_servers_status_reads_as_nothing_where_it_says_nothing() {
        let older = r#"{"app":"wordcraft","port":7806,"pid":10,"version":"0.9.0","engine":{"state":"ready","pid":20},"sessions":1}"#;
        let status: Status = serde_json::from_str(older).unwrap();
        assert_eq!((status.app.as_str(), status.engine.state, status.engine.pid, status.sessions), ("wordcraft", EngineState::Ready, 20, 1));
        assert_eq!((status.memory, status.chats.len(), status.live), (0, 0, None));
        assert_eq!(serde_json::from_str::<Status>(r#"{"app":"wordcraft"}"#).unwrap().engine.state, EngineState::Unknown);
    }

    /// A panel still open from before an update is told more than it knows.
    #[test]
    fn a_newer_servers_status_is_read_past_what_isnt_known() {
        let mut newer: Value = serde_json::from_str(FULL).unwrap();
        newer["engine"]["state"] = json!("updating");
        newer["engine"]["gpu"] = json!({ "memory": 1 });
        newer["workspaces"][0]["state"] = json!("paused");
        newer["queue"] = json!([1, 2]);
        let mut expected = full();
        expected.engine.state = EngineState::Unknown;
        expected.workspaces[0].state = EngineState::Unknown;
        assert_eq!(serde_json::from_value::<Status>(newer).unwrap(), expected);
    }

    #[test]
    fn a_failure_is_told_by_what_the_engine_said() {
        let failure = |said: &str| Status { last_error: said.to_string(), ..Status::default() }.engine_failure();
        assert_eq!(failure(&format!("{NO_PROGRAM} C:/none/photocraft-cli.exe: not found")), EngineFailure::NoProgram);
        assert_eq!(failure("The engine exited (code 1): the library is already open in PhotoCraft"), EngineFailure::LibraryInUse);
        assert_eq!(failure("The engine exited (code 1)"), EngineFailure::Other);
    }

    #[test]
    fn a_state_is_written_as_it_is_said() {
        for state in [EngineState::Starting, EngineState::Ready, EngineState::Idle, EngineState::Failed, EngineState::Stopped, EngineState::Unknown] {
            assert_eq!(json!(state), json!(state.as_str()));
            assert_eq!(serde_json::from_value::<EngineState>(json!(state)).unwrap(), state);
        }
        assert_eq!(json!(Status::default())["engine"]["state"], "");
    }
}
