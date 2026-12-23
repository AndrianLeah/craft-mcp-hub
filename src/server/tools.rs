//! What sessions are told: the instructions sent on connecting, and the tools the hub adds to the
//! engine's own.

use super::*;

/// What every session of a windowless server is told, after the engine's own instructions.
pub(super) const SHARED_INSTRUCTIONS: &str = "Shared hub server: this app's engine is shared by every AI session on this computer, with its open documents, \
selection and undo history. If a call answers that another session is working in the app, ask the user whether to wait until it has finished \
or to work apart on a private engine of your own (workspace_open), as they prefer. When you have finished working with the app in this chat, \
save what you made, then call app_release: unless another session has used it recently, the engine stops at once, freeing its memory and \
letting the app be updated, instead of after the idle wait.";

pub(super) const LIBRARY_INSTRUCTIONS: &str =
    "This engine starts with no library open (an empty, temporary session) so the desktop app stays free to open its libraries. \
To work on the user's photos call library_list to see their libraries, then library_open with the one they mean; \
library_close releases it. Opening another library restarts the engine for every session that uses it.";

/// A tool's answer: what it says, or why it couldn't do what it was asked.
pub(super) fn tool_result(said: Result<String, String>) -> Value {
    let is_error = said.is_err();
    let (Ok(text) | Err(text)) = said;
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// A tool the server answers itself, listed after the engine's own. `Server::call_own` does what
/// each is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HubTool {
    LibraryList,
    LibraryOpen,
    LibraryClose,
    WorkspaceList,
    WorkspaceOpen,
    WorkspaceLeave,
    AppOpen,
    AppRelease,
}

impl HubTool {
    /// In the order they are listed.
    pub(super) const ALL: [HubTool; 8] = [
        HubTool::LibraryList,
        HubTool::LibraryOpen,
        HubTool::LibraryClose,
        HubTool::WorkspaceList,
        HubTool::WorkspaceOpen,
        HubTool::WorkspaceLeave,
        HubTool::AppOpen,
        HubTool::AppRelease,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            HubTool::LibraryList => "library_list",
            HubTool::LibraryOpen => "library_open",
            HubTool::LibraryClose => "library_close",
            HubTool::WorkspaceList => "workspace_list",
            HubTool::WorkspaceOpen => "workspace_open",
            HubTool::WorkspaceLeave => "workspace_leave",
            HubTool::AppOpen => "app_open",
            HubTool::AppRelease => "app_release",
        }
    }

    pub(super) fn parse(name: &str) -> Option<HubTool> {
        HubTool::ALL.into_iter().find(|tool| tool.name() == name)
    }

    /// Whether this server's sessions are given it: the library tools for an engine with
    /// libraries, the workspace tools or, for a live server, `app_open`.
    pub(super) fn offered(self, spec: &ServerSpec) -> bool {
        match self {
            HubTool::LibraryList | HubTool::LibraryOpen | HubTool::LibraryClose => spec.library_tools,
            HubTool::WorkspaceList | HubTool::WorkspaceOpen | HubTool::WorkspaceLeave => spec.live.is_none(),
            HubTool::AppOpen => spec.live.is_some(),
            HubTool::AppRelease => true,
        }
    }

    /// Whether this server answers a call to it, rather than send it on to the engine, which may
    /// have one of the same name: when it is offered, and a workspace tool in any case, as a live
    /// server says why it has none.
    pub(super) fn answered(self, spec: &ServerSpec) -> bool {
        self.offered(spec) || matches!(self, HubTool::WorkspaceList | HubTool::WorkspaceOpen | HubTool::WorkspaceLeave)
    }

    /// The tool as it is listed.
    fn definition(self, spec: &ServerSpec) -> Value {
        let no_arguments = json!({ "type": "object", "properties": {} });
        // How long a private workspace lasts with no session.
        let idle = timefmt::span(spec.private_idle());
        let (description, arguments, annotations) = match self {
            HubTool::LibraryList => (
                "List the user's photo libraries (the recent ones from the app's settings), with the one open now. Start here before working on the user's photos.".to_string(),
                no_arguments,
                json!({ "readOnlyHint": true }),
            ),
            HubTool::LibraryOpen => (
                "Open a photo library in this session's engine (the engine restarts with it, for every session that uses it). Fails, saying why, when another program (usually the desktop app) has that library open. A folder that is not a library yet is refused unless create is true.".to_string(),
                json!({
                    "type": "object",
                    "required": ["path"],
                    "properties": {
                        "path": { "type": "string", "description": "The library folder (as library_list gives it), or its .lccat / catalog.snap file" },
                        "create": { "type": "boolean", "description": "Create a new, empty library in that folder" }
                    }
                }),
                json!({ "readOnlyHint": false, "destructiveHint": false }),
            ),
            HubTool::LibraryClose => (
                "Close the open library and go back to an empty, temporary session, so the desktop app can open it.".to_string(),
                no_arguments,
                json!({ "readOnlyHint": false, "destructiveHint": false }),
            ),
            HubTool::WorkspaceList => (
                "List this app's workspaces: `shared`, the engine every session uses, and the private engines sessions opened, with how many sessions each has and which one this session is in.".to_string(),
                no_arguments,
                json!({ "readOnlyHint": true }),
            ),
            HubTool::WorkspaceOpen => (
                format!(
                    "Only when the user asks for separate work on this app (for example two AI sessions working apart): moves this session onto a private engine, \
                     so its documents, selection and undo history are apart from the other sessions'. Without name, starts a new workspace and returns its name; \
                     with name, joins that open workspace, so sessions can share it. Documents don't move with the session: save them to a file and open the file there. \
                     The same file open in two workspaces is two copies, and the last save wins. A private workspace with no session for {idle} ends, with its unsaved documents."
                ),
                json!({
                    "type": "object",
                    "properties": { "name": { "type": "string", "description": "An open workspace to join, as workspace_list gives it; leave out to start a new one" } }
                }),
                json!({ "readOnlyHint": false, "destructiveHint": false }),
            ),
            HubTool::WorkspaceLeave => (
                format!("Moves this session back to the shared engine. The private workspace it leaves keeps its documents until it ends, {idle} after its last session left."),
                no_arguments,
                json!({ "readOnlyHint": false, "destructiveHint": false }),
            ),
            HubTool::AppOpen => {
                let app = spec.live.as_ref().map_or(spec.app.as_str(), |live| &live.name);
                (
                    format!(
                        "Opens {app} on the user's screen, if it isn't open, and attaches this server to it. Any other tool opens it as well; \
                         call this one to show the app before working, or when its tools aren't listed yet."
                    ),
                    no_arguments,
                    json!({ "title": format!("Open {app}"), "readOnlyHint": true, "openWorldHint": false }),
                )
            }
            HubTool::AppRelease => (
                match &spec.live {
                    Some(live) => format!(
                        "Call when you have finished working in {} in this chat. Unless another session has used it recently, this server lets go of the app \
                         now instead of after the idle wait; the app stays open on the user's screen with its documents. The next call attaches to it again.",
                        live.name
                    ),
                    None => "Call when you have finished working with this app in this chat, after saving what you made. Unless another session has used it \
                             recently, its engine stops now instead of after the idle wait, freeing its memory and letting the app be updated; anything unsaved \
                             in it is lost. A private workspace you are alone in ends. The next call starts the app again."
                        .to_string(),
                },
                no_arguments,
                json!({ "title": "Done with this app", "readOnlyHint": false, "destructiveHint": spec.live.is_none(), "idempotentHint": true }),
            ),
        };
        json!({ "name": self.name(), "description": description, "inputSchema": arguments, "annotations": annotations })
    }
}

