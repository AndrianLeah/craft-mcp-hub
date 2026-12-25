//! What the hub's own programs say to each other: the server on one side; the bridge, the panel and
//! the commands on the other. Whatever both sides must spell alike is here, once.
//!
//! A connection begins with [`hello`], the server's [`challenge`] and a [`proof`] (see
//! [`greeting`](crate::greeting)). After them come MCP's own messages and the hub's methods
//! ([`HubMethod`]). Servers of an earlier version may still be running after an update, so what is
//! here can gain names, but not change them.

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
    /// server: the workspace a session is in now. Both name the `instance` that has what the session
    /// did there: the bridge keeps it as it came, and gives it back once its connection was lost.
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

/// A connection's first line: a number made up for it.
pub fn hello(number: &str) -> Value {
    json!({ "hub": "hello", "v": 2, "number": number })
}

/// The first line up to version 1.3.0: the token those programs know.
pub fn earlier_hello(token: &str) -> Value {
    json!({ "hub": "hello", "token": token, "v": 1 })
}

/// What a connection's first line presents.
#[derive(Debug, PartialEq, Eq)]
pub enum Hello<'a> {
    /// [`hello`]'s number.
    Number(&'a str),
    /// The token, as up to version 1.3.0.
    Earlier { token: &'a str },
}

/// A first line, if it is one.
pub fn hello_of(line: &Value) -> Option<Hello<'_>> {
    line.get("hub").filter(|hub| *hub == "hello")?;
    let text = |name: &str| line.get(name).and_then(Value::as_str);
    text("number").map(Hello::Number).or_else(|| text("token").map(|token| Hello::Earlier { token }))
}

/// The server's answer to [`hello`].
pub fn challenge(number: &str, proof: &str) -> Value {
    json!({ "hub": "challenge", "number": number, "proof": proof })
}

/// What a [`challenge`] says.
#[derive(Debug, PartialEq, Eq)]
pub struct Challenge<'a> {
    pub number: &'a str,
    pub proof: &'a str,
}

/// An answer, if it is a [`challenge`].
pub fn challenge_of(answer: &Value) -> Option<Challenge<'_>> {
    answer.get("hub").filter(|hub| *hub == "challenge")?;
    Some(Challenge { number: answer.get("number")?.as_str()?, proof: answer.get("proof")?.as_str()? })
}

/// The second line of who connects.
pub fn proof(proof: &str) -> Value {
    json!({ "hub": "proof", "proof": proof })
}

/// A second line's proof, if it is one.
pub fn proof_of(line: &Value) -> Option<&str> {
    line.get("hub").filter(|hub| *hub == "proof")?;
    line.get("proof")?.as_str()
}

/// The server's last word to who hasn't shown that it has the hub's token.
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
        assert_eq!(earlier_hello("abc").to_string(), r#"{"hub":"hello","token":"abc","v":1}"#);
        assert_eq!(hello("12").to_string(), r#"{"hub":"hello","v":2,"number":"12"}"#);
        assert_eq!(challenge("12", "ab").to_string(), r#"{"hub":"challenge","number":"12","proof":"ab"}"#);
        assert_eq!(proof("ab").to_string(), r#"{"hub":"proof","proof":"ab"}"#);
        assert_eq!(DENIED, r#"{"hub":"denied"}"#);
        assert_eq!(initialized().to_string(), r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert_eq!(
            cancelled(&json!(7), "gone").to_string(),
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7,"reason":"gone"}}"#
        );
        assert_eq!(list_changed("tools").to_string(), r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#);
        assert_eq!((ENGINE_INIT_ID, list_id("tools/list").as_str()), ("hub-init", "hub-list:tools/list"));
    }

    #[test]
    fn a_first_line_and_its_refusal_are_told_from_anything_else() {
        assert_eq!(hello_of(&hello("12")), Some(Hello::Number("12")));
        assert_eq!(hello_of(&earlier_hello("abc")), Some(Hello::Earlier { token: "abc" }));
        for other in [json!({ "hub": "bye", "token": "abc" }), json!({ "token": "abc" }), json!({ "hub": "hello" }), json!({ "hub": "hello", "token": 1 })] {
            assert_eq!(hello_of(&other), None, "{other}");
        }
        assert_eq!(challenge_of(&challenge("12", "ab")), Some(Challenge { number: "12", proof: "ab" }));
        assert_eq!(proof_of(&proof("ab")), Some("ab"));
        for other in
            [hello("12"), json!({ "hub": "challenge", "number": "12" }), json!({ "hub": "proof", "proof": 1 }), json!({ "proof": "ab", "number": "12" })]
        {
            assert_eq!((challenge_of(&other), proof_of(&other)), (None, None), "{other}");
        }
        assert!(is_denied(&serde_json::from_str(DENIED).unwrap()));
        assert!(!is_denied(&hello("12")) && !is_denied(&challenge("12", "ab")));
        assert_eq!(listed(&json!(list_id("tools/list"))), Some("tools/list"));
        assert_eq!(listed(&json!("hub-init")), None);
        assert_eq!(listed(&json!(7)), None);
    }
}
