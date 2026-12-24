//! An engine's life as its sessions see it: what those that worked in it are told once it is gone,
//! and what a start, a stop and a library change do to the requests around them.

use crate::scenarios::Test;
use crate::support::{arg, content, library, wait_for, Process, Raw, Session, TestHub, SERVE_WITH_UPDATES};
use crafthub::server::{self, ServerSpec, UpdateTiming};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const ALL: &[Test] = &[
    ("a_session_that_never_used_the_app_has_nothing_to_be_told", a_session_that_never_used_the_app_has_nothing_to_be_told),
    ("a_library_changed_by_another_session_is_told_to_those_that_worked", a_library_changed_by_another_session_is_told_to_those_that_worked),
    ("a_library_changed_under_the_session_that_opened_it_is_told_to_it", a_library_changed_under_the_session_that_opened_it_is_told_to_it),
    ("a_library_that_does_not_open_is_told_to_those_that_worked", a_library_that_does_not_open_is_told_to_those_that_worked),
    ("a_session_is_told_of_a_lost_engine_where_it_worked", a_session_is_told_of_a_lost_engine_where_it_worked),
    ("those_that_worked_are_told_when_another_lets_the_engine_go", those_that_worked_are_told_when_another_lets_the_engine_go),
    ("a_library_opened_elsewhere_meanwhile_does_not_keep_chats_out", a_library_opened_elsewhere_meanwhile_does_not_keep_chats_out),
    ("an_engine_has_time_to_finish_when_its_library_changes", an_engine_has_time_to_finish_when_its_library_changes),
    ("a_request_made_as_the_engine_exits_waits_for_the_next_one", a_request_made_as_the_engine_exits_waits_for_the_next_one),
    ("an_engine_that_ends_at_once_is_reported_with_its_reason", an_engine_that_ends_at_once_is_reported_with_its_reason),
    ("an_updated_engine_is_started_once_no_session_is_connected", an_updated_engine_is_started_once_no_session_is_connected),
    ("an_engine_started_since_the_update_is_left_running", an_engine_started_since_the_update_is_left_running),
    ("an_engine_started_again_after_a_crash_is_the_updated_one_too", an_engine_started_again_after_a_crash_is_the_updated_one_too),
    ("a_session_back_on_the_same_server_has_lost_nothing", a_session_back_on_the_same_server_has_lost_nothing),
    ("a_session_back_before_the_server_counts_it_is_answered", a_session_back_before_the_server_counts_it_is_answered),
    ("a_session_back_on_the_same_server_hears_what_became_of_its_engine", a_session_back_on_the_same_server_hears_what_became_of_its_engine),
    ("a_workspace_that_ended_meanwhile_is_told_to_all_who_come_back", a_workspace_that_ended_meanwhile_is_told_to_all_who_come_back),
    ("a_session_from_another_server_is_told_what_it_lost_with_it", a_session_from_another_server_is_told_what_it_lost_with_it),
    ("a_bridge_knows_which_server_has_its_sessions_documents", a_bridge_knows_which_server_has_its_sessions_documents),
    ("a_private_engine_that_starts_slowly_is_waited_for", a_private_engine_that_starts_slowly_is_waited_for),
    ("a_private_engine_given_up_on_as_it_starts_leaves_the_session_where_it_is", a_private_engine_given_up_on_as_it_starts_leaves_the_session_where_it_is),
    ("a_library_is_free_once_the_private_engine_that_had_it_has_exited", a_library_is_free_once_the_private_engine_that_had_it_has_exited),
];

/// An echo the engine answers. Fails the test when the hub answers it with a notice.
fn echo(session: &mut Session) -> Value {
    let answer = session.tool("echo", json!({ "text": "hello" }));
    assert_eq!(answer["isError"], false, "{answer}");
    content(&answer).clone()
}

/// What the hub answers an echo with, instead of the engine.
fn told(session: &mut Session) -> String {
    let answer = session.tool("echo", json!({ "text": "hello" }));
    assert_eq!(answer["isError"], true, "{answer}");
    answer["content"][0]["text"].as_str().expect("a text").to_string()
}

/// Has another program hold a library: an engine told to open it won't start.
fn taken_elsewhere(library: &str) {
    fs::write(std::path::Path::new(library).join("in-use"), "").unwrap();
}

