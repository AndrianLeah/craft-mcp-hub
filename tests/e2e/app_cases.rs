//! Which apps the hub has: adding, renaming and finding them, and what the commands say of them.

use crate::scenarios::Test;
use crate::support::{
    add_client, app_settings, arg, config_file, engine_name, install_pdfcraft, is_hub_program, let_go_of, listed, place_engine, port_in_use, same_folder,
    server_starts, servers_in, settings, use_test_client, wait_for, wait_gone, Process, TestHub,
};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

pub const ALL: &[Test] = &[
    ("an_app_started_like_another_is_given_its_folders_the_same_way", an_app_started_like_another_is_given_its_folders_the_same_way),
    ("the_live_server_of_an_app_uninstalled_since_can_still_be_taken_out", the_live_server_of_an_app_uninstalled_since_can_still_be_taken_out),
    ("add_refuses_what_it_cant_use_and_changes_nothing", add_refuses_what_it_cant_use_and_changes_nothing),
    ("a_former_id_adds_no_second_copy_and_hides_nothing", a_former_id_adds_no_second_copy_and_hides_nothing),
    ("an_app_renamed_since_it_was_added_is_reached_by_its_new_name", an_app_renamed_since_it_was_added_is_reached_by_its_new_name),
    ("a_custom_app_keeps_its_program_as_a_full_path_and_its_port", a_custom_app_keeps_its_program_as_a_full_path_and_its_port),
    ("adding_a_running_app_on_another_port_moves_its_server", adding_a_running_app_on_another_port_moves_its_server),
    ("only_an_app_that_was_added_is_restarted", only_an_app_that_was_added_is_restarted),
    ("apps_in_a_folder_named_for_them_are_found_and_run_from_there", apps_in_a_folder_named_for_them_are_found_and_run_from_there),
    ("setup_turns_on_what_is_installed_and_says_where", setup_turns_on_what_is_installed_and_says_where),
    ("all_stands_for_every_app_added", all_stands_for_every_app_added),
    ("a_snippet_is_what_on_writes", a_snippet_is_what_on_writes),
    ("an_app_the_hub_does_not_know_is_refused_everywhere", an_app_the_hub_does_not_know_is_refused_everywhere),
    ("the_catalog_and_the_tools_to_fetch_are_shown", the_catalog_and_the_tools_to_fetch_are_shown),
];

/// A build of PhotoCraft added `--like photocraft` reads from several folders and saves into one,
/// which can be chosen, as PhotoCraft does. The settings folder it is given is kept.
fn an_app_started_like_another_is_given_its_folders_the_same_way() {
    let hub = TestHub::new("an_app_started_like_another_is_given_its_folders_the_same_way");
    hub.run(&["clients", "off", "claude-code"]);
    hub.add_app_like("fork", "photocraft");
    let (photos, exports) = (hub.user.join("photos"), hub.user.join("exports"));
    for folder in [&photos, &exports] {
        fs::create_dir_all(folder).unwrap();
    }
    hub.run(&["root", "fork", arg(&photos), arg(&exports)]);
    hub.run(&["root", "fork", "--save", arg(&exports)]);
    let engine = listed(&hub, "fork")["engine"].clone();
    let given: Vec<&str> = engine.as_array().unwrap().iter().skip(2).filter_map(Value::as_str).collect();
    let (read, write) = ("--automation-read-root", "--automation-write-root");
    assert_eq!(given, [read, arg(&photos), read, arg(&exports), write, arg(&exports)], "{engine}");

    hub.run(&["add", "fork", "--settings", "MyFork", "--like", "photocraft", "--off"]);
    assert_eq!(app_settings(&hub, "fork")["settings"].as_array().unwrap()[0].as_str(), Some("MyFork"));
}

