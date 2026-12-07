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

pub(super) fn tool_result(is_error: bool, text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

pub(super) fn library_tool_defs() -> Vec<Value> {
    let no_arguments = json!({ "type": "object", "properties": {} });
    vec![
        json!({
            "name": "library_list",
            "description": "List the user's photo libraries (the recent ones from the app's settings), with the one open now. Start here before working on the user's photos.",
            "inputSchema": no_arguments,
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "library_open",
            "description": "Open a photo library in this session's engine (the engine restarts with it, for every session that uses it). Fails, saying why, when another program (usually the desktop app) has that library open. A folder that is not a library yet is refused unless create is true.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "description": "The library folder (as library_list gives it), or its .lccat / catalog.snap file" },
                    "create": { "type": "boolean", "description": "Create a new, empty library in that folder" }
                }
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
        json!({
            "name": "library_close",
            "description": "Close the open library and go back to an empty, temporary session, so the desktop app can open it.",
            "inputSchema": no_arguments,
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
    ]
}

/// `app_release`, for a windowless server, or for the live server of the app named.
pub(super) fn release_tool_def(live: Option<&str>) -> Value {
    let description = match live {
        Some(name) => format!(
            "Call when you have finished working in {name} in this chat. Unless another session has used it recently, this server lets go of the app \
             now instead of after the idle wait; the app stays open on the user's screen with its documents. The next call attaches to it again."
        ),
        None => "Call when you have finished working with this app in this chat, after saving what you made. Unless another session has used it \
                 recently, its engine stops now instead of after the idle wait, freeing its memory and letting the app be updated; anything unsaved \
                 in it is lost. A private workspace you are alone in ends. The next call starts the app again."
            .to_string(),
    };
    json!({
        "name": "app_release",
        "description": description,
        "inputSchema": { "type": "object", "properties": {} },
        "annotations": { "title": "Done with this app", "readOnlyHint": false, "destructiveHint": live.is_none(), "idempotentHint": true }
    })
}

/// The tools that move a session between the shared engine and private ones. `idle`: how long a
/// private workspace lasts with no session.
pub(super) fn workspace_tool_defs(idle: Duration) -> Vec<Value> {
    let idle = timefmt::span(idle);
    vec![
        json!({
            "name": "workspace_list",
            "description": "List this app's workspaces: `shared`, the engine every session uses, and the private engines sessions opened, with how many sessions each has and which one this session is in.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        }),
        json!({
            "name": "workspace_open",
            "description": format!(
                "Only when the user asks for separate work on this app (for example two AI sessions working apart): moves this session onto a private engine, \
                 so its documents, selection and undo history are apart from the other sessions'. Without name, starts a new workspace and returns its name; \
                 with name, joins that open workspace, so sessions can share it. Documents don't move with the session: save them to a file and open the file there. \
                 The same file open in two workspaces is two copies, and the last save wins. A private workspace with no session for {idle} ends, with its unsaved documents."
            ),
            "inputSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "description": "An open workspace to join, as workspace_list gives it; leave out to start a new one" } }
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
        json!({
            "name": "workspace_leave",
            "description": format!(
                "Moves this session back to the shared engine. The private workspace it leaves keeps its documents until it ends, {idle} after its last session left."
            ),
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": false }
        }),
    ]
}

impl Common {
    /// The tools the hub adds to the engine's: the library tools and the workspace tools, or a
    /// live server's `app_open`.
    pub(super) fn own_tools(&self) -> Vec<Value> {
        let mut tools = Vec::new();
        if self.spec.library_tools {
            tools.extend(library_tool_defs());
        }
        if self.spec.live.is_none() {
            tools.extend(workspace_tool_defs(self.private_idle()));
        }
        if let Some(live) = &self.spec.live {
            tools.push(json!({
                "name": "app_open",
                "description": format!(
                    "Opens {} on the user's screen, if it isn't open, and attaches this server to it. Any other tool opens it as well; \
                     call this one to show the app before working, or when its tools aren't listed yet.",
                    live.name
                ),
                "inputSchema": { "type": "object", "properties": {} },
                "annotations": { "title": format!("Open {}", live.name), "readOnlyHint": true, "openWorldHint": false },
            }));
        }
        tools.push(release_tool_def(self.spec.live.as_ref().map(|live| live.name.as_str())));
        tools
    }
}