fn wait_for_rest(hub: &TestHub, port: u16) {
    hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
}

/// AI clients connect to every app they know: one that never asked this one for anything has lost
/// nothing when its engine is stopped.
fn a_session_that_never_used_the_app_has_nothing_to_be_told() {
    let hub = TestHub::new("a_session_that_never_used_the_app_has_nothing_to_be_told");
    let port = hub.add_app("fake");
    hub.stop_quiet_engines_after(0.02);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    wait_for_rest(&hub, port);
    echo(&mut a);
}

/// A library opened or closed starts the engine again for everyone: the others that worked in it
/// hear so before their next call goes to another library.
fn a_library_changed_by_another_session_is_told_to_those_that_worked() {
    let hub = TestHub::new("a_library_changed_by_another_session_is_told_to_those_that_worked");
    hub.add_app("fake");
    let (spain, vienna) = (library(&hub, "Spain"), library(&hub, "Vienna"));
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    a.tool("library_open", json!({ "path": spain }));
    assert_eq!(echo(&mut a)["library"], spain);

    // Whoever is about to change it is told first that another session is working in it, once.
    let warned = b.tool("library_open", json!({ "path": vienna }));
    assert!(warned["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Another AI session (client-a) is working in fake")), "{warned}");
    assert_eq!(hub.engine_starts().len(), 2, "the library was not changed");
    let opened = b.tool("library_open", json!({ "path": vienna }));
    assert_eq!(opened["isError"], false, "{opened}");

    assert_eq!(
        told(&mut a),
        format!(
            "The fake engine was started again on the library {vienna}, which another session opened: documents that were open in it are gone. \
             Send the call again to go on."
        )
    );
    // Once; and the session that opened it has nothing to hear.
    assert_eq!(echo(&mut a)["library"], vienna);
    assert_eq!(echo(&mut b)["library"], vienna);

    let warned = a.tool("library_close", json!({}));
    assert!(warned["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Another AI session (client-b) is working in fake")), "{warned}");
    a.tool("library_close", json!({}));
    assert_eq!(
        told(&mut b),
        "The fake engine was started again without a library, as another session closed it: documents that were open in it are gone. \
         Send the call again to go on."
    );
    assert_eq!(echo(&mut b)["library"], Value::Null);
    assert_eq!(echo(&mut a)["library"], Value::Null);

    // The same when the desktop app takes its library back.
    a.tool("library_open", json!({ "path": spain }));
    echo(&mut a);
    hub.run(&["close-library", "fake"]);
    assert_eq!(
        told(&mut a),
        "The fake engine was started again without a library, as it was closed for the desktop app: documents that were open in it are gone. \
         Send the call again to go on."
    );
}

/// Whoever opened a library, or found it open when asking for it, has it from then on, before asking
/// the engine for anything: its first call would go to the other library otherwise.
fn a_library_changed_under_the_session_that_opened_it_is_told_to_it() {
    let hub = TestHub::new("a_library_changed_under_the_session_that_opened_it_is_told_to_it");
    hub.add_app("fake");
    let (spain, vienna) = (library(&hub, "Spain"), library(&hub, "Vienna"));
    let [mut a, mut b, mut c] = ["client-a", "client-b", "client-c"].map(|name| {
        let mut session = hub.connect("fake");
        session.initialize(name);
        session
    });
    a.tool("library_open", json!({ "path": spain }));
    let open = b.tool("library_open", json!({ "path": spain }));
    assert_eq!(open["content"][0]["text"], format!("Already open: {spain}"));
    c.tool("library_open", json!({ "path": vienna }));
    let changed = format!("The fake engine was started again on the library {vienna}, which another session opened");
    let lost = told(&mut a);
    assert!(lost.starts_with(&changed), "{lost}");
    let busy = told(&mut b);
    assert!(busy.starts_with("Another AI session (client-a) is working"), "{busy}");
    let lost = told(&mut b);
    assert!(lost.starts_with(&changed), "{lost}");
    assert_eq!(echo(&mut b)["library"], vienna);
}