/// An id that can't be one, a program that isn't there, a profile that doesn't exist: refused,
/// with the settings as they were.
fn add_refuses_what_it_cant_use_and_changes_nothing() {
    let hub = TestHub::new("add_refuses_what_it_cant_use_and_changes_nothing");
    hub.add_app("base");
    let engine = arg(hub.engine());
    let missing = hub.user.join("Nowhere").join(engine_name(&hub));
    let missing = arg(&missing);
    let file = config_file(&hub);
    let before = fs::read(&file).unwrap();

    let refusals: [(&[&str], String); 6] = [
        (&["add", "Fake", "--cli", engine, "--off"], "`Fake` can't be an app id: use lowercase letters, digits and dashes.".to_string()),
        (&["add", "my app", "--cli", engine, "--off"], "`my app` can't be an app id: use lowercase letters, digits and dashes.".to_string()),
        (
            &["add", "fake-live", "--cli", engine, "--off"],
            "`fake-live` can't be an app id: names ending in -live are for the apps' live servers (`crafthub on <app>-live`).".to_string(),
        ),
        (&["add", "fake", "--cli", missing, "--off"], format!("There is no file at {missing}.")),
        (&["add", "fake", "--cli", engine, "--like", "nothing", "--off"], "`nothing` has no verified profile to copy.".to_string()),
        (
            &["add", "photocraft", "--cli", engine, "--like", "vectorcraft", "--off"],
            "The hub knows how to start photocraft, so it can't be started like another app.".to_string(),
        ),
    ];
    for (args, why) in refusals {
        let said = hub.run_failing(args);
        assert!(said.contains(&why), "`crafthub {}`: {said}", args.join(" "));
        assert_eq!(fs::read(&file).unwrap(), before, "`crafthub {}` changed the settings", args.join(" "));
    }
}

/// A former id is a name like any other for an app that wasn't added under it: it adds no second
/// copy of the one ArtCraft renamed, and a build of the person's own can have it beside that one.
fn a_former_id_adds_no_second_copy_and_hides_nothing() {
    let hub = TestHub::new("a_former_id_adds_no_second_copy_and_hides_nothing");
    let client = use_test_client(&hub);
    install_pdfcraft(&hub);
    hub.add_on_a_free_port("pdfcraft");
    let before = fs::read(config_file(&hub)).unwrap();
    let said = hub.run_failing(&["add", "printcraft", "--off"]);
    assert!(said.contains("`printcraft` is not an app the hub knows."), "{said}");
    assert_eq!(fs::read(config_file(&hub)).unwrap(), before);

    hub.add_app("printcraft");
    let (theirs, own) = (listed(&hub, "pdfcraft"), listed(&hub, "printcraft"));
    assert_eq!((&theirs["name"], &theirs["origin"], &theirs["added"]), (&json!("PdfCraft"), &json!("official"), &json!(true)), "{theirs}");
    assert_eq!((&own["name"], &own["origin"], &own["engine"][0]), (&json!("printcraft"), &json!("custom"), &json!(arg(hub.engine()))), "{own}");
    hub.run(&["on", "pdfcraft"]);
    let on: Vec<String> = servers_in(&client).as_object().unwrap().keys().cloned().collect();
    assert_eq!(on, ["pdfcraft"]);
}

