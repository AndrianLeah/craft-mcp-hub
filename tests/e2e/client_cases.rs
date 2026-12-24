//! The AI clients' files, and what turning an app on puts in them. What must never happen: a file
//! broken or left with a dead entry, or something of the person's own lost.

use crate::scenarios::Test;
use crate::support::{add_client, arg, config_file, is_hub_program, let_go_of, listed, port_in_use, servers_in, settings, use_test_client, wait_for, TestHub};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use std::{fs, thread};

pub const ALL: &[Test] = &[
    ("zed_settings_keep_their_comments", zed_settings_keep_their_comments),
    ("someone_elses_entry_is_replaced_once_with_a_copy_kept", someone_elses_entry_is_replaced_once_with_a_copy_kept),
    ("turning_off_leaves_someone_elses_entry_alone", turning_off_leaves_someone_elses_entry_alone),
    ("a_client_keeps_its_five_newest_copies", a_client_keeps_its_five_newest_copies),
    ("enabling_a_client_keeps_its_file_from_before_the_hub", enabling_a_client_keeps_its_file_from_before_the_hub),
    ("a_client_described_again_takes_its_servers_along", a_client_described_again_takes_its_servers_along),
    ("claude_code_gets_the_apps_through_its_own_program", claude_code_gets_the_apps_through_its_own_program),
    ("a_server_claude_code_refuses_takes_nothing_away", a_server_claude_code_refuses_takes_nothing_away),
    ("an_app_registered_by_the_hub_from_elsewhere_is_on", an_app_registered_by_the_hub_from_elsewhere_is_on),
    ("a_client_turned_off_is_left_as_it_was_found", a_client_turned_off_is_left_as_it_was_found),
    ("a_toml_client_gets_a_table_of_its_own", a_toml_client_gets_a_table_of_its_own),
    ("a_described_client_keeps_its_comments_and_an_unknown_format_is_said", a_described_client_keeps_its_comments_and_an_unknown_format_is_said),
    ("removing_an_app_finishes_when_a_clients_file_cant_be_read", removing_an_app_finishes_when_a_clients_file_cant_be_read),
    ("a_broken_file_that_cant_have_the_app_fails_nothing", a_broken_file_that_cant_have_the_app_fails_nothing),
    ("a_described_client_with_a_broken_file_can_be_forgotten", a_described_client_with_a_broken_file_can_be_forgotten),
    ("on_starts_nothing_when_the_only_clients_file_is_broken", on_starts_nothing_when_the_only_clients_file_is_broken),
    ("on_registers_where_it_can_and_says_where_it_could_not", on_registers_where_it_can_and_says_where_it_could_not),
    ("on_says_where_it_could_not_register_when_the_engine_fails_too", on_says_where_it_could_not_register_when_the_engine_fails_too),
    ("on_without_a_client_says_how_to_enable_one", on_without_a_client_says_how_to_enable_one),
];

/// A built-in client whose settings have comments: Zed's, as Zed starts them. Turning an app on
/// adds only its entry, and turning it off gives back the file as it was.
fn zed_settings_keep_their_comments() {
    let hub = TestHub::new("zed_settings_keep_their_comments");
    // %APPDATA%\Zed on Windows; ~/.config/zed on macOS, and the XDG config folder on Linux.
    let dir = if cfg!(windows) { hub.user.join("AppData").join("Roaming").join("Zed") } else { hub.user.join(".config").join("zed") };
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    let before = "// Zed settings\n//\n// For information on how to configure Zed, see the Zed\n// documentation: https://zed.dev/docs/configuring-zed\n{\n  \"ui_font_size\": 16, // big\n  \"buffer_font_size\": 15\n}\n";
    fs::write(&file, before).unwrap();
    hub.run(&["clients", "off", "claude-code"]);
    let clients: Value = serde_json::from_str(&hub.run(&["clients", "--json"])).unwrap();
    let zed = clients.as_array().unwrap().iter().find(|client| client["id"] == "zed").cloned().unwrap_or_default();
    assert_eq!(zed["found"], true, "{zed}");
    hub.run(&["clients", "on", "zed"]);
    hub.add_app("fake");

    hub.run(&["on", "fake"]);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.starts_with("// Zed settings\n//\n// For information"), "{after}");
    assert!(after.contains("\"ui_font_size\": 16, // big"), "{after}");
    let parsed: Value = serde_json::from_str(&after.lines().filter(|line| !line.starts_with("//")).collect::<Vec<_>>().join("\n").replace(", // big", ","))
        .unwrap_or_else(|e| panic!("not JSON once the comments are out ({e}): {after}"));
    let entry = &parsed["context_servers"]["fake"];
    assert_eq!(entry["args"], json!(["connect", "fake"]), "{after}");
    let command = entry["command"].as_str().unwrap_or_else(|| panic!("no command in {after}"));
    assert_eq!(fs::canonicalize(command).ok(), fs::canonicalize(hub.program()).ok(), "{after}");
    let shown = listed(&hub, "fake");
    assert_eq!(shown["state"], "On", "{shown}");

    hub.run(&["off", "fake"]);
    let off = fs::read_to_string(&file).unwrap();
    assert!(!off.contains("\"fake\""), "{off}");
    assert!(off.starts_with("// Zed settings\n") && off.contains("\"ui_font_size\": 16, // big"), "{off}");
}