/// One that can't be opened costs the others their documents too: the engine is started again on
/// the library it had.
fn a_library_that_does_not_open_is_told_to_those_that_worked() {
    let hub = TestHub::new("a_library_that_does_not_open_is_told_to_those_that_worked");
    hub.add_app("fake");
    let (spain, vienna) = (library(&hub, "Spain"), library(&hub, "Vienna"));
    taken_elsewhere(&vienna);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    a.tool("library_open", json!({ "path": spain }));
    echo(&mut a);
    b.tool("library_open", json!({ "path": vienna }));
    let failed = b.tool("library_open", json!({ "path": vienna }));
    let why = failed["content"][0]["text"].as_str().unwrap_or_default();
    assert!(failed["isError"] == true && why.starts_with(&format!("Could not open {vienna}: ")) && why.contains("already open"), "{failed}");
    assert_eq!(
        told(&mut a),
        format!(
            "The fake engine was started again on the library {spain}, as {vienna} could not be opened: documents that were open in it are gone. \
             Send the call again to go on."
        )
    );
    assert_eq!(echo(&mut a)["library"], spain);

    // Nor can the one it had, any more: the engine is started all the same, with none.
    taken_elsewhere(&spain);
    assert_eq!(b.tool("library_open", json!({ "path": vienna }))["isError"], true);
    let lost = told(&mut a);
    assert!(lost.starts_with(&format!("The fake engine was started again without the library {spain}, which it could not open again (")), "{lost}");
    assert_eq!(echo(&mut a)["library"], Value::Null);
}

/// What a session lost is told in the workspace where it worked, not in the one it has moved to;
/// nor does its work follow it there.
fn a_session_is_told_of_a_lost_engine_where_it_worked() {
    let hub = TestHub::new("a_session_is_told_of_a_lost_engine_where_it_worked");
    let port = hub.add_app("fake");
    hub.stop_quiet_engines_after(0.05);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    echo(&mut a);
    wait_for_rest(&hub, port);
    a.tool("workspace_open", json!({}));
    echo(&mut a);

    // Back on the shared engine, where it did nothing lately: another session isn't told that it
    // is working there.
    a.tool("workspace_leave", json!({}));
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    echo(&mut b);
    // It still hears what happened to the documents it had there.
    a.tool("workspace_list", json!({}));
    let busy = told(&mut a);
    assert!(busy.starts_with("Another AI session (client-b) is working in fake"), "{busy}");
    let lost = told(&mut a);
    assert!(lost.starts_with("The fake engine was stopped after 3 seconds with no request"), "{lost}");
    echo(&mut a);
}

/// `app_release` by the one session still using the engine: another that worked in it earlier
/// hears that it has gone.
fn those_that_worked_are_told_when_another_lets_the_engine_go() {
    let hub = TestHub::new("those_that_worked_are_told_when_another_lets_the_engine_go");
    let port = hub.add_app("fake");
    // 9 seconds: more than a busy computer takes between two requests.
    hub.stop_quiet_engines_after(0.15);
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    echo(&mut b);
    let worked = Instant::now();
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    told(&mut a);
    // Until b's work is older than the quiet limit: the engine is a's alone by then.
    while worked.elapsed() < Duration::from_millis(9300) {
        echo(&mut a);
        thread::sleep(Duration::from_millis(100));
    }
    let released = a.tool("app_release", json!({}));
    assert!(released["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Released: the fake engine has stopped")), "{released}");
    wait_for_rest(&hub, port);
    assert_eq!(
        told(&mut b),
        "The fake engine was stopped, as another session had finished with it: documents that were open in it are gone. Send the call again to go on."
    );
    echo(&mut b);
    // Whoever let it go knows.
    echo(&mut a);
}

/// An engine at rest is started again on the library it had. While it rested, the person opened that
/// library in the desktop app: the engine starts without it then, instead of failing for every chat.
fn a_library_opened_elsewhere_meanwhile_does_not_keep_chats_out() {
    let hub = TestHub::new("a_library_opened_elsewhere_meanwhile_does_not_keep_chats_out");
    let port = hub.add_app("fake");
    // 9 seconds: once it has started again, a must ask for something before it stops anew.
    hub.stop_quiet_engines_after(0.15);
    let spain = library(&hub, "Spain");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("library_open", json!({ "path": spain }));
    echo(&mut a);
    let idle = hub.wait_for_server(port, "the engine to stop", |status| status["engine"]["state"] == "idle");
    assert_eq!(idle["library"], spain, "{idle}");
    taken_elsewhere(&spain);

    // A chat that starts now wakes the engine, and has the app's tools.
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert_eq!(hub.status(port).expect("the server answers")["library"], Value::Null);
    // The one that worked in the library hears that it isn't open, and why.
    let lost = told(&mut a);
    assert!(lost.starts_with(&format!("The fake engine was started again without the library {spain}, which it could not open again (")), "{lost}");
    assert!(lost.contains("already open in another program"), "{lost}");
    assert!(
        lost.ends_with(
            "): documents that were open in it are gone. Send the call again to go on. library_open opens the library again, once nothing else has it."
        ),
        "{lost}"
    );
    assert_eq!(echo(&mut a)["library"], Value::Null);
}