/// ArtCraft renamed PrintCraft after it was added. The list shows its new name, so that is what a
/// person types: every command acts on the app as it was added, and none makes a second one.
fn an_app_renamed_since_it_was_added_is_reached_by_its_new_name() {
    let hub = TestHub::new("an_app_renamed_since_it_was_added_is_reached_by_its_new_name");
    let client = use_test_client(&hub);
    // So that it has a live server too.
    hub.tools_have_the_agent_link();
    install_pdfcraft(&hub);
    hub.add_on_a_free_port("pdfcraft");
    let file = config_file(&hub);
    let added = fs::read_to_string(&file).unwrap();
    assert!(added.contains("[apps.pdfcraft]"), "{added}");
    fs::write(&file, added.replace("[apps.pdfcraft]", "[apps.printcraft]")).unwrap();
    let on = || -> Vec<String> { servers_in(&client).as_object().unwrap().keys().cloned().collect() };
    let kept = || -> Vec<String> { settings(&hub)["apps"].as_table().unwrap().keys().cloned().collect() };

    hub.run(&["on", "pdfcraft"]);
    assert_eq!((on(), kept()), (vec!["printcraft".to_string()], vec!["printcraft".to_string()]));
    assert_eq!((&listed(&hub, "pdfcraft")["id"], &listed(&hub, "pdfcraft")["name"]), (&json!("printcraft"), &json!("PdfCraft")));

    let folder = hub.user.join("Papers");
    fs::create_dir_all(&folder).unwrap();
    hub.run(&["root", "pdfcraft", arg(&folder)]);
    let port = hub.move_app("pdfcraft");
    let app = app_settings(&hub, "printcraft");
    assert_eq!((app["roots"][0].as_str(), app["port"].as_integer()), (Some(arg(&folder)), Some(i64::from(port))));
    let ready = |status: &Value| status["app"] == "printcraft" && status["engine"]["state"] == "ready";
    hub.wait_for_server(port, "the server on its new port", ready);
    let before = server_starts(&hub, "printcraft");
    hub.run(&["restart", "pdfcraft"]);
    hub.wait_for_server(port, "the server again", ready);
    assert_eq!(server_starts(&hub, "printcraft"), before + 1);
    // Adding it again changes the one there is.
    hub.run(&["add", "pdfcraft", "--name", "Papers", "--off"]);
    assert_eq!((kept(), app_settings(&hub, "printcraft")["name"].as_str()), (vec!["printcraft".to_string()], Some("Papers")));

    hub.move_app("pdfcraft-live");
    hub.run(&["on", "pdfcraft-live"]);
    assert_eq!(on(), ["printcraft", "printcraft-live"]);
    hub.run(&["remove", "pdfcraft-live"]);
    assert_eq!((on(), app_settings(&hub, "printcraft").get("live")), (vec!["printcraft".to_string()], None));

    hub.run(&["off", "pdfcraft"]);
    assert!(on().is_empty() && let_go_of(port), "{:?}", on());
    hub.run(&["on", "pdfcraft"]);
    hub.run(&["remove", "pdfcraft"]);
    assert!(on().is_empty() && let_go_of(port), "{:?}", on());
    assert!(!fs::read_to_string(&file).unwrap().contains("printcraft"), "it is still in the settings");
}

/// A custom app's program given relative to where the command runs is kept as a full path, which
/// is what lets the server start it from its own folder. Adding the app again keeps its port.
fn a_custom_app_keeps_its_program_as_a_full_path_and_its_port() {
    let hub = TestHub::new("a_custom_app_keeps_its_program_as_a_full_path_and_its_port");
    let port = hub.add_app("fake");
    let here = hub.home.parent().expect("the hub's folder is in the test's");
    let copy = here.join("tools").join(engine_name(&hub));
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    place_engine(&hub, &copy);

    let said = hub.run(&["add", "fake", "--cli", arg(&Path::new("tools").join(engine_name(&hub))), "--off"]);
    assert!(said.starts_with(&format!("fake: added on port {port}\n")), "{said}");
    let fake = app_settings(&hub, "fake");
    assert_eq!(fake.get("port").and_then(toml::Value::as_integer), Some(i64::from(port)), "{fake}");
    let cli = fake.get("cli").and_then(toml::Value::as_array).and_then(|cli| cli.first()).and_then(toml::Value::as_str).expect("a program").to_string();
    assert!(Path::new(&cli).is_absolute(), "{cli}");
    assert!(same_folder(Path::new(&cli), &copy), "{cli}");
    let checked = hub.run(&["check", "fake"]);
    assert!(checked.contains("OK"), "{checked}");
    assert_eq!(hub.engine_starts().len(), 1);
}

/// An app added again with another port is moved there: its server doesn't stay on the old one, with
/// an engine and chats of its own, beside the one of the new port.
fn adding_a_running_app_on_another_port_moves_its_server() {
    let hub = TestHub::new("adding_a_running_app_on_another_port_moves_its_server");
    let (old, other) = (hub.add_app("fake"), hub.add_app("other"));
    let mut session = hub.connect("fake");
    session.initialize("client-a");
    let engine = Process::seen(hub.status(old).unwrap()["engine"]["pid"].as_u64().unwrap());

    // A port it can't have changes nothing.
    let said = hub.run_failing(&["add", "fake", "--port", &other.to_string(), "--name", "Fake", "--off"]);
    assert!(said.contains(&format!("Port {other} is already given to other.")), "{said}");
    assert!(engine.runs() && app_settings(&hub, "fake").get("name").is_none());

    let new = hub.add_on_a_free_port("fake");
    assert!(hub.status(old).is_none(), "a server is still on the old port");
    // The session goes on, on the server where it is now.
    let status = hub.wait_for_server(new, "the session on the new port", |status| status["sessions"] == 1 && status["engine"]["state"] == "ready");
    wait_gone("the old engine to end", &[engine]);
    assert_eq!(hub.engine_starts().len(), 2);
    assert_eq!(app_settings(&hub, "fake").get("port").and_then(toml::Value::as_integer), Some(i64::from(new)));
    let echo = json!({ "name": "echo", "arguments": { "text": "moved" } });
    wait_for("the session to work again", || session.call("tools/call", echo.clone()).get("result").cloned());
    assert_eq!(status["app"], "fake");
}

