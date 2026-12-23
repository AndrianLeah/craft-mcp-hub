//! What the hub's own programs say to each other: the server on one side; the bridge, the panel and
//! the commands on the other. Whatever both sides must spell alike is here, once.
//!
//! A connection's first line is [`hello`], with the hub token. After it come MCP's own messages and
//! the hub's methods ([`HubMethod`]). Servers of an earlier version may still be running after an
//! update, so what is here can gain names, but not change them.

use serde_json::{json, Value};
use std::time::Duration;

/// The hub's own methods, which a connection may call besides MCP's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubMethod {
    /// What the server is doing.
    Status,
    /// Stops the server.
    Shutdown,
    /// Closes the library the engine has open.
    CloseLibrary,
    /// From the bridge: puts its session back in a private workspace after a restart. From the
    /// server: the workspace a session is in now. Both name the server's `instance`, for the bridge
    /// to say, after a restart, which one had the session.
    Workspace,
}

impl HubMethod {
    pub const ALL: [HubMethod; 4] = [HubMethod::Status, HubMethod::Shutdown, HubMethod::CloseLibrary, HubMethod::Workspace];

    /// What they all begin with, and none of MCP's does.
    pub const PREFIX: &'static str = "hub/";

    pub fn as_str(self) -> &'static str {
        match self {
            HubMethod::Status => "hub/status",
            HubMethod::Shutdown => "hub/shutdown",
            HubMethod::CloseLibrary => "hub/closeLibrary",
            HubMethod::Workspace => "hub/workspace",
        }
    }

    pub fn parse(method: &str) -> Option<HubMethod> {
        HubMethod::ALL.into_iter().find(|known| known.as_str() == method)
    }
}

/// A connection's first line.
pub fn hello(token: &str) -> Value {
    json!({ "hub": "hello", "token": token, "v": 1 })
}

/// The token a connection's first line presents, if it is a [`hello`].
pub fn token_of(hello: &Value) -> Option<&str> {
    hello.get("hub").filter(|hub| *hub == "hello")?;
    hello.get("token")?.as_str()
}

/// The server's whole answer to a first line without the hub token.
pub const DENIED: &str = r#"{"hub":"denied"}"#;

/// Whether an answer is [`DENIED`].
pub fn is_denied(answer: &Value) -> bool {
    answer.get("hub").is_some_and(|hub| hub == "denied")
}

/// The workspace every session starts in: the engine they all share.
pub const SHARED: &str = "shared";

/// How the notice that another session is working ends: it comes once per session, so a check of
/// the hub's own sends its call again after it.
pub const ONCE: &str = "this notice comes only once";

/// The version of MCP the hub speaks, to the engines and in its own checks.
pub const MCP_VERSION: &str = "2025-06-18";

/// The versions a session may ask for: one older than the engine's gets its own back (they are
/// dates, so they compare as text).
pub const MCP_VERSIONS: [&str; 3] = ["2024-11-05", "2025-03-26", MCP_VERSION];

/// What a client says once it has the answer to its `initialize`.
pub const INITIALIZED: &str = "notifications/initialized";

/// The [`INITIALIZED`] notification.
pub fn initialized() -> Value {
    json!({ "jsonrpc": "2.0", "method": INITIALIZED })
}

/// The word that a list may have changed, by the capability that announces it (`tools`).
pub fn list_changed(capability: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": format!("notifications/{capability}/list_changed") })
}

/// How long a session's `initialize` or request waits at the server for an engine that is starting.
pub const START_TIMEOUT: Duration = Duration::from_secs(25);

/// How long an engine has to answer the hub's `initialize` before it is ended as a failed start.
pub const ENGINE_START_DEADLINE: Duration = Duration::from_secs(60);

/// What whoever made a request says once it no longer wants the answer.
pub const CANCELLED: &str = "notifications/cancelled";

/// The [`CANCELLED`] notification for a request.
pub fn cancelled(request: &Value, reason: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": CANCELLED, "params": { "requestId": request, "reason": reason } })
}

/// The id of the server's `initialize` to its engine. The sessions' requests get numbers.
pub const ENGINE_INIT_ID: &str = "hub-init";

const ENGINE_LIST_PREFIX: &str = "hub-list:";

/// The id under which a live server asks its engine for a list (`tools/list`, …), to keep it.
pub fn list_id(method: &str) -> String {
    format!("{ENGINE_LIST_PREFIX}{method}")
}

/// The list an answer is, by its id, when it is one asked for under a [`list_id`].
pub fn listed(id: &Value) -> Option<&str> {
    id.as_str()?.strip_prefix(ENGINE_LIST_PREFIX)
}

/// The id of a question the server itself puts to a session. The engines' questions get numbers.
pub fn ask_id(n: u64) -> String {
    format!("hub-ask-{n}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_method_is_read_back_from_its_name() {
        for method in HubMethod::ALL {
            assert!(method.as_str().starts_with(HubMethod::PREFIX), "{method:?}");
            assert_eq!(HubMethod::parse(method.as_str()), Some(method));
        }
        assert_eq!(HubMethod::parse("hub/close"), None);
        assert_eq!(HubMethod::parse("status"), None);
        assert_eq!(HubMethod::parse("tools/list"), None);
    }

    /// The bytes servers and bridges of other versions expect.
    #[test]
    fn what_goes_over_the_connection_is_spelled_as_ever() {
        assert_eq!(HubMethod::ALL.map(HubMethod::as_str), ["hub/status", "hub/shutdown", "hub/closeLibrary", "hub/workspace"]);
        assert_eq!(hello("abc").to_string(), r#"{"hub":"hello","token":"abc","v":1}"#);
        assert_eq!(DENIED, r#"{"hub":"denied"}"#);
        assert_eq!(initialized().to_string(), r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert_eq!(
            cancelled(&json!(7), "gone").to_string(),
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7,"reason":"gone"}}"#
        );
        assert_eq!(list_changed("tools").to_string(), r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#);
        assert_eq!((ENGINE_INIT_ID, list_id("tools/list").as_str(), ask_id(3).as_str()), ("hub-init", "hub-list:tools/list", "hub-ask-3"));
    }

    #[test]
    fn a_first_line_and_its_refusal_are_told_from_anything_else() {
        assert_eq!(token_of(&hello("abc")), Some("abc"));
        for other in [json!({ "hub": "bye", "token": "abc" }), json!({ "token": "abc" }), json!({ "hub": "hello" }), json!({ "hub": "hello", "token": 1 })] {
            assert_eq!(token_of(&other), None, "{other}");
        }
        assert!(is_denied(&serde_json::from_str(DENIED).unwrap()));
        assert!(!is_denied(&hello("abc")));
        assert_eq!(listed(&json!(list_id("tools/list"))), Some("tools/list"));
        assert_eq!(listed(&json!("hub-init")), None);
        assert_eq!(listed(&json!(7)), None);
    }
}