/// A change of library asks the engine to exit, as every other stop does: one that is writing its
/// catalog finishes first.
fn an_engine_has_time_to_finish_when_its_library_changes() {
    let hub = TestHub::new("an_engine_has_time_to_finish_when_its_library_changes");
    hub.engines_tidy_up();
    hub.add_app("fake");
    let spain = library(&hub, "Spain");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("library_open", json!({ "path": spain }));
    let on_spain = echo(&mut a)["pid"].as_u64().expect("a process id");
    // What is asked meanwhile waits for the next engine.
    let closing = a.request("tools/call", json!({ "name": "library_close", "arguments": {} }));
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    assert_eq!(a.answer(&closing)["result"]["isError"], false);
    assert!(hub.tidied_up(on_spain), "it was ended before it had finished");
    assert_eq!(echo(&mut a)["library"], Value::Null);
}

/// An engine that has closed its output takes nothing more, but it may take seconds to go.
fn a_request_made_as_the_engine_exits_waits_for_the_next_one() {
    let hub = TestHub::new("a_request_made_as_the_engine_exits_waits_for_the_next_one");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    // It takes 4 seconds to go. A busy computer may need longer to look at it: then it shows nothing,
    // and the next one is asked to leave.
    let mut left = 0;
    let seen_leaving = (0..5).any(|_| {
        let leaving = Process::seen(echo(&mut a)["pid"].as_u64().unwrap());
        a.tool("leave", json!({}));
        left += 1;
        hub.wait_for_server(port, "the server to see it", |status| status["engine"]["state"] != "ready");
        let still_runs = leaving.runs();
        // Its documents went with it; then the next engine answers.
        assert!(told(&mut a).starts_with("The fake engine exited on its own"));
        echo(&mut a);
        assert_eq!(hub.engine_starts().len(), left + 1);
        still_runs
    });
    assert!(seen_leaving, "the server took each engine for ready until it had exited");
}

/// The port this program was asked to serve on, and the quiet time after which to stop its engine,
/// when a test started it with `TestHub::serve_with_updates`.
pub fn asked_to_serve() -> Option<(u16, Option<Duration>)> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [role, port, quiet] = args.as_slice() else { return None };
    let quiet = Duration::from_secs(quiet.parse().ok()?);
    (role == SERVE_WITH_UPDATES).then_some((port.parse().ok()?, Some(quiet).filter(|quiet| !quiet.is_zero())))
}

/// Serves the stand-in engine as the hub does, asking for a newer version of its program every
/// moment: there is one when the test says so.
pub fn serve_with_updates(port: u16, quiet_stop: Option<Duration>) -> ExitCode {
    let update = PathBuf::from(std::env::var_os(crate::engine::RECORD_VAR).expect("where the engine writes")).with_extension("update");
    let often = Duration::from_millis(50);
    let program = std::env::current_exe().expect("this program");
    crafthub::token::load().expect("the hub has a token");
    server::run(ServerSpec {
        app: "fake".to_string(),
        port,
        engine: vec![arg(&program).to_string(), "mcp".to_string()],
        roots: Vec::new(),
        library_tools: false,
        recent: Vec::new(),
        update: Some(Arc::new(move || Ok(fs::remove_file(&update).is_ok()))),
        update_timing: UpdateTiming { grace: often, every: often, idle_check: often },
        idle_stop: None,
        quiet_stop,
        live: None,
        env: Vec::new(),
        note: None,
    });
    ExitCode::FAILURE
}

/// A session with a server of the test's own, without a bridge.
struct Connected(Raw, u64);