/// Restarting is for the servers of apps that were added: another would be started on a port nobody
/// looks at, and one with no port at all on any.
fn only_an_app_that_was_added_is_restarted() {
    let hub = TestHub::new("only_an_app_that_was_added_is_restarted");
    let (port, _, _) = hub.add_live_app("fake");
    install_pdfcraft(&hub);
    let said = hub.run_failing(&["restart", "pdfcraft"]);
    assert!(said.contains("pdfcraft has not been added yet: `crafthub add pdfcraft`."), "{said}");
    hub.add_app_with_tool("other", hub.engine(), "figcraft");
    hub.run(&["remove", "other-live"]);
    let said = hub.run_failing(&["restart", "other-live"]);
    assert!(said.contains("other-live has not been set up yet: `crafthub on other-live`."), "{said}");
    assert!(hub.engine_starts().is_empty());

    // A port lost from the settings.
    let file = config_file(&hub);
    let settings = fs::read_to_string(&file).unwrap();
    fs::write(&file, settings.replace(&format!("port = {port}"), "port = 0")).unwrap();
    let said = hub.run_failing(&["restart", "fake"]);
    assert!(said.contains("fake has no port: `crafthub port fake <port>` gives it one."), "{said}");
    assert!(hub.engine_starts().is_empty());
}

/// Only its tool's help says that an app can be driven in its window. With the app uninstalled there
/// is no help to read, and its live server, once turned on, must still be known by its name.
fn the_live_server_of_an_app_uninstalled_since_can_still_be_taken_out() {
    for (n, take_out) in [&["off", "fake-live"][..], &["remove", "fake"], &["uninstall", "--yes"]].into_iter().enumerate() {
        let hub = TestHub::new(&format!("live_of_an_app_uninstalled_since_{n}"));
        let client = use_test_client(&hub);
        hub.tools_have_the_agent_link();
        let tool = hub.user.join("fake-cli").with_extension(std::env::consts::EXE_EXTENSION);
        place_engine(&hub, &tool);
        // Like LightCraft, whose profile has no live server.
        hub.add_app_with_tool("fake", &tool, "lightcraft");
        hub.run(&["on", "fake-live"]);
        assert_eq!(servers_in(&client)["fake-live"]["args"], json!(["connect", "fake-live"]));

        fs::remove_file(&tool).expect("no engine runs before the app is needed");
        assert_eq!(listed(&hub, "fake-live")["installed"], false);
        let said = hub.run(take_out);
        assert_eq!(servers_in(&client), json!({}), "{take_out:?}: {said}");
    }
}