/// The copies of a client's settings file in the hub's backup folder, oldest first.
fn backups(hub: &TestHub, client: &str) -> Vec<String> {
    let prefix = format!("{client}-");
    let mut names: Vec<String> = fs::read_dir(hub.home.join("backup"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.strip_prefix(&prefix).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())))
        .collect();
    names.sort();
    names
}

/// The servers in a client's settings file, with the hub's program written as the tests write it.
fn registered_in(hub: &TestHub, file: &Path) -> Value {
    let mut servers = servers_in(file);
    for (_, server) in servers.as_object_mut().into_iter().flatten() {
        if server["command"].as_str().is_some_and(|command| is_hub_program(hub, command)) {
            server["command"] = json!(arg(hub.program()));
        }
    }
    servers
}

/// A server of someone else's under the app's name is replaced when the app is turned on, with the
/// file as it was kept in the hub's backup folder. Registering again changes nothing: the file
/// isn't written, and no second copy is made.
fn someone_elses_entry_is_replaced_once_with_a_copy_kept() {
    let hub = TestHub::new("someone_elses_entry_is_replaced_once_with_a_copy_kept");
    hub.run(&["clients", "off", "claude-code"]);
    let client = hub.user.join("e2e-client").join("mcp.json");
    fs::create_dir_all(client.parent().unwrap()).unwrap();
    let original = "{\n  \"mcpServers\": {\n    \"fake\": {\n      \"command\": \"node\",\n      \"args\": [\"fake-server.js\"]\n    },\n    \"keep\": {\n      \"command\": \"npx\",\n      \"args\": [\"keep\"]\n    }\n  }\n}\n";
    fs::write(&client, original).unwrap();
    add_client(&hub, "e2e", &client, true);
    let port = hub.add_app("fake");
    let before = listed(&hub, "fake");
    assert_eq!((&before["state"], &before["detail"]), (&json!("Other setup"), &json!("registered by node")), "{before}");
    assert_eq!(backups(&hub, "e2e"), Vec::<String>::new(), "enabling the client changed its file");

    hub.run(&["on", "fake"]);
    let servers = servers_in(&client);
    assert_eq!(servers["fake"]["args"], json!(["connect", "fake"]), "{servers}");
    assert!(servers["fake"]["command"].as_str().is_some_and(|command| is_hub_program(&hub, command)), "{servers}");
    assert_eq!(servers["keep"], json!({ "command": "npx", "args": ["keep"] }), "{servers}");
    let copies = backups(&hub, "e2e");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(fs::read_to_string(hub.home.join("backup").join(&copies[0])).unwrap(), original);
    hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");

    // A moment later, so that a rewrite would have a new time.
    thread::sleep(Duration::from_millis(1100));
    let registered = fs::read(&client).unwrap();
    let written = fs::metadata(&client).and_then(|meta| meta.modified()).unwrap();
    hub.run(&["on", "fake"]);
    hub.run(&["clients", "on", "e2e"]);
    assert_eq!(fs::read(&client).unwrap(), registered);
    assert_eq!(fs::metadata(&client).and_then(|meta| meta.modified()).unwrap(), written, "the file was written again");
    assert_eq!(backups(&hub, "e2e"), copies);
}

