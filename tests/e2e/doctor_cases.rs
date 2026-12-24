//! `crafthub doctor`: the whole report, word for word, for an app in each of the states it can be
//! in, and what it says there is to do about what is wrong.

use crate::scenarios::Test;
use crate::support::{arg, use_test_client, wait_for, TestHub};
use serde_json::json;
use std::fs;

pub const ALL: &[Test] = &[
    ("the_doctors_report_reads_as_ever", the_doctors_report_reads_as_ever),
    ("the_doctor_says_what_to_do_about_a_client_it_cant_read", the_doctor_says_what_to_do_about_a_client_it_cant_read),
    ("the_doctor_names_a_mistyped_setting_and_a_change_keeps_it", the_doctor_names_a_mistyped_setting_and_a_change_keeps_it),
];

/// The report with what is different on each run, or computer, named instead.
fn masked(hub: &TestHub, report: &str, names: &[(u16, &str)]) -> String {
    let mut text = report.replace("\r\n", "\n");
    for (path, name) in [(hub.engine(), "<engine>"), (hub.home.as_path(), "<hub>"), (hub.user.as_path(), "<user>")] {
        text = text.replace(arg(path), name);
    }
    // The stand-in desktop app has a name of its own on each run.
    let window = format!("{}{}", arg(hub.home.parent().unwrap()), std::path::MAIN_SEPARATOR);
    text = text.lines().map(|line| line.split_once(&window).map_or(line.to_string(), |(before, _)| format!("{before}<window>"))).collect::<Vec<_>>().join("\n");
    text = text.replace(std::path::MAIN_SEPARATOR, "/");
    // A number after a lead; and a time.
    let without_number = |text: &str, lead: &str| {
        let mut parts = text.split(lead);
        let mut said = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let rest = part.trim_start_matches(|c: char| c.is_ascii_digit() || (lead == ", up " && matches!(c, 'm' | 's' | ' ')));
            said = format!("{said}{lead}{}{rest}", if rest == part { "" } else { "#" });
        }
        said
    };
    // Before the ports: a process id may be the same number as one.
    text = without_number(&text, "(pid ");
    for (port, name) in names {
        text = text.replace(&port.to_string(), name);
    }
    text = text.replace(crafthub::VERSION, "<version>");
    for lead in ["MCP test  ", " tools in ", " connected · ", ") · ", ", up ", "agents use it (port "] {
        text = without_number(&text, lead);
    }
    let stamped = |line: &str| if line.starts_with("DIAGNOSIS") { format!("{}<time>", &line[..line.rfind("  ").unwrap() + 2]) } else { line.to_string() };
    text.lines().map(|line| stamped(line).trim_end().to_string()).collect::<Vec<_>>().join("\n")
}

/// The reports in `doctor_reports.txt`: each state after `=== `, then what is printed in it.
const REPORTS: &str = include_str!("doctor_reports.txt");

