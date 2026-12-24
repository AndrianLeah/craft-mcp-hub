//! Photo libraries and private engines: what is open in which engine, and where a session works.

use crate::scenarios::Test;
use crate::support::{arg, content, library, library_at, text, text_json, wait_for, TestHub};
use serde_json::{json, Value};
use std::fs;

pub const ALL: &[Test] = &[
    ("library_open_restarts_the_engine_on_the_library", library_open_restarts_the_engine_on_the_library),
    ("a_session_can_work_apart_on_a_private_engine", a_session_can_work_apart_on_a_private_engine),
    ("an_empty_private_workspace_ends", an_empty_private_workspace_ends),
    ("a_library_is_open_in_one_engine_at_a_time", a_library_is_open_in_one_engine_at_a_time),
    ("a_private_engine_that_does_not_start_leaves_the_session_where_it_was", a_private_engine_that_does_not_start_leaves_the_session_where_it_was),
    ("a_session_goes_back_to_its_workspace_when_the_server_restarts", a_session_goes_back_to_its_workspace_when_the_server_restarts),
];

fn library_open_restarts_the_engine_on_the_library() {
    let hub = TestHub::new("library_open_restarts_the_engine_on_the_library");
    let port = hub.add_app("fake");
    // A library, and one the app's settings remember that is gone.
    let library = library_at(hub.user.join("Photos").join("Spain"));
    let gone = hub.user.join("Photos").join("Gone");
    let settings = hub.app_settings("fake");
    fs::create_dir_all(&settings).unwrap();
    let recent = json!({ "library": { "libraryPath": library, "recentLibraries": [library, gone] } });
    fs::write(settings.join("ui.json"), recent.to_string()).unwrap();
    let (library, gone) = (arg(&library).to_string(), arg(&gone).to_string());

    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    // The engine starts with no library open.
    assert!(!hub.engine_args().contains(&"--library".to_string()), "{:?}", hub.engine_args());

    let listed = text_json(&a.tool("library_list", json!({})));
    assert_eq!(
        listed,
        json!({ "open": null, "libraries": [
            { "name": "Spain", "path": library, "available": true },
            { "name": "Gone", "path": gone, "available": false },
        ] })
    );

    // Opening one restarts the engine on it, for every session.
    let opened = a.tool("library_open", json!({ "path": library }));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(hub.engine_starts().len(), 2);
    assert!(hub.engine_args().ends_with(&["--library".to_string(), library.clone()]), "{:?}", hub.engine_args());
    assert_eq!(hub.status(port).expect("the server answers")["library"], library);
    assert_eq!(content(&b.tool("echo", json!({ "text": "and me?" })))["library"], library);
    assert_eq!(text_json(&b.tool("library_list", json!({})))["open"], library);

    // A folder that isn't a library is refused, and the engine keeps the one it has.
    let refused = a.tool("library_open", json!({ "path": arg(&hub.user) }));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(hub.engine_starts().len(), 2);

    // Closing it goes back to no library.
    let closed = b.tool("library_close", json!({}));
    assert_eq!(closed["isError"], false, "{closed}");
    assert_eq!(hub.engine_starts().len(), 3);
    assert!(!hub.engine_args().contains(&"--library".to_string()), "{:?}", hub.engine_args());
    assert_eq!(hub.status(port).expect("the server answers")["library"], Value::Null);
    // Whoever had opened it hears so first.
    assert_eq!(a.tool("echo", json!({ "text": "still there?" }))["isError"], true);
    assert_eq!(content(&a.tool("echo", json!({ "text": "and now?" })))["library"], Value::Null);
}