/// The apps were registered by the hub from another folder, as before it was reinstalled: they are on
/// while that copy is there, the diagnosis says which one a client starts, and turning one on again
/// moves it to this hub, with what the person added to it.
fn an_app_registered_by_the_hub_from_elsewhere_is_on() {
    let hub = TestHub::new("an_app_registered_by_the_hub_from_elsewhere_is_on");
    let client = use_test_client(&hub);
    hub.add_app("fake");
    let old = hub.user.join("Old place").join(hub.program().file_name().unwrap());
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    fs::write(&old, "").unwrap();
    let from_old = json!({ "command": arg(&old), "args": ["connect", "fake"], "autoApprove": ["echo"] });
    fs::write(&client, json!({ "mcpServers": { "fake": from_old } }).to_string()).unwrap();

    assert_eq!(listed(&hub, "fake")["state"], "Ready");
    assert!(hub.run(&["doctor", "fake"]).contains(&format!("e2e: registered, but it starts the crafthub at {}", old.display())));
    // It counts as one that is on, for another client too.
    let other = hub.user.join("other-client").join("mcp.json");
    add_client(&hub, "other", &other, true);
    assert_eq!(registered_in(&hub, &other)["fake"]["command"], arg(hub.program()));

    // With that copy gone, this client can't start it.
    fs::remove_file(&old).unwrap();
    assert_eq!(listed(&hub, "fake")["missingIn"], "not in e2e", "{}", listed(&hub, "fake"));
    hub.run(&["on", "fake"]);
    assert_eq!(registered_in(&hub, &client), json!({ "fake": { "command": arg(hub.program()), "args": ["connect", "fake"], "autoApprove": ["echo"] } }));

    // Taken out from there too.
    fs::write(&client, json!({ "mcpServers": { "fake": from_old } }).to_string()).unwrap();
    hub.run(&["off", "fake"]);
    assert_eq!(servers_in(&client), json!({}));
}

/// Turning an app off takes out only the hub's own entry: a server of someone else's under the
/// same name stays, in a client that isn't enabled and in one that is.
fn turning_off_leaves_someone_elses_entry_alone() {
    let hub = TestHub::new("turning_off_leaves_someone_elses_entry_alone");
    let client = use_test_client(&hub);
    let theirs = hub.user.join("other-client").join("mcp.json");
    fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    let other = "{\n  \"mcpServers\": {\n    \"fake\": {\n      \"command\": \"node\",\n      \"args\": [\"fake-server.js\"]\n    }\n  }\n}\n";
    fs::write(&theirs, other).unwrap();
    add_client(&hub, "other", &theirs, false);
    let port = hub.add_app("fake");

    hub.run(&["on", "fake"]);
    assert_eq!(servers_in(&client)["fake"]["args"], json!(["connect", "fake"]));
    assert_eq!(fs::read_to_string(&theirs).unwrap(), other, "a client that isn't enabled was changed");
    hub.run(&["off", "fake"]);
    assert_eq!(servers_in(&client), json!({}));
    assert_eq!(fs::read_to_string(&theirs).unwrap(), other);
    assert!(let_go_of(port), "the server still runs");

    // The person puts a server of their own under the name in the enabled client: `off` keeps it.
    hub.run(&["on", "fake"]);
    fs::write(&client, other).unwrap();
    hub.run(&["off", "fake"]);
    assert_eq!(fs::read_to_string(&client).unwrap(), other);
    assert!(let_go_of(port), "the server still runs");
    assert_eq!(backups(&hub, "other"), Vec::<String>::new());
}

/// Each change to a client's file keeps a copy of it as it was, and only the five newest copies of
/// that client: another client's copies, and files that only look like copies, are left alone.
fn a_client_keeps_its_five_newest_copies() {
    let hub = TestHub::new("a_client_keeps_its_five_newest_copies");
    let client = use_test_client(&hub);
    let original = "{\n  \"mcpServers\": {}\n}\n";
    fs::write(&client, original).unwrap();
    let backup = hub.home.join("backup");
    fs::create_dir_all(&backup).unwrap();
    let old: Vec<String> = (0..6).map(|n| format!("e2e-20200101-00000{n}-mcp.json")).collect();
    let others = ["cursor-20200101-000000-mcp.json", "e2e-notes.txt"];
    for name in old.iter().map(String::as_str).chain(others) {
        fs::write(backup.join(name), "an old copy").unwrap();
    }
    hub.add_app("fake");

    hub.run(&["on", "fake"]);
    let kept = backups(&hub, "e2e");
    assert_eq!(kept.len(), 5, "{kept:?}");
    assert_eq!(kept[..4], old[2..], "{kept:?}");
    let new = &kept[4];
    assert!(new.as_str() > old[5].as_str() && new.ends_with("-mcp.json"), "{kept:?}");
    assert_eq!(fs::read_to_string(backup.join(new)).unwrap(), original);
    for name in others {
        assert!(backup.join(name).exists(), "{name} was deleted");
    }
}