fn the_doctors_report_reads_as_ever() {
    let mut said: Vec<(&str, String)> = Vec::new();

    // An app and its live server, which has a control port.
    let hub = TestHub::new("the_doctors_report_reads_as_ever");
    let (port, live_port, control) = hub.add_live_app("fake");
    let names = [(live_port, "<live port>"), (control, "<control port>"), (port, "<port>")];
    let report = |id: &str| masked(&hub, &hub.run(&["doctor", id]), &names);
    hub.run(&["clients", "off", "claude-code"]);
    said.push(("no client is enabled", report("fake")));
    use_test_client(&hub);
    said.push(("the client doesn't have it", report("fake")));
    hub.run(&["on", "fake"]);
    let work = hub.user.join("Work");
    fs::create_dir_all(&work).unwrap();
    hub.run(&["root", "fake", arg(&work)]);
    let mut a = hub.connect("fake");
    a.initialize("client-a");
    let mut b = hub.connect("fake");
    b.initialize("client-b");
    b.tool("workspace_open", json!({}));
    said.push(("it runs, with chats", report("fake")));
    hub.stop_quiet_engines_after(20.0);
    said.push(("a setting has changed since it started", report("fake")));
    said.push(("a live server that is off, its app closed", report("fake-live")));
    hub.run(&["on", "fake-live"]);
    hub.run(&["restart", "fake-live"]);
    said.push(("a live server that waits for its app", report("fake-live")));
    let mut c = hub.connect("fake-live");
    c.initialize("client-c");
    c.tool("echo", json!({ "text": "hello" }));
    said.push(("a live server in its open app", report("fake-live")));

    // An app whose window is found by its tool.
    let window = TestHub::new("the_doctors_report_reads_as_ever_window");
    let live_port = window.add_window_app("fake");
    let report = |id: &str| masked(&window, &window.run(&["doctor", id]), &[(live_port, "<live port>")]);
    use_test_client(&window);
    let work = window.user.join("Work");
    fs::create_dir_all(&work).unwrap();
    window.run(&["root", "fake", arg(&work)]);
    window.let_agents_in(true);
    window.run(&["on", "fake-live"]);
    said.push(("a live server whose app's window isn't open", report("fake-live")));
    let mut a = window.connect("fake-live");
    a.initialize("client-a");
    a.tool("echo", json!({ "text": "hello" }));
    said.push(("a live server in a window that lets agents in", report("fake-live")));
    window.let_agents_in(false);
    let kept_out = || Some(report("fake-live")).filter(|report| report.contains("doesn't let agents use it"));
    said.push(("a live server in a window that keeps agents out", wait_for("the window to keep agents out", kept_out)));

    // An app with libraries whose engine doesn't start, and whose name another server has.
    let failing = TestHub::new("the_doctors_report_reads_as_ever_failing");
    let port = failing.add_app_like("fake", "lightcraft");
    let report = |id: &str| masked(&failing, &failing.run(&["doctor", id]), &[(port, "<port>")]);
    let theirs = use_test_client(&failing);
    fs::write(&theirs, json!({ "mcpServers": { "fake": { "command": "npx", "args": ["theirs"] } } }).to_string()).unwrap();
    failing.run(&["restart", "fake"]);
    said.push(("an app with libraries that is only another's name in the client", report("fake")));
    failing.refuse_engine_starts();
    // The server may see the engine end before it has read its last words.
    let refused = || {
        failing.run_failing(&["restart", "fake"]);
        Some(report("fake")).filter(|report| report.matches("(code 3): fake-engine: told not to start").count() == 2)
    };
    said.push(("an engine that doesn't start", wait_for("the engine's last words", refused)));
    let said: String = said.iter().map(|(what, report)| format!("=== {what}\n{report}\n")).collect();
    let expected = REPORTS.replace("\r\n", "\n");
    if said != expected {
        // The whole of it, to read, and to replace the file with when it is meant to change.
        let now = std::env::temp_dir().join("crafthub-doctor-reports.txt");
        fs::write(&now, &said).unwrap();
        let line = said.lines().zip(expected.lines()).position(|(now, before)| now != before).unwrap_or(0);
        let (now_says, before) = (said.lines().nth(line), expected.lines().nth(line));
        panic!("line {} of tests/e2e/doctor_reports.txt:\n  was {before:?}\n  is  {now_says:?}\nThe whole of it as it is now: {}", line + 1, now.display());
    }
}

/// A client whose settings are cut short may have the app or not: all is well is no answer.
fn the_doctor_says_what_to_do_about_a_client_it_cant_read() {
    let hub = TestHub::new("the_doctor_says_what_to_do_about_a_client_it_cant_read");
    hub.add_app("fake");
    let client = use_test_client(&hub);
    hub.run(&["on", "fake"]);
    fs::write(&client, "{ not json").unwrap();
    let report = hub.run(&["doctor", "fake"]);
    assert!(report.contains(&format!("[??]  Client    e2e: its settings ({}) could not be read", client.display())), "{report}");
    assert!(report.contains(&format!("   • Put right or move away {}", client.display())), "{report}");
    assert!(!report.contains("all is well"), "{report}");
}

/// Written by hand under an app's table, with a letter missing: it does nothing, and nothing else
/// would say so. The hub's own changes to the file leave it there, with its comment.
fn the_doctor_names_a_mistyped_setting_and_a_change_keeps_it() {
    let hub = TestHub::new("the_doctor_names_a_mistyped_setting_and_a_change_keeps_it");
    let port = hub.add_app("fake");
    let file = hub.home.join("config.toml");
    let line = format!("port = {port}");
    let text = fs::read_to_string(&file).unwrap().replace(&line, &format!("{line}\n# It stays on.\nidle_stop_minute = 0"));
    fs::write(&file, &text).unwrap();

    let report = hub.run(&["doctor", "fake"]);
    assert!(
        report.contains("[!!]  Settings  config.toml has settings this version doesn't know, which do nothing: `idle_stop_minute` in [apps.fake]"),
        "{report}"
    );
    assert!(report.contains(&format!("Look at how these are spelled in {}: `idle_stop_minute` in [apps.fake].", file.display())), "{report}");

    hub.run(&["clients", "off", "claude-code"]);
    let now = fs::read_to_string(&file).unwrap();
    assert_eq!(now.lines().filter(|line| !line.starts_with("clients = ")).collect::<Vec<_>>(), text.lines().collect::<Vec<_>>(), "{now}");
}