impl Connected {
    fn to(hub: &TestHub, port: u16) -> Connected {
        let mut session = Connected(hub.hub_connection(port).expect("the server takes connections"), 0);
        session.initialize();
        session
    }

    fn initialize(&mut self) {
        self.call("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "client", "version": "1.0" } }));
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.1 += 1;
        self.0.send(&json!({ "jsonrpc": "2.0", "id": self.1, "method": method, "params": params }));
        self.0.answer(&json!(self.1)).expect("the server answers")["result"].clone()
    }

    fn tool(&mut self, name: &str, arguments: Value) -> Value {
        self.call("tools/call", json!({ "name": name, "arguments": arguments }))
    }

    fn echo(&mut self) -> Value {
        self.tool("echo", json!({ "text": "hello" }))
    }

    /// Where the server says the session is as it calls a tool: what a bridge keeps, to say after
    /// its connection is lost.
    fn place_after(&mut self, tool: &str) -> Value {
        let params = json!({ "name": tool, "arguments": { "text": "hello" } });
        self.0.send(&json!({ "jsonrpc": "2.0", "id": "moves", "method": "tools/call", "params": params }));
        loop {
            let message = self.0.read().expect("the server says where the session is");
            if message["method"] == "hub/workspace" {
                return message["params"].clone();
            }
        }
    }
}

/// A newer version of the app's tool is taken up once nobody is connected, so that no chat loses
/// its documents to an update.
fn an_updated_engine_is_started_once_no_session_is_connected() {
    let hub = TestHub::new("an_updated_engine_is_started_once_no_session_is_connected");
    let port = hub.serve_with_updates(0);
    let mut session = Connected::to(&hub, port);
    let before = content(&session.echo())["pid"].clone();
    hub.publish_an_update();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(content(&session.echo())["pid"], before);
    assert_eq!(hub.status(port).expect("the server answers")["engine"]["restarts"], 0);

    drop(session);
    hub.wait_for_server(port, "the engine to restart on the update", |status| status["engine"]["restarts"] == 1 && status["engine"]["state"] == "ready");
    assert_eq!(hub.engine_starts().len(), 2);
    // Nothing newer since: no more restarts.
    thread::sleep(Duration::from_millis(500));
    assert_eq!(hub.status(port).expect("the server answers")["engine"]["restarts"], 1);
}

/// An engine that was stopped and started again since the update already is the new version: it
/// isn't started again for it, under whoever has left documents in it.
fn an_engine_started_since_the_update_is_left_running() {
    let hub = TestHub::new("an_engine_started_since_the_update_is_left_running");
    let port = hub.serve_with_updates(3);
    let mut session = Connected::to(&hub, port);
    session.echo();
    hub.publish_an_update();
    hub.wait_for_server(port, "the quiet engine to stop", |status| status["engine"]["state"] == "idle" && status["engine"]["pid"] == 0);
    assert_eq!(session.echo()["isError"], true, "its documents went with the engine before");
    assert_eq!(session.echo()["isError"], false);
    let starts = hub.engine_starts().len();
    drop(session);
    // The server looks for this moment 20 times a second.
    thread::sleep(Duration::from_millis(700));
    assert_eq!(hub.status(port).expect("the server answers")["engine"]["restarts"], 0);
    assert_eq!(hub.engine_starts().len(), starts);
}

/// That one was never at rest, where the server could see that its next start is on the new version.
fn an_engine_started_again_after_a_crash_is_the_updated_one_too() {
    let hub = TestHub::new("an_engine_started_again_after_a_crash_is_the_updated_one_too");
    let port = hub.serve_with_updates(0);
    let mut session = Connected::to(&hub, port);
    hub.publish_an_update();
    session.tool("crash", json!({}));
    hub.wait_for_server(port, "the engine to start again", |status| status["engine"]["restarts"] == 1 && status["engine"]["state"] == "ready");
    drop(session);
    thread::sleep(Duration::from_millis(700));
    assert_eq!(hub.status(port).expect("the server answers")["engine"]["restarts"], 1, "the one after the crash");
}

/// Why it ended is the last thing an engine says, and it may still be on its way when the engine
/// has already exited.
fn an_engine_that_ends_at_once_is_reported_with_its_reason() {
    let hub = TestHub::new("an_engine_that_ends_at_once_is_reported_with_its_reason");
    hub.add_app("fake");
    hub.refuse_engine_starts_at_length();
    let said = hub.run_failing(&["restart", "fake"]);
    assert!(said.contains("The engine exited (code 3): fake-engine: thing 400 fake-engine: told not to start"), "{said}");
}

/// A connection that was lost, and the server that had it goes on: its session's documents are
/// where they were.
fn a_session_back_on_the_same_server_has_lost_nothing() {
    let hub = TestHub::new("a_session_back_on_the_same_server_has_lost_nothing");
    let port = hub.add_app("fake");
    hub.run(&["restart", "fake"]);
    let mut before = Connected::to(&hub, port);
    let on_shared = before.place_after("echo");
    let shared = content(&before.echo())["pid"].clone();
    before.tool("workspace_open", json!({}));
    let on_private = before.place_after("echo");
    let apart = content(&before.echo())["pid"].clone();
    drop(before);

    let mut back = Connected::to(&hub, port);
    assert_eq!(back.call("hub/workspace", on_private.clone()), json!({ "workspace": "w1", "instance": on_private["instance"] }));
    assert_eq!(content(&back.echo())["pid"], apart);
    drop(back);

    let mut back = Connected::to(&hub, port);
    assert_eq!(back.call("hub/workspace", on_shared.clone()), json!({ "workspace": "shared", "instance": on_shared["instance"] }));
    assert_eq!(content(&back.echo())["pid"], shared);
    drop(back);

    // What becomes of that engine from now on, it hears.
    let mut back = Connected::to(&hub, port);
    back.call("hub/workspace", on_shared);
    let mut other = Connected::to(&hub, port);
    hub.wait_for_server(port, "the sessions before to have left", |status| status["sessions"] == 2);
    // It is at work there as before: the other is told so first.
    let told = other.echo();
    assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("Another AI session (client) is working")), "{told}");
    other.tool("leave", json!({}));
    drop(other);
    hub.wait_for_server(port, "the engine and the session that sent it away to go", |status| status["sessions"] == 1 && status["engine"]["state"] == "idle");
    let told = back.echo();
    assert_eq!(told["isError"], true, "{told}");
    assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.contains("documents that were open in it are gone")), "{told}");
    assert_eq!(back.echo()["isError"], false);
}