/// Apps in a folder the person named (portable apps, as the ArtCraft launcher unpacks them) are
/// found there, a few folders down and before where apps are installed, and run from there; the
/// folder is kept whole and once, and when it is taken away the apps in it aren't found any more.
fn apps_in_a_folder_named_for_them_are_found_and_run_from_there() {
    let hub = TestHub::new("apps_in_a_folder_named_for_them_are_found_and_run_from_there");
    use_test_client(&hub);
    let said = hub.run(&["app-folders"]);
    assert!(said.contains("crafthub app-folders add <folder>"), "{said}");

    let portable = hub.user.join("Portable");
    let program = portable.join("ArtCraft").join("GridCraft").join(crafthub::paths::exe_name("gridcraft-cli"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    place_engine(&hub, &program);
    // Deeper than the hub looks: not found there.
    let deep = portable.join("a").join("b").join("c").join("d").join(crafthub::paths::exe_name("pdfcraft-cli"));
    fs::create_dir_all(deep.parent().unwrap()).unwrap();
    place_engine(&hub, &deep);

    let said = hub.run(&["app-folders", "add", arg(&portable)]);
    assert!(said.contains("Found: GridCraft."), "{said}");
    let gridcraft = listed(&hub, "gridcraft");
    assert_eq!(gridcraft["engine"][0], json!(arg(&program)), "{gridcraft}");
    assert_eq!(gridcraft["state"], "New", "{gridcraft}");
    assert_eq!(listed(&hub, "pdfcraft")["installed"], false);

    // It runs from there.
    hub.add_on_a_free_port("gridcraft");
    hub.run(&["on", "gridcraft"]);
    let checked = hub.run(&["check", "gridcraft"]);
    assert!(checked.contains("OK"), "{checked}");
    assert_eq!(hub.engine_starts().len(), 1);

    // Named again, it is kept once; it is listed with what it holds.
    hub.run(&["app-folders", "add", arg(&portable)]);
    let saved = settings(&hub).get("app_folders").cloned();
    assert_eq!(saved, Some(toml::Value::Array(vec![toml::Value::String(arg(&portable).to_string())])));
    let said = hub.run(&["app-folders"]);
    assert!(said.contains(&format!("{}  (GridCraft)", arg(&portable))), "{said}");
    assert!(hub.run(&["list"]).contains(&format!("Also looks for apps in: {}", arg(&portable))));
    // A folder that isn't there is refused, and changes nothing.
    let said = hub.run_failing(&["app-folders", "add", arg(&hub.user.join("nowhere"))]);
    assert!(said.contains("There is no folder at"), "{said}");
    assert_eq!(settings(&hub).get("app_folders").cloned(), saved);

    // Taken away: GridCraft isn't found there any more.
    hub.run(&["off", "gridcraft"]);
    let said = hub.run(&["app-folders", "remove", arg(&portable)]);
    assert!(said.contains("no longer looked in for apps"), "{said}");
    assert_eq!(listed(&hub, "gridcraft")["installed"], false);
    assert!(settings(&hub).get("app_folders").is_none());
    let said = hub.run_failing(&["app-folders", "remove", arg(&portable)]);
    assert!(said.contains("doesn't look for apps in"), "{said}");
}

/// `setup` adds and turns on the apps that are installed, and says in which clients they are now and
/// what to do there; not in one that didn't take them.
fn setup_turns_on_what_is_installed_and_says_where() {
    let hub = TestHub::new("setup_turns_on_what_is_installed_and_says_where");
    let broken = use_test_client(&hub);
    fs::write(&broken, "{ \"mcpServers\": ").unwrap();
    assert!(hub.run(&["setup"]).starts_with("Nothing new"));
    let folder = hub.user.join("Portable");
    fs::create_dir_all(&folder).unwrap();
    place_engine(&hub, &folder.join(crafthub::paths::exe_name("gridcraft-cli")));
    hub.run(&["app-folders", "add", arg(&folder)]);

    let said = hub.set_up().unwrap_err();
    assert!(said.contains("gridcraft        FAILED: e2e: ") && !said.contains("Registered in"), "{said}");
    hub.run(&["remove", "gridcraft"]);

    // Codex, which reads its servers when it starts, and one that doesn't.
    fs::create_dir_all(hub.user.join(".codex")).unwrap();
    hub.run(&["clients", "on", "codex"]);
    let editor = hub.user.join("editor").join("mcp.json");
    add_client(&hub, "editor", &editor, true);
    fs::remove_file(&broken).unwrap();
    fs::write(&broken, "{ \"mcpServers\": ").unwrap();
    let said = hub.set_up().unwrap_err();
    assert!(said.contains("could not be registered everywhere") && said.contains("e2e: "), "{said}");
    assert!(said.trim_end().ends_with("Registered in Codex and editor. Open a new session there to use them; restart Codex first."), "{said}");
    assert_eq!(servers_in(&editor)["gridcraft"]["args"], json!(["connect", "gridcraft"]));
    assert_eq!(listed(&hub, "gridcraft")["state"], "On");
    assert!(hub.run(&["setup"]).starts_with("Nothing new"));
}

/// `all` turns on, checks, restarts and turns off every app that was added.
fn all_stands_for_every_app_added() {
    let hub = TestHub::new("all_stands_for_every_app_added");
    let client = use_test_client(&hub);
    for command in [&["on", "all"][..], &["off", "all"]] {
        assert_eq!(hub.run(command).trim(), "No apps have been added yet: `crafthub setup` adds every installed one.");
    }
    assert_eq!(hub.run(&["check"]).trim(), "No app is on.");
    assert_eq!(hub.run(&["restart", "all"]).trim(), "No server is running.");

    let ports = [hub.add_app("one"), hub.add_app("two")];
    let each = |args: &[&str]| -> Vec<String> {
        let said = hub.run(args);
        said.lines().map(|line| line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")).collect()
    };
    assert_eq!(each(&["on", "all"]), ["one on", "two on"]);
    assert_eq!(servers_in(&client).as_object().unwrap().len(), 2);
    assert_eq!(each(&["check"]), ["one OK", "two OK"]);
    let starts = || ["one", "two"].map(|app| server_starts(&hub, app));
    assert_eq!(starts(), [1, 1]);
    assert_eq!(each(&["restart", "all"]), ["one restarted", "two restarted"]);
    assert_eq!(starts(), [2, 2]);
    assert_eq!(each(&["off", "all"]), ["one off", "two off"]);
    assert_eq!(servers_in(&client), json!({}));
    for port in ports {
        wait_for("the server to stop", || (!port_in_use(port)).then_some(()));
    }
}

/// What `snippet` prints to be pasted is what `on` writes in a client of each kind.
fn a_snippet_is_what_on_writes() {
    let hub = TestHub::new("a_snippet_is_what_on_writes");
    hub.run(&["clients", "off", "claude-code"]);
    let (json_file, toml_file) = (hub.user.join("json").join("mcp.json"), hub.user.join("toml").join("mcp.toml"));
    for (id, file, options) in [("json", &json_file, &["--typed"][..]), ("toml", &toml_file, &["--format", "toml"])] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        hub.run(&[&["clients", "add", id, "--file", arg(file)], options].concat());
        hub.run(&["clients", "on", id]);
    }
    let said = hub.run_failing(&["snippet"]);
    assert!(said.contains("No apps have been added yet"), "{said}");
    hub.add_app("one");
    hub.add_app("two");
    // None is on yet: every one that was added.
    assert_eq!(serde_json::from_str::<Value>(&hub.run(&["snippet"])).unwrap()["mcpServers"].as_object().unwrap().len(), 2);
    hub.run(&["on", "one"]);
    assert_eq!(hub.run(&["snippet"]), fs::read_to_string(&json_file).unwrap());
    assert_eq!(hub.run(&["snippet", "--format", "toml"]), fs::read_to_string(&toml_file).unwrap());
    let jsonc = hub.run(&["snippet", "--format", "JSONC"]);
    assert_eq!(serde_json::from_str::<Value>(&jsonc).unwrap()["mcpServers"], servers_in(&json_file));
    let two: Value = serde_json::from_str(&hub.run(&["snippet", "two"])).unwrap();
    let server = &two["mcpServers"]["two"];
    assert_eq!(two, json!({ "mcpServers": { "two": { "type": "stdio", "command": server["command"], "args": ["connect", "two"] } } }));
    assert!(is_hub_program(&hub, server["command"].as_str().unwrap()), "{two}");
}

/// A name that is no app's, mistyped say, is refused by every command that takes one: with a failure.
fn an_app_the_hub_does_not_know_is_refused_everywhere() {
    let hub = TestHub::new("an_app_the_hub_does_not_know_is_refused_everywhere");
    use_test_client(&hub);
    hub.add_app("fake");
    for command in ["on", "off", "remove", "check", "doctor", "restart", "close-library", "root", "snippet", "tools"] {
        let said = hub.run_failing(&[command, "fkae"]);
        assert!(said.contains("`fkae` is not an app the hub knows"), "{command}: {said}");
    }
    assert!(settings(&hub)["apps"].as_table().unwrap().len() == 1);
}

/// The commands that ask only this computer: which apps ArtCraft has, and whether one was installed
/// without its command-line tool.
fn the_catalog_and_the_tools_to_fetch_are_shown() {
    let hub = TestHub::new("the_catalog_and_the_tools_to_fetch_are_shown");
    let said = hub.run(&["catalog"]);
    assert!(said.lines().any(|line| line.trim_start().starts_with("figcraft ") && line.contains("FigCraft")), "{said}");
    assert_eq!(hub.run(&["tools"]).trim(), "Nothing to fetch: every installed app has its command-line tool.");
}