fn a_session_can_work_apart_on_a_private_engine() {
    let hub = TestHub::new("a_session_can_work_apart_on_a_private_engine");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    let shared = content(&b.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    // An engine of its own: another process, started for it, while the other session stays on
    // the shared one.
    let opened = a.tool("workspace_open", json!({}));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(
        text(&opened),
        "This session is in workspace `w1` now: a private engine, apart from the other sessions. Other sessions can join it with \
         workspace_open {\"name\": \"w1\"}; workspace_leave goes back to the shared engine."
    );
    let private = content(&a.tool("echo", json!({ "text": "apart" })))["pid"].clone();
    assert_ne!(private, shared);
    assert_eq!(hub.engine_starts().len(), 2);
    assert_eq!(content(&b.tool("echo", json!({ "text": "still shared" })))["pid"], shared);

    // What its engine says reaches only the sessions in its workspace. (Sent to the other one, it
    // would have arrived before that session's next answer.)
    a.tool("announce", json!({ "text": "only for w1" }));
    a.expect("the announcement", |message| message["method"] == "notifications/message" && message["params"]["data"] == "only for w1");
    assert!(b.call("ping", json!({})).get("result").is_some());
    assert_eq!(b.notifications("notifications/message"), Vec::<Value>::new());

    // Another session joins it by name, and shares its engine.
    let joined = b.tool("workspace_open", json!({ "name": "w1" }));
    assert_eq!(text(&joined), "This session is in workspace `w1` now, with 1 other session.");
    assert_eq!(content(&b.tool("echo", json!({ "text": "together" })))["pid"], private);
    b.tool("announce", json!({ "text": "for both" }));
    for session in [&mut a, &mut b] {
        session.expect("the announcement", |message| message["method"] == "notifications/message" && message["params"]["data"] == "for both");
    }
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["sessions"], 2, "{status}");
    let workspace = &status["workspaces"][0];
    assert_eq!(
        (&workspace["name"], &workspace["state"], &workspace["pid"], &workspace["sessions"]),
        (&json!("w1"), &json!("ready"), &json!(private), &json!(2)),
        "{status}"
    );
    // Both have worked in it, a moment ago, and neither is working now.
    let chats: Vec<(&str, bool, bool)> = workspace["chats"]
        .as_array()
        .expect("the chats")
        .iter()
        .map(|chat| (chat["client"].as_str().unwrap_or_default(), chat["working"] == true, chat["idleFor"].as_u64().is_some_and(|secs| secs < 60)))
        .collect();
    assert_eq!(chats, [("client-a 1.0", false, true), ("client-b 1.0", false, true)], "{status}");
    assert_eq!(status["chats"], json!([]), "{status}");
    let listed = text_json(&a.tool("workspace_list", json!({})));
    assert_eq!(listed["current"], "w1", "{listed}");
    let counts: Vec<(&str, u64)> =
        listed["workspaces"].as_array().expect("a list").iter().map(|w| (w["name"].as_str().unwrap_or(""), w["sessions"].as_u64().unwrap_or(9))).collect();
    assert_eq!(counts, [("shared", 0), ("w1", 2)], "{listed}");

    // Back to the shared engine; the workspace goes on with the session left in it.
    let left = b.tool("workspace_leave", json!({}));
    assert_eq!(text(&left), "This session is on the shared engine now. Workspace `w1` goes on with its other sessions.");
    assert_eq!(content(&b.tool("echo", json!({ "text": "back" })))["pid"], shared);
    assert_eq!(text(&b.tool("workspace_leave", json!({}))), "This session is already on the shared engine.");
    assert_eq!(text(&a.tool("workspace_open", json!({ "name": "w1" }))), "This session is already in workspace `w1`.");

    // A workspace that isn't there is refused, saying which are.
    let unknown = b.tool("workspace_open", json!({ "name": "w9" }));
    assert_eq!(unknown["isError"], true, "{unknown}");
    assert_eq!(text(&unknown), "There is no workspace `w9`. Open now: shared (1 session), w1 (1 session). workspace_open without a name starts a new one.");
}

fn an_empty_private_workspace_ends() {
    let hub = TestHub::new("an_empty_private_workspace_ends");
    let port = hub.add_app("fake");
    // 1.2 seconds with no session, instead of 10 minutes: for idle engines and private workspaces.
    hub.stop_idle_engines_after(0.02);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("workspace_open", json!({}));
    let left = a.tool("workspace_leave", json!({}));
    assert_eq!(
        text(&left),
        "This session is on the shared engine now. Workspace `w1` has no session now: it ends in 1 second, with its unsaved documents, unless one joins it."
    );
    hub.wait_for_server(port, "the empty workspace to end", |status| status["workspaces"] == json!([]));

    // Asked for after it ended, it says so.
    let ended = a.tool("workspace_open", json!({ "name": "w1" }));
    assert_eq!(ended["isError"], true, "{ended}");
    let said = text(&ended);
    assert!(said.starts_with("Workspace `w1` ended "), "{said}");
    assert!(
        said.ends_with(" ago, 1 second after its last session left; its unsaved documents are gone. workspace_open without a name starts a new one."),
        "{said}"
    );

    // A session that goes away leaves its workspace empty too. Names are never used twice.
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert!(text(&b.tool("workspace_open", json!({}))).starts_with("This session is in workspace `w2` now"));
    hub.wait_for_server(port, "the second workspace to run", |status| status["workspaces"][0]["sessions"] == 1);
    drop(b);
    hub.wait_for_server(port, "the workspace of a session that left to end", |status| status["workspaces"] == json!([]));
}