/// Enabling a client registers every app that is on with one change to its file: the one copy kept
/// is the file from before the hub. Disabling it takes them all out again.
fn enabling_a_client_keeps_its_file_from_before_the_hub() {
    let hub = TestHub::new("enabling_a_client_keeps_its_file_from_before_the_hub");
    let first = use_test_client(&hub);
    let apps = ["one", "two", "three"];
    for app in apps {
        hub.add_app(app);
    }
    // On, as far as the clients go: registered in one, without starting their servers.
    let entries: serde_json::Map<String, Value> =
        apps.iter().map(|app| (app.to_string(), json!({ "command": arg(hub.program()), "args": ["connect", app] }))).collect();
    fs::write(&first, json!({ "mcpServers": entries }).to_string()).unwrap();
    let second = hub.user.join("second-client").join("mcp.json");
    fs::create_dir_all(second.parent().unwrap()).unwrap();
    let original = "{\n  \"mcpServers\": {\n    \"keep\": {\n      \"command\": \"npx\"\n    }\n  }\n}\n";
    fs::write(&second, original).unwrap();

    add_client(&hub, "second", &second, true);
    assert_eq!(servers_in(&second).as_object().map(|servers| servers.len()), Some(4), "{}", servers_in(&second));
    let copies = backups(&hub, "second");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(fs::read_to_string(hub.home.join("backup").join(&copies[0])).unwrap(), original);

    hub.run(&["clients", "off", "second"]);
    assert_eq!(fs::read_to_string(&second).unwrap(), original);
}