/// It asks to be put back in its private workspace without waiting to hear that it is connected: the
/// server counted nobody there, itself included, and stopped reading what the session sent.
fn a_session_back_before_the_server_counts_it_is_answered() {
    let hub = TestHub::new("a_session_back_before_the_server_counts_it_is_answered");
    let port = hub.add_app("fake");
    hub.run(&["restart", "fake"]);
    let mut before = Connected::to(&hub, port);
    before.tool("workspace_open", json!({}));
    let on_private = before.place_after("echo");
    let apart = content(&before.echo())["pid"].clone();
    drop(before);
    hub.wait_for_server(port, "the session before to have left", |status| status["sessions"] == 0);

    let mut back = Connected(hub.hub_connection(port).expect("the server takes connections"), 0);
    assert_eq!(back.call("hub/workspace", on_private.clone()), json!({ "workspace": "w1", "instance": on_private["instance"] }));
    back.initialize();
    assert_eq!(content(&back.echo())["pid"], apart);
}

/// The server went on, but not the engine the session had worked in: another one is running by the
/// time the session is back.
fn a_session_back_on_the_same_server_hears_what_became_of_its_engine() {
    let hub = TestHub::new("a_session_back_on_the_same_server_hears_what_became_of_its_engine");
    let port = hub.add_app("fake");
    hub.run(&["restart", "fake"]);
    let mut on_shared = Connected::to(&hub, port);
    let shared = on_shared.place_after("echo");
    drop(on_shared);
    let mut apart = Connected::to(&hub, port);
    let mut stays = Connected::to(&hub, port);
    apart.tool("workspace_open", json!({}));
    stays.tool("workspace_open", json!({ "name": "w1" }));
    let private = apart.place_after("echo");
    drop(apart);

    let ends = |session: &mut Connected, engine: &dyn Fn(&Value) -> Value| {
        session.tool("leave", json!({}));
        hub.wait_for_server(port, "the engine to go", |status| engine(status) == "idle");
    };
    ends(&mut stays, &|status| status["workspaces"][0]["state"].clone());
    let mut other = Connected::to(&hub, port);
    ends(&mut other, &|status| status["engine"]["state"].clone());
    drop(other);
    hub.wait_for_server(port, "all but one to have left", |status| status["sessions"] == 1);

    for place in [shared, private] {
        // Connecting starts the shared engine again, and coming back to it a private one.
        let mut back = Connected::to(&hub, port);
        assert_eq!(back.call("hub/workspace", place.clone()), json!({ "workspace": place["name"], "instance": place["instance"] }));
        let told = back.echo();
        assert_eq!(told["isError"], true, "{place}: {told}");
        assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.starts_with("The fake engine exited on its own")), "{told}");
        assert_eq!(back.echo()["isError"], false);
    }
}