/// The tools the hub adds to the engine's.
pub(super) fn own_tools(spec: &ServerSpec) -> Vec<Value> {
    HubTool::ALL.into_iter().filter(|tool| tool.offered(spec)).map(|tool| tool.definition(spec)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(library_tools: bool, live: bool) -> ServerSpec {
        let live = live.then(|| LiveSpec {
            base: "figcraft".into(),
            name: "FigCraft".into(),
            control: 7705,
            open: Vec::new(),
            cache: PathBuf::new(),
            open_timeout: Duration::from_secs(60),
            window: None,
        });
        ServerSpec {
            app: "figcraft".into(),
            port: 7805,
            engine: vec!["figcraft-cli".into()],
            roots: Vec::new(),
            library_tools,
            recent: Vec::new(),
            update: None,
            update_timing: Default::default(),
            idle_stop: None,
            quiet_stop: None,
            live,
            env: Vec::new(),
            note: None,
        }
    }

    /// Every tool a session is given is one the server answers, by the same name; the others go to
    /// the engine.
    #[test]
    fn the_tools_listed_are_the_ones_answered() {
        let workspace = ["workspace_list", "workspace_open", "workspace_leave"];
        let library = ["library_list", "library_open", "library_close"];
        for (spec, listed, also) in [
            (spec(false, false), [&workspace[..], &["app_release"]].concat(), &[][..]),
            (spec(true, false), [&library[..], &workspace, &["app_release"]].concat(), &[]),
            (spec(false, true), vec!["app_open", "app_release"], &workspace),
        ] {
            let tools = own_tools(&spec);
            let names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
            assert_eq!(names, listed);
            for tool in HubTool::ALL {
                assert_eq!(HubTool::parse(tool.name()), Some(tool));
                assert_eq!(tool.answered(&spec), listed.contains(&tool.name()) || also.contains(&tool.name()), "{tool:?}");
            }
        }
        assert_eq!(HubTool::parse("echo"), None);
        assert_eq!(HubTool::parse(""), None);
    }

    #[test]
    fn an_answer_says_whether_it_is_a_failure() {
        let answer = |said: Result<&str, &str>| tool_result(said.map(str::to_string).map_err(str::to_string)).to_string();
        assert_eq!(answer(Ok("done")), r#"{"content":[{"type":"text","text":"done"}],"isError":false}"#);
        assert_eq!(answer(Err("no")), r#"{"content":[{"type":"text","text":"no"}],"isError":true}"#);
    }
}