/// The file or the key a client was described with was wrong, and it is described again: what the
/// hub had put in the old place is taken out, and the apps that are on are in the new one.
fn a_client_described_again_takes_its_servers_along() {
    let hub = TestHub::new("a_client_described_again_takes_its_servers_along");
    hub.run(&["clients", "off", "claude-code"]);
    let (first, second) = (hub.user.join("cline").join("settings.json"), hub.user.join("cline").join("mcp.json"));
    add_client(&hub, "cline", &first, true);
    hub.add_app("one");
    hub.add_app("two");
    // On, without starting a server. The other server is the person's own.
    let own = json!({ "command": "npx", "args": ["keep"] });
    let ours = |app: &str| json!({ "command": arg(hub.program()), "args": ["connect", app] });
    fs::write(&first, json!({ "mcpServers": { "one": ours("one"), "keep": own } }).to_string()).unwrap();

    let said = hub.run(&["clients", "add", "cline", "--file", arg(&second)]);
    assert_eq!(said.trim(), "cline: described anew, registered one in it.");
    assert_eq!(servers_in(&first), json!({ "keep": own }));
    assert_eq!(registered_in(&hub, &second), json!({ "one": ours("one") }));

    // The same file, under another key and with another shape.
    hub.run(&["clients", "add", "cline", "--file", arg(&second), "--key", "servers", "--typed"]);
    let now: Value = serde_json::from_str(&fs::read_to_string(&second).unwrap()).unwrap();
    assert_eq!(now.get("mcpServers"), None, "{now}");
    assert_eq!((&now["servers"]["one"]["type"], &now["servers"]["one"]["args"]), (&json!("stdio"), &json!(["connect", "one"])), "{now}");

    // Only its name changes: its file isn't touched.
    let before = fs::read(&second).unwrap();
    hub.run(&["clients", "add", "cline", "--file", arg(&second), "--key", "servers", "--typed", "--name", "Cline"]);
    assert_eq!(fs::read(&second).unwrap(), before);

    // Turned off meanwhile, it is only described: nothing is registered in it.
    hub.run(&["clients", "off", "cline"]);
    hub.run(&["clients", "add", "cline", "--file", arg(&first)]);
    assert_eq!(servers_in(&first), json!({ "keep": own }));

    // With the file it had broken, and the new one not to be changed either, both are said.
    fs::write(&first, json!({ "mcpServers": { "one": ours("one") } }).to_string()).unwrap();
    hub.run(&["clients", "on", "cline"]);
    let editor = hub.user.join("editor").join("mcp.json");
    add_client(&hub, "editor", &editor, true);
    fs::write(&first, r#"{ "mcpServers": { "one": { "command": "crafthub""#).unwrap();
    fs::write(&second, r#"{ "mcpServers": {}, "mcpServers": {} }"#).unwrap();
    let said = hub.run_failing(&["clients", "add", "cline", "--file", arg(&second)]);
    assert!(said.contains("cline is described anew, but") && said.contains("has `mcpServers` in it twice"), "{said}");
    assert!(said.contains("may still be where they were") && said.contains(arg(&first)), "{said}");
}

/// Claude Code changes its settings itself, through its `claude` program: the client that is on when
/// none has been chosen. An app is added to it, takes the place of someone else's server of its name
/// (kept in the backup folder), and is taken out again; the rest stays as it was.
fn claude_code_gets_the_apps_through_its_own_program() {
    let hub = TestHub::new("claude_code_gets_the_apps_through_its_own_program");
    let file = hub.user.join(".claude").join(".claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let own = json!({ "type": "http", "url": "https://example.com/mcp" });
    let theirs = json!({ "type": "stdio", "command": "node", "args": ["two.js"], "env": { "KEY": "secret" } });
    let before = json!({ "theme": "dark", "mcpServers": { "own": own, "two": theirs }, "projects": { "/work": { "mcpServers": {} } } });
    fs::write(&file, before.to_string()).unwrap();
    let now = || {
        let mut settings: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        settings["mcpServers"] = registered_in(&hub, &file);
        settings
    };
    let ours = |app: &str| json!({ "type": "stdio", "command": arg(hub.program()), "args": ["connect", app], "env": {} });

    // Its settings are there but the program isn't: nothing is on, and what can be done is said.
    let one = hub.add_app("one");
    let said = hub.run_failing(&["on", "one"]);
    assert!(said.contains("Claude Code's `claude` program was not found on this computer") && said.contains("CRAFTHUB_CLAUDE"), "{said}");
    assert!(hub.run(&["list"]).contains("set CRAFTHUB_CLAUDE to the program's path."));
    assert!(!hub.server_started_on(one) && now() == before, "{}", now());

    hub.has_claude_code();
    hub.run(&["on", "one"]);
    hub.add_app("two");
    assert_eq!(listed(&hub, "two")["detail"], "registered by node");
    hub.run(&["on", "two"]);
    let mut on = before.clone();
    on["mcpServers"] = json!({ "own": own, "one": ours("one"), "two": ours("two") });
    assert_eq!(now(), on);
    let copies = backups(&hub, "claude-code");
    assert!(matches!(copies.as_slice(), [copy] if copy.ends_with("-two.json")), "{copies:?}");
    let kept: Value = serde_json::from_str(&fs::read_to_string(hub.home.join("backup").join(&copies[0])).unwrap()).unwrap();
    assert_eq!(kept, json!({ "two": theirs }));

    hub.run(&["off", "all"]);
    let mut off = before.clone();
    off["mcpServers"] = json!({ "own": own });
    assert_eq!(now(), off);
}

/// Claude Code refuses the hub's server: the one that had its name, which had to go first, is put
/// back; when it refuses that one too, where its copy is is said.
fn a_server_claude_code_refuses_takes_nothing_away() {
    let hub = TestHub::new("a_server_claude_code_refuses_takes_nothing_away");
    let file = hub.user.join(".claude").join(".claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let theirs = json!({ "type": "stdio", "command": "node", "args": ["fake.js"], "env": { "KEY": "secret" } });
    fs::write(&file, json!({ "mcpServers": { "fake": theirs } }).to_string()).unwrap();
    hub.has_claude_code();
    let port = hub.add_app("fake");

    hub.claude_code_refuses("connect");
    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains("Claude Code did not accept the server: Cannot add MCP server \"fake\": not allowed by enterprise policy"), "{said}");
    assert!(said.contains("The fake server it had is as it was."), "{said}");
    assert_eq!(servers_in(&file), json!({ "fake": theirs }));

    hub.claude_code_refuses("connect node");
    let said = hub.run_failing(&["on", "fake"]);
    let copies = backups(&hub, "claude-code");
    let copy = hub.home.join("backup").join(copies.last().unwrap());
    assert!(said.contains(&format!("The fake server it had could not be put back: it is in {}.", copy.display())), "{said}");
    assert_eq!(serde_json::from_str::<Value>(&fs::read_to_string(copy).unwrap()).unwrap(), json!({ "fake": theirs }));
    assert!(!hub.server_started_on(port), "a server was started");
}

/// A client whose file has comments is described as such, and keeps them. Its format then changed by
/// hand in the hub's settings to one the hub doesn't know, it is left alone and that is said.
fn a_described_client_keeps_its_comments_and_an_unknown_format_is_said() {
    let hub = TestHub::new("a_described_client_keeps_its_comments_and_an_unknown_format_is_said");
    let file = hub.user.join("editor").join("mcp.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let before = "{\n  // my servers\n  \"mcpServers\": {\n    \"mine\": { \"command\": \"npx\" } // the first\n  }\n}\n";
    fs::write(&file, before).unwrap();
    let said = hub.run_failing(&["clients", "add", "editor", "--file", arg(&file)]);
    assert!(said.contains("could not be read as json") && said.contains("--format jsonc"), "{said}");
    hub.run(&["clients", "add", "editor", "--file", arg(&file), "--format", "JSONC"]);
    hub.run(&["clients", "on", "editor"]);
    hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let with_it = fs::read_to_string(&file).unwrap();
    assert!(with_it.contains("// my servers") && with_it.contains("\"fake\": {") && with_it.contains("// the first"), "{with_it}");
    hub.run(&["off", "fake"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), before);

    let config = hub.home.join("config.toml");
    let settings = fs::read_to_string(&config).unwrap();
    assert_eq!(settings.matches("format = \"jsonc\"").count(), 1, "{settings}");
    fs::write(&config, settings.replace("format = \"jsonc\"", "format = \"json5\"")).unwrap();
    let why = "`json5` is not a format the hub knows (json, jsonc or toml): describe editor again with `crafthub clients add`.";
    assert!(hub.run(&["clients"]).contains(why));
    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains(why), "{said}");
    assert_eq!(fs::read_to_string(&file).unwrap(), before);

    // Described again, as that says to, with the hub's server in the file: it is right where it is.
    fs::write(&file, &with_it).unwrap();
    let said = hub.run(&["clients", "add", "editor", "--file", arg(&file), "--format", "jsonc"]);
    assert_eq!(said.trim(), "editor: described anew.");
    assert_eq!(fs::read_to_string(&file).unwrap(), with_it);
}

/// What the hub made for a client goes with its last server: the whole file, for one that isn't on
/// this computer; the servers' key, in a file that had none. What was there before stays, and so does
/// what came after.
fn a_client_turned_off_is_left_as_it_was_found() {
    let hub = TestHub::new("a_client_turned_off_is_left_as_it_was_found");
    hub.run(&["clients", "off", "claude-code"]);
    hub.add_app("fake");
    let gemini = hub.user.join(".gemini").join("settings.json");
    let said = hub.run(&["clients", "on", "gemini-cli"]);
    assert!(said.contains("Gemini CLI was not found on this computer"), "{said}");
    let theme = "{\n  \"theme\": \"dark\"\n}\n";
    let none = "{\n  \"mcpServers\": {}\n}\n";
    for before in [None, Some(theme), Some(none)] {
        let _ = fs::remove_file(&gemini);
        if let Some(before) = before {
            fs::create_dir_all(gemini.parent().unwrap()).unwrap();
            fs::write(&gemini, before).unwrap();
        }
        hub.run(&["on", "fake"]);
        assert_eq!(servers_in(&gemini)["fake"]["args"], json!(["connect", "fake"]));
        hub.run(&["off", "fake"]);
        assert_eq!(fs::read_to_string(&gemini).ok().as_deref(), before);
        let _ = fs::remove_dir_all(hub.home.join("backup"));
    }

    // The client wrote its own settings meanwhile, in a file the hub had made.
    fs::remove_file(&gemini).unwrap();
    hub.run(&["on", "fake"]);
    let mut settings: Value = serde_json::from_str(&fs::read_to_string(&gemini).unwrap()).unwrap();
    settings["theme"] = json!("light");
    fs::write(&gemini, settings.to_string()).unwrap();
    hub.run(&["clients", "off", "gemini-cli"]);
    let left: Value = serde_json::from_str(&fs::read_to_string(&gemini).unwrap()).unwrap();
    assert_eq!(left, json!({ "theme": "light", "mcpServers": {} }));
    // It is found here now, and it isn't said again.
    let said = hub.run(&["clients", "on", "gemini-cli"]);
    assert!(!said.contains("not found"), "{said}");
    hub.run(&["clients", "off", "gemini-cli"]);

    // One that is known by its folder isn't found here either once it is off, unless it is.
    let found = |id: &str| {
        let clients: Vec<Value> = serde_json::from_str(&hub.run(&["clients", "--json"])).unwrap();
        clients.iter().find(|client| client["id"] == id).expect("a client the hub knows")["found"] == true
    };
    let kiro = hub.user.join(".kiro").join("settings");
    for here in [false, true] {
        if here {
            fs::create_dir_all(&kiro).unwrap();
            fs::write(kiro.join("cli.json"), "{}").unwrap();
        }
        let said = hub.run(&["clients", "on", "kiro"]);
        assert_eq!(said.contains("Kiro was not found on this computer"), !here, "{said}");
        hub.run(&["on", "fake"]);
        assert!(found("kiro") && servers_in(&kiro.join("mcp.json"))["fake"].is_object());
        hub.run(&["clients", "off", "kiro"]);
        assert_eq!((found("kiro"), kiro.join("mcp.json").exists()), (here, false));
    }
}

/// A client described as TOML, with its servers under a key of its own, gets one table per app,
/// and the rest of its file is kept; turning the app off gives back the file as it was.
fn a_toml_client_gets_a_table_of_its_own() {
    let hub = TestHub::new("a_toml_client_gets_a_table_of_its_own");
    hub.run(&["clients", "off", "claude-code"]);
    let file = hub.user.join("toml-client").join("config.toml");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let before = "# my settings\nmodel = \"local\"  # the model\n";
    fs::write(&file, before).unwrap();
    hub.run(&["clients", "add", "tomlc", "--format", "toml", "--key", "servers", "--file", arg(&file)]);
    hub.run(&["clients", "on", "tomlc"]);
    let port = hub.add_app("fake");

    hub.run(&["on", "fake"]);
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.starts_with(before) && after.contains("[servers.fake]"), "{after}");
    let parsed: toml::Table = after.parse().unwrap_or_else(|e| panic!("not TOML ({e}): {after}"));
    let entry = &parsed["servers"]["fake"];
    assert_eq!(entry.get("args"), Some(&toml::Value::Array(vec!["connect".into(), "fake".into()])), "{after}");
    assert!(entry.get("command").and_then(toml::Value::as_str).is_some_and(|command| is_hub_program(&hub, command)), "{after}");
    assert_eq!(listed(&hub, "fake")["state"], "On");
    hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");

    hub.run(&["off", "fake"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
}

/// A client whose file can't be read, even one never enabled, doesn't stop an app from being
/// removed: it is turned off, its settings and what its live server kept are gone, and the client
/// that may still have it is named.
fn removing_an_app_finishes_when_a_clients_file_cant_be_read() {
    let hub = TestHub::new("removing_an_app_finishes_when_a_clients_file_cant_be_read");
    let client = use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");
    // What a live server keeps for the app: the control token it shares with it, and its tools.
    let live = hub.home.join("live");
    fs::create_dir_all(&live).unwrap();
    for name in ["fake.token", "fake.json"] {
        fs::write(live.join(name), "kept").unwrap();
    }
    // Cursor, never enabled, with a settings file that isn't JSON and has the hub's program in it.
    let cursor = hub.user.join(".cursor").join("mcp.json");
    fs::create_dir_all(cursor.parent().unwrap()).unwrap();
    let broken = r#"{ "mcpServers": { "fake": { "command": "/opt/crafthub", "args": ["connect", "fake"] }, } }"#;
    fs::write(&cursor, broken).unwrap();

    let said = hub.run_failing(&["remove", "fake"]);
    assert_eq!(
        said.trim(),
        format!(
            "fake is removed from the hub, but it may still be in these clients:\nCursor: could not read {}: the fake entry may still be in it",
            cursor.display()
        )
    );
    assert!(settings(&hub).get("apps").and_then(|apps| apps.get("fake")).is_none(), "{}", fs::read_to_string(config_file(&hub)).unwrap());
    assert!(settings(&hub).get("custom_clients").and_then(|clients| clients.get("e2e")).is_some(), "the rest of the settings went too");
    assert_eq!(servers_in(&client), json!({}));
    wait_for("the server to stop", || (!port_in_use(port)).then_some(()));
    for name in ["fake.token", "fake.json"] {
        assert!(!live.join(name).exists(), "{name} is still there");
    }
    assert_eq!(fs::read_to_string(&cursor).unwrap(), broken);
    let said = hub.run_failing(&["list", "fake"]);
    assert!(said.contains("No such app"), "{said}");
}

/// Someone else's file that can't be read and says nothing of the hub or of the app, as Cursor's with
/// a comment in it, is no reason for `off` to fail.
fn a_broken_file_that_cant_have_the_app_fails_nothing() {
    let hub = TestHub::new("a_broken_file_that_cant_have_the_app_fails_nothing");
    let client = use_test_client(&hub);
    hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let cursor = hub.user.join(".cursor").join("mcp.json");
    fs::create_dir_all(cursor.parent().unwrap()).unwrap();
    let broken = "{\n  // mine\n  \"mcpServers\": { \"other\": { \"command\": \"npx\" } }\n}\n";
    fs::write(&cursor, broken).unwrap();
    assert_eq!(hub.run(&["off", "fake"]).split_whitespace().collect::<Vec<_>>(), ["fake", "off"]);
    assert_eq!(servers_in(&client), json!({}));
    // The app's name alone may be the hub's entry, also in the letters of two bytes that Windows
    // PowerShell writes (`crafthub snippet > mcp.json`).
    let named = broken.replace("other", "fake");
    for bytes in [named.clone().into_bytes(), named.encode_utf16().flat_map(u16::to_le_bytes).collect()] {
        fs::write(&cursor, bytes).unwrap();
        let said = hub.run_failing(&["off", "fake"]);
        assert!(said.contains("the fake entry may still be in it"), "{said}");
    }
}

/// A client described to the hub is forgotten also when its file can't be read any more: that is said
/// once, whatever the number of apps.
fn a_described_client_with_a_broken_file_can_be_forgotten() {
    let hub = TestHub::new("a_described_client_with_a_broken_file_can_be_forgotten");
    let client = use_test_client(&hub);
    hub.add_app("one");
    hub.add_app("two");
    fs::write(&client, "{ crafthub").unwrap();
    let said = hub.run_failing(&["clients", "remove", "e2e"]);
    assert_eq!(
        said.trim(),
        format!(
            "e2e is forgotten, but the hub's servers could not be taken out of it:\ncould not read {}: the hub's entries may still be in it",
            client.display()
        )
    );
    assert!(settings(&hub).get("custom_clients").is_none(), "{:?}", settings(&hub));
    let left: Vec<Value> = serde_json::from_str(&hub.run(&["clients", "--json"])).unwrap();
    assert!(left.iter().all(|client| client["id"] != "e2e"), "{left:?}");
}

/// The only enabled client's file is broken: `on` says which file and why, leaves it as it is, and
/// starts no server, since no session could reach one.
fn on_starts_nothing_when_the_only_clients_file_is_broken() {
    let hub = TestHub::new("on_starts_nothing_when_the_only_clients_file_is_broken");
    let client = use_test_client(&hub);
    let port = hub.add_app("fake");
    // A trailing comma: not plain JSON.
    let broken = "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"npx\" },\n  }\n}\n";
    fs::write(&client, broken).unwrap();

    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains(&format!("e2e: {} is not plain JSON", client.display())) && said.contains("so it was left as it is"), "{said}");
    assert_eq!(fs::read_to_string(&client).unwrap(), broken);
    assert_eq!(backups(&hub, "e2e"), Vec::<String>::new());
    assert!(!hub.server_started_on(port), "a server was started");
    assert!(hub.engine_starts().is_empty());
    assert_eq!(listed(&hub, "fake")["state"], "Off");
}

/// Two clients, one with a broken file: the app is registered with the other and its server runs,
/// and `on` fails saying where it couldn't be registered.
fn on_registers_where_it_can_and_says_where_it_could_not() {
    let hub = TestHub::new("on_registers_where_it_can_and_says_where_it_could_not");
    let good = use_test_client(&hub);
    let bad = hub.user.join("broken-client").join("mcp.json");
    add_client(&hub, "broken", &bad, true);
    let broken = "{ \"mcpServers\": ";
    fs::write(&bad, broken).unwrap();
    let port = hub.add_app("fake");

    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains(&format!("fake is on, but could not be registered everywhere.\nbroken: {} is not plain JSON", bad.display())), "{said}");
    assert_eq!(servers_in(&good)["fake"]["args"], json!(["connect", "fake"]));
    assert_eq!(fs::read_to_string(&bad).unwrap(), broken);
    hub.wait_for_server(port, "the server", |status| status["app"] == "fake" && status["engine"]["state"] == "ready");
}

/// The engine doesn't start, and one client's file is broken: `on` says both, so that fixing the
/// engine doesn't leave the app missing from that client without a word.
fn on_says_where_it_could_not_register_when_the_engine_fails_too() {
    let hub = TestHub::new("on_says_where_it_could_not_register_when_the_engine_fails_too");
    use_test_client(&hub);
    let bad = hub.user.join("broken-client").join("mcp.json");
    add_client(&hub, "broken", &bad, true);
    fs::write(&bad, "{ \"mcpServers\": ").unwrap();
    hub.add_app("fake");
    hub.refuse_engine_starts();

    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains("The server is up, but the fake engine does not start: "), "{said}");
    assert!(said.contains(&format!("\nIt could not be registered everywhere either.\nbroken: {} is not plain JSON", bad.display())), "{said}");
}

/// No client enabled: nowhere to register the app, so `on` says how to enable one, and starts
/// nothing.
fn on_without_a_client_says_how_to_enable_one() {
    let hub = TestHub::new("on_without_a_client_says_how_to_enable_one");
    hub.run(&["clients", "off", "claude-code"]);
    let port = hub.add_app("fake");
    let said = hub.run_failing(&["on", "fake"]);
    assert!(said.contains("No AI client is enabled, so there is nowhere to register the app. Enable one with `crafthub clients on <client>` ("), "{said}");
    assert!(!hub.server_started_on(port), "a server was started");
    assert!(hub.engine_starts().is_empty());
}