/// The first one back opens the workspace again, empty: the others don't take its engine for the
/// one they shared. And what a session has yet to hear, it hears also after its connection is lost
/// once more.
fn a_workspace_that_ended_meanwhile_is_told_to_all_who_come_back() {
    let hub = TestHub::new("a_workspace_that_ended_meanwhile_is_told_to_all_who_come_back");
    let port = hub.add_app("fake");
    // 1.2 seconds with no session.
    hub.stop_idle_engines_after(0.02);
    // Without one connected, the server would end too. This one starts it, however long it takes.
    let mut stays = hub.connect("fake");
    stays.initialize("client-stays");
    let (mut first, mut second) = (Connected::to(&hub, port), Connected::to(&hub, port));
    first.tool("workspace_open", json!({}));
    second.tool("workspace_open", json!({ "name": "w1" }));
    let places = [first.place_after("echo"), second.place_after("echo")];
    drop((first, second));
    hub.wait_for_server(port, "the empty workspace to end", |status| status["workspaces"] == json!([]));

    let [mut first, mut second] = places.map(|place| {
        let mut back = Connected::to(&hub, port);
        let now = back.call("hub/workspace", place);
        assert_eq!(now["workspace"], "w1");
        let mut again = Connected::to(&hub, port);
        assert_eq!(again.call("hub/workspace", json!({ "name": "w1", "instance": now["instance"] })), now);
        again
    });
    for session in [&mut first, &mut second] {
        let told = session.echo();
        assert_eq!(told["isError"], true, "{told}");
        assert!(told["content"][0]["text"].as_str().is_some_and(|text| text.contains("documents that were open in it are gone")), "{told}");
        assert_eq!(session.echo()["isError"], false);
    }
}

/// After a restart: every session that worked on the server before hears once that its documents
/// went with it, in the shared engine as in a private one, whoever comes back first.
fn a_session_from_another_server_is_told_what_it_lost_with_it() {
    let hub = TestHub::new("a_session_from_another_server_is_told_what_it_lost_with_it");
    let port = hub.add_app("fake");
    hub.run(&["restart", "fake"]);
    let mut first = Connected::to(&hub, port);
    let mut second = Connected::to(&hub, port);
    let text = |answer: Value| answer["content"][0]["text"].as_str().unwrap_or_default().to_string();
    for session in [&mut first, &mut second] {
        session.call("hub/workspace", json!({ "name": "w7", "instance": "another" }));
        let lost = "The fake server restarted, and workspace `w7` came back empty: the documents open in it are gone. Send the call again to go on.";
        assert_eq!(text(session.echo()), lost);
        assert_eq!(session.echo()["isError"], false);
    }
    // A bridge from before servers had an instance says none.
    let mut older = Connected::to(&hub, port);
    older.call("hub/workspace", json!({ "name": "w7" }));
    assert_eq!(older.echo()["isError"], true);

    let mut worked = Connected::to(&hub, port);
    worked.call("hub/workspace", json!({ "name": "shared", "instance": "another" }));
    let lost = "The fake server restarted: the documents that were open in its engine are gone. Send the call again to go on.";
    assert_eq!(text(worked.echo()), lost);
    assert_eq!(worked.echo()["isError"], false);
}