fn a_library_is_open_in_one_engine_at_a_time() {
    let hub = TestHub::new("a_library_is_open_in_one_engine_at_a_time");
    let port = hub.add_app("fake");
    let (spain, vienna) = (library(&hub, "Spain"), library(&hub, "Vienna"));
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert_eq!(a.tool("library_open", json!({ "path": spain }))["isError"], false);
    let shared = content(&a.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    // The shared engine has it, so a private one can't open it.
    b.tool("workspace_open", json!({}));
    let refused = b.tool("library_open", json!({ "path": spain }));
    assert_eq!(refused["isError"], true, "{refused}");
    assert_eq!(
        text(&refused),
        format!(
            "`{spain}` is open in the shared engine: a library can be open in one engine at a time. Work on it there (workspace_leave), or close it there \
             first (library_close)."
        )
    );

    // Another library opens in the private engine alone: the shared one runs on, on its own.
    assert_eq!(b.tool("library_open", json!({ "path": vienna }))["isError"], false);
    assert_eq!(content(&b.tool("echo", json!({ "text": "private" })))["library"], vienna);
    let seen = content(&a.tool("echo", json!({ "text": "shared" }))).clone();
    assert_eq!((&seen["pid"], &seen["library"]), (&shared, &json!(spain)), "{seen}");
    let refused = a.tool("library_open", json!({ "path": vienna }));
    assert_eq!(
        text(&refused),
        format!(
            "`{vienna}` is open in workspace `w1`: a library can be open in one engine at a time. Work on it there (workspace_open {{\"name\": \"w1\"}}), \
             or close it there first (library_close)."
        )
    );

    // The desktop app wants its library: every engine lets go of its own.
    hub.run(&["close-library", "fake"]);
    let status = hub.status(port).expect("the server answers");
    assert_eq!(status["library"], Value::Null, "{status}");
    assert_eq!(status["workspaces"][0]["library"], Value::Null, "{status}");
}

fn a_private_engine_that_does_not_start_leaves_the_session_where_it_was() {
    let hub = TestHub::new("a_private_engine_that_does_not_start_leaves_the_session_where_it_was");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let shared = content(&a.tool("echo", json!({ "text": "shared" })))["pid"].clone();

    hub.refuse_engine_starts();
    let failed = a.tool("workspace_open", json!({}));
    assert_eq!(failed["isError"], true, "{failed}");
    // The engine's own reason comes in between.
    let said = text(&failed);
    assert!(said.starts_with("The private engine did not start: The engine exited (code 3)"), "{said}");
    assert!(said.ends_with(". This session is still on `shared`."), "{said}");
    assert_eq!(content(&a.tool("echo", json!({ "text": "still here" })))["pid"], shared);
    hub.wait_for_server(port, "the failed workspace to go", |status| status["workspaces"] == json!([]));
}

fn a_session_goes_back_to_its_workspace_when_the_server_restarts() {
    let hub = TestHub::new("a_session_goes_back_to_its_workspace_when_the_server_restarts");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    a.tool("workspace_open", json!({}));
    a.tool("echo", json!({ "text": "apart" }));
    // The server tells the bridge which workspace its session is in; the client never sees it.
    assert_eq!(a.notifications("hub/workspace"), Vec::<Value>::new());

    // Both bridges reconnect, and the one that was in w1 puts its session back in it, on a new
    // engine.
    hub.run(&["restart", "fake"]);
    let after = hub.wait_for_server(port, "both sessions back, one of them in w1", |status| {
        status["sessions"] == 2 && status["workspaces"][0]["name"] == "w1" && status["workspaces"][0]["sessions"] == 1
    });
    assert_eq!(after["workspaces"][0]["chats"].as_array().map(Vec::len), Some(1), "{after}");

    // Its next tool call is told, once, that the workspace came back empty.
    let told =
        wait_for("the session to work again", || a.call("tools/call", json!({ "name": "echo", "arguments": { "text": "again" } })).get("result").cloned());
    assert_eq!(told["isError"], true, "{told}");
    assert_eq!(text(&told), "The fake server restarted, and workspace `w1` came back empty: the documents open in it are gone. Send the call again to go on.");
    let again = content(&a.tool("echo", json!({ "text": "again" })))["pid"].clone();
    assert_eq!(again, after["workspaces"][0]["pid"]);
    // The shared one and the private one, on each server.
    assert_eq!(hub.engine_starts().len(), 4);

    // The other session is on the shared engine, as before, and is owed nothing.
    let shared = wait_for("the other session to work again", || {
        b.call("tools/call", json!({ "name": "echo", "arguments": { "text": "shared" } })).get("result").cloned()
    });
    assert_eq!(content(&shared)["pid"], after["engine"]["pid"], "{shared}");
    // A new workspace doesn't take the name of the one put back.
    assert!(text(&b.tool("workspace_open", json!({}))).starts_with("This session is in workspace `w2` now"));
}