/// It is told whenever that changes: the shared engine counts once its session has worked there,
/// until it lets the app go. The start of the engine it worked on is told with the server.
fn a_bridge_knows_which_server_has_its_sessions_documents() {
    let hub = TestHub::new("a_bridge_knows_which_server_has_its_sessions_documents");
    let port = hub.add_app("fake");
    hub.run(&["restart", "fake"]);
    let mut session = Connected::to(&hub, port);
    session.call("tools/list", json!({}));
    let instance = session.call("hub/workspace", json!({}))["instance"].clone();
    assert!(instance.as_str().is_some_and(|instance| !instance.is_empty()), "{instance}");
    let on_its_engine = |start: u64| format!("{}.{start}", instance.as_str().unwrap_or_default());
    assert_eq!(session.place_after("echo"), json!({ "name": "shared", "instance": on_its_engine(1) }));
    assert_eq!(session.place_after("workspace_open"), json!({ "name": "w1", "instance": instance }));
    assert_eq!(session.place_after("echo"), json!({ "name": "w1", "instance": on_its_engine(2) }));
    assert_eq!(session.place_after("workspace_leave"), json!({ "name": "shared", "instance": on_its_engine(1) }));
    assert_eq!(session.place_after("app_release"), json!({ "name": "shared" }));
}

/// An engine may take a minute to get ready. Whoever asked for a private one waits for it: given up
/// on earlier, it would be ended, and start from nothing each time it's asked for.
fn a_private_engine_that_starts_slowly_is_waited_for() {
    let hub = TestHub::new("a_private_engine_that_starts_slowly_is_waited_for");
    hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    // Longer than any request waits for the shared engine.
    hub.engines_take_to_start(Duration::from_secs(26));
    let opening = a.request("tools/call", json!({ "name": "workspace_open", "arguments": {} }));
    thread::sleep(Duration::from_secs(20));
    let opened = a.answer(&opening);
    assert_eq!(opened["result"]["isError"], false, "{opened}");
    echo(&mut a);
}

/// The person stops the call as the engine starts: the assistant takes it that nothing was opened,
/// so its next call is for the engine it was on. The one nobody waits for doesn't stay either.
fn a_private_engine_given_up_on_as_it_starts_leaves_the_session_where_it_is() {
    let hub = TestHub::new("a_private_engine_given_up_on_as_it_starts_leaves_the_session_where_it_is");
    let port = hub.add_app("fake");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let shared = echo(&mut a)["pid"].clone();
    // Long enough to be seen at it on a busy computer.
    hub.engines_take_to_start(Duration::from_secs(8));
    let opening = a.request("tools/call", json!({ "name": "workspace_open", "arguments": {} }));
    hub.wait_for_server(port, "the private engine to be starting", |status| status["workspaces"][0]["state"] == "starting");
    a.send(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": opening } }));
    assert_eq!(echo(&mut a)["pid"], shared);
    hub.wait_for_server(port, "the private engine to go", |status| status["workspaces"] == json!([]));

    // The same when the session itself goes.
    a.request("tools/call", json!({ "name": "workspace_open", "arguments": {} }));
    hub.wait_for_server(port, "another private engine to be starting", |status| status["workspaces"][0]["state"] == "starting");
    drop(a);
    hub.wait_for_server(port, "that one to go too", |status| status["workspaces"] == json!([]));
}

/// Two engines writing one catalog would spoil it.
fn a_library_is_free_once_the_private_engine_that_had_it_has_exited() {
    let hub = TestHub::new("a_library_is_free_once_the_private_engine_that_had_it_has_exited");
    hub.add_app("fake");
    let spain = library(&hub, "Spain");
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    a.tool("workspace_open", json!({}));
    a.tool("library_open", json!({ "path": spain }));
    let apart = Process::seen(echo(&mut a)["pid"].as_u64().unwrap());
    // It takes its time to exit; the shared one won't.
    hub.engines_ignore_closed_input();
    a.tool("app_release", json!({}));
    wait_for("the engine to stay with its input closed", || {
        let log = fs::read_to_string(hub.home.join("logs").join("fake.log")).unwrap_or_default();
        log.contains("input closed, staying anyway").then_some(())
    });
    hub.engines_heed_closed_input();
    let opened = a.tool("library_open", json!({ "path": spain }));
    assert_eq!(opened["isError"], false, "{opened}");
    assert!(!apart.runs(), "two engines have the library");
    assert_eq!(echo(&mut a)["library"], spain);
}
