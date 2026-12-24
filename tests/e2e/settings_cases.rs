//! The hub's settings, folders and ports when something is off: settings that can't be read, folders
//! that aren't there, ports already given out, paths with spaces. What must never happen: settings
//! lost, or an engine given folders it shouldn't have.

use crate::scenarios::Test;
use crate::support::{
    add_client, app_settings, arg, config_file, engine_name, free_port, free_port_and, install_pdfcraft, is_hub_program, library_at, listed, place_engine,
    same_folder, servers_in, settings, text, use_test_client, wait_for, Program, TestHub,
};
use serde_json::{json, Value};
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{fs, thread};

pub const ALL: &[Test] = &[
    ("a_test_sees_only_the_apps_and_clients_it_is_given", a_test_sees_only_the_apps_and_clients_it_is_given),
    ("settings_that_cant_be_read_are_never_changed", settings_that_cant_be_read_are_never_changed),
    ("checks_that_nothing_started_ask_the_hub", checks_that_nothing_started_ask_the_hub),
    ("changes_made_at_the_same_time_are_all_kept", changes_made_at_the_same_time_are_all_kept),
    ("a_panel_from_before_an_update_can_still_change_the_settings", a_panel_from_before_an_update_can_still_change_the_settings),
    ("a_folder_saved_by_an_older_hub_is_still_given_and_then_written_anew", a_folder_saved_by_an_older_hub_is_still_given_and_then_written_anew),
    ("root_refuses_folders_the_engine_cant_take", root_refuses_folders_the_engine_cant_take),
    ("folders_reach_the_engine_when_the_live_server_cant_start_again", folders_reach_the_engine_when_the_live_server_cant_start_again),
    ("any_file_again_after_a_whole_drive_reaches_the_engine", any_file_again_after_a_whole_drive_reaches_the_engine),
    ("a_folder_is_the_same_however_it_is_written", a_folder_is_the_same_however_it_is_written),
    ("a_path_from_the_home_folder_is_understood", a_path_from_the_home_folder_is_understood),
    ("an_app_open_on_its_control_port_already_is_the_one_used", an_app_open_on_its_control_port_already_is_the_one_used),
    ("a_window_found_by_itself_has_no_control_port", a_window_found_by_itself_has_no_control_port),
    ("a_folder_given_from_where_the_command_runs_is_kept_whole", a_folder_given_from_where_the_command_runs_is_kept_whole),
    ("folders_given_for_a_live_server_are_said_to_be_its_apps", folders_given_for_a_live_server_are_said_to_be_its_apps),
    ("ports_already_given_or_taken_are_refused", ports_already_given_or_taken_are_refused),
    ("a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps", a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps),
    ("programs_that_never_answer_on_the_apps_ports_are_waited_for_together", programs_that_never_answer_on_the_apps_ports_are_waited_for_together),
    ("paths_with_spaces_and_accents_reach_the_engine_whole", paths_with_spaces_and_accents_reach_the_engine_whole),
    ("a_library_outside_the_apps_folders_is_refused", a_library_outside_the_apps_folders_is_refused),
    ("a_hub_folder_given_from_the_current_one_is_the_servers_too", a_hub_folder_given_from_the_current_one_is_the_servers_too),
];

/// `CRAFTHUB_HOME=./hub crafthub on fake`: the server the command starts runs in the hub's folder,
/// and must not look for `./hub` from there.
fn a_hub_folder_given_from_the_current_one_is_the_servers_too() {
    let mut hub = TestHub::new("a_hub_folder_given_from_the_current_one_is_the_servers_too");
    use_test_client(&hub);
    hub.add_app("fake");
    let full = hub.home.clone();
    hub.home = Path::new(".").join(full.file_name().unwrap());
    hub.run(&["on", "fake"]);
    let checked = hub.run(&["check", "fake"]);
    hub.home = full;
    assert!(checked.contains("OK"), "{checked}");
    assert!(!hub.home.join(hub.home.file_name().unwrap()).exists(), "the server made a hub folder in the hub's folder");
}

/// The hub under test finds the apps and the AI clients in the test's folders, and none of this
/// computer's: their tools would be run, their servers asked, their files read and changed.
fn a_test_sees_only_the_apps_and_clients_it_is_given() {
    let hub = TestHub::new("a_test_sees_only_the_apps_and_clients_it_is_given");
    let program = install_pdfcraft(&hub);
    fs::create_dir_all(hub.user.join(".cursor")).unwrap();

    let ids = |json: String, key: &str| -> Vec<String> {
        let listed: Value = serde_json::from_str(&json).expect("a list in JSON");
        listed.as_array().unwrap().iter().filter(|one| one[key] == true).map(|one| one["id"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(ids(hub.run(&["list", "--json"]), "installed"), ["pdfcraft"]);
    assert_eq!(listed(&hub, "pdfcraft")["engine"][0], arg(&program));
    assert_eq!(ids(hub.run(&["clients", "--json"]), "found"), ["cursor"]);
}

/// A hand edit gone wrong makes the whole settings file unreadable. Every command that changes the
/// settings refuses at once, saying why, before it touches a client's file or a server: the file
/// keeps everything it holds until the person fixes it.
fn settings_that_cant_be_read_are_never_changed() {
    let hub = TestHub::new("settings_that_cant_be_read_are_never_changed");
    let client = use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    let running = hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");
    let starts = hub.engine_starts().len();

    // One value out of range spoils the whole file.
    let file = config_file(&hub);
    let good = fs::read_to_string(&file).unwrap();
    let line = format!("port = {port}\n");
    assert!(good.contains(&line), "{good}");
    fs::write(&file, good.replace(&line, "port = 70000\n")).unwrap();
    let broken = fs::read(&file).unwrap();
    let registered = fs::read(&client).unwrap();
    let why = format!("{} can't be read: ", file.display());
    let what_to_do = ". Fix it, or move it away to start afresh: nothing was saved, so what it holds isn't lost.";

    // What only shows them says why there are none.
    let warns = |said: String| {
        assert!(said.contains(&format!("Warning: {why}")) && said.contains("Until it is fixed the hub shows no settings, and saves none."), "{said}");
    };
    warns(hub.run_failing(&["list", "fake"]));
    warns(hub.run_failing(&["root", "fake"]));
    for shows in [&["clients"][..], &["clients", "--json"], &["guide"], &["app-folders"]] {
        warns(hub.said(shows));
    }

    let docs = hub.user.join("Docs");
    fs::create_dir_all(&docs).unwrap();
    let other = hub.user.join("other-client").join("mcp.json");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    let (moved, added) = (free_port().to_string(), free_port().to_string());
    let commands: [&[&str]; 22] = [
        &["on", "fake"],
        &["off", "fake"],
        &["close-library", "fake"],
        &["restart", "fake"],
        &["restart", "figcraft"],
        // Which apps they are for isn't known: there is no "nothing to do".
        &["on", "all"],
        &["off", "all"],
        &["restart", "all"],
        &["check"],
        &["setup"],
        &["snippet"],
        &["port", "fake", &moved],
        &["remove", "fake"],
        &["clients", "on", "e2e"],
        &["clients", "off", "e2e"],
        &["clients", "add", "other", "--file", arg(&other)],
        &["clients", "remove", "e2e"],
        &["add", "fake2", "--cli", arg(hub.engine()), "--port", &added, "--off"],
        &["add", "fake", "--cli", arg(hub.engine()), "--off"],
        &["root", "fake", arg(&docs)],
        &["app-folders", "add", arg(&docs)],
        &["app-folders", "remove", arg(&docs)],
    ];
    for args in commands {
        let command = args.join(" ");
        let said = hub.run_failing(args);
        assert!(said.contains(&why) && said.contains(what_to_do), "`crafthub {command}` should say why it can't: {said}");
        assert_eq!(fs::read(&file).unwrap(), broken, "`crafthub {command}` changed the settings");
        assert_eq!(fs::read(&client).unwrap(), registered, "`crafthub {command}` changed the client's file");
        let status = hub.status(port).unwrap_or_else(|| panic!("`crafthub {command}` stopped the server"));
        assert_eq!((&status["pid"], &status["engine"]["pid"]), (&running["pid"], &running["engine"]["pid"]), "`crafthub {command}` restarted the server");
        assert_eq!(hub.engine_starts().len(), starts, "`crafthub {command}` started an engine");
        assert!(!hub.server_started_on(moved.parse().unwrap()) && !hub.server_started_on(added.parse().unwrap()), "`crafthub {command}` started a server");
    }
}

/// A check that a command started no server asks the hub (`server_started_on`), never whether the
/// port is free: any program on the computer may hold a port for an instant, so such a check
/// failed now and then for nothing (on macOS, 2026-12-18). `port_in_use` stays for a server that
/// must have let go of its own port, and is waited for: whether it has is asked with `let_go_of`,
/// as a program another test is starting may have a copy of the port (on macOS and Linux,
/// 2026-12-24). Read from the tests as they are on disk.
fn checks_that_nothing_started_ask_the_hub() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("e2e");
    // Spelled in two parts, so this line isn't one it finds.
    let free = concat!("port", "_in_use(");
    let (mut wrong, mut hasty) = (Vec::new(), Vec::new());
    for entry in fs::read_dir(&dir).expect("the tests' folder").flatten() {
        let path = entry.path();
        let Ok(source) = fs::read_to_string(&path) else { continue };
        // The whole statement: a long one goes over several lines.
        for (at, _) in source.match_indices(free) {
            let start = source[..at].rfind([';', '{', '}']).map_or(0, |before| before + 1);
            let end = source[at..].find(';').map_or(source.len(), |after| at + after);
            let statement = source[start..end].trim();
            let place = || format!("{}:{}: {statement}", path.file_name().unwrap_or_default().to_string_lossy(), source[..at].lines().count());
            if statement.to_lowercase().contains("started") {
                wrong.push(place());
            } else if statement.contains("assert!(") && source[..at].ends_with('!') {
                hasty.push(place());
            }
        }
    }
    assert!(wrong.is_empty(), "these tell whether a server started by whether its port is free; ask `hub.server_started_on(port)`:\n{}", wrong.join("\n"));
    assert!(hasty.is_empty(), "these look only once whether a port is free; ask `let_go_of(port)`:\n{}", hasty.join("\n"));
}

/// Up to version 1.2.2 a program had the settings to itself by making `config.toml.lock`, which it
/// deleted after: one still open after an update must find no such file. One it left behind goes with
/// the hub.
fn a_panel_from_before_an_update_can_still_change_the_settings() {
    let hub = TestHub::new("a_panel_from_before_an_update_can_still_change_the_settings");
    let folder = hub.user.join("Apps");
    fs::create_dir_all(&folder).unwrap();
    hub.run(&["app-folders", "add", arg(&folder)]);
    let lock = hub.home.join("config.toml.lock");
    fs::OpenOptions::new().write(true).create_new(true).open(&lock).expect("the lock of 1.2.2 is free");
    hub.run(&["app-folders", "remove", arg(&folder)]);
    hub.run(&["uninstall", "--yes"]);
    assert!(!lock.exists());
}

/// Two programs (the panel, a command, two assistants) changing the settings at the same moment
/// each keep the other's change, even when one of them read them long before it wrote.
fn changes_made_at_the_same_time_are_all_kept() {
    let hub = TestHub::new("changes_made_at_the_same_time_are_all_kept");
    let folders: Vec<PathBuf> = (0..6).map(|n| hub.user.join(format!("Apps {n}"))).collect();
    thread::scope(|scope| {
        for folder in &folders {
            fs::create_dir_all(folder).unwrap();
            scope.spawn(|| hub.run(&["app-folders", "add", arg(folder)]));
        }
    });
    let kept = settings(&hub)["app_folders"].as_array().cloned().unwrap_or_default();
    for folder in &folders {
        assert!(kept.contains(&toml::Value::String(arg(folder).to_string())), "{} is lost: {kept:?}", folder.display());
    }

    // An app is added again with another program, whose help is slow to come. The folders chosen
    // for the app meanwhile are still its folders.
    hub.add_app("fake");
    let program = hub.user.join("Newer").join(crafthub::paths::exe_name("newer"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    place_engine(&hub, &program);
    let docs = hub.user.join("Docs");
    fs::create_dir_all(&docs).unwrap();
    let hold = program.with_extension("hold");
    fs::write(&hold, "").unwrap();
    thread::scope(|scope| {
        scope.spawn(|| hub.run(&["add", "fake", "--cli", arg(&program), "--off"]));
        wait_for("the tool to be asked for its help", || program.with_extension("asked").exists().then_some(()));
        hub.run(&["root", "fake", arg(&docs)]);
        fs::remove_file(&hold).unwrap();
    });
    let fake = app_settings(&hub, "fake");
    assert_eq!(fake["cli"], toml::Value::Array(vec![arg(&program).into()]), "{fake}");
    assert_eq!(fake.get("roots"), Some(&toml::Value::Array(vec![arg(&docs).into()])), "{fake}");
}

/// Hubs from before an engine could have several folders saved one as `root`. It is still given
/// to the engine, and the next change of folders writes `roots` instead, never `root` again.
fn a_folder_saved_by_an_older_hub_is_still_given_and_then_written_anew() {
    let hub = TestHub::new("a_folder_saved_by_an_older_hub_is_still_given_and_then_written_anew");
    hub.add_app("fake");
    let (old, new) = (hub.user.join("Old"), hub.user.join("New"));
    for folder in [&old, &new] {
        fs::create_dir_all(folder).unwrap();
    }
    let (old, new) = (arg(&old), arg(&new));
    let file = config_file(&hub);
    let text = fs::read_to_string(&file).unwrap();
    let table = "[apps.fake]\n";
    assert!(text.contains(table), "{text}");
    // A literal string: a Windows path's backslashes as they are.
    fs::write(&file, text.replacen(table, &format!("{table}root = '{old}'\n"), 1)).unwrap();

    assert_eq!(hub.run(&["root", "fake"]).trim(), format!("fake: only {old}."));
    hub.run(&["check", "fake"]);
    assert_eq!(hub.engine_args(), ["mcp", "--automation-read-root", old, "--automation-write-root", old]);

    // The running server restarts with the new folder, and the old key is gone from the file.
    hub.run(&["root", "fake", new]);
    let fake = app_settings(&hub, "fake");
    assert_eq!(fake.get("root"), None, "{}", fs::read_to_string(&file).unwrap());
    assert_eq!(fake.get("roots"), Some(&toml::Value::Array(vec![new.into()])), "{}", fs::read_to_string(&file).unwrap());
    assert_eq!(hub.engine_args(), ["mcp", "--automation-read-root", new, "--automation-write-root", new]);
}

/// An app and its live server both run, and the live one can't start again: another program takes
/// its port as it stops. The app's own engine still gets the folders chosen, and the failure is
/// said.
fn folders_reach_the_engine_when_the_live_server_cant_start_again() {
    let hub = TestHub::new("folders_reach_the_engine_when_the_live_server_cant_start_again");
    let (port, live_port, _) = hub.add_live_app("fake");
    hub.run(&["restart", "fake"]);
    hub.run(&["restart", "fake-live"]);
    hub.wait_for_server(port, "the engine", |status| status["engine"]["state"] == "ready");
    let given = |docs: &Path| {
        fs::create_dir_all(docs).unwrap();
        let over = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let mut taken = None;
                // (Not for ever, should the command not even run.)
                let deadline = Instant::now() + Duration::from_secs(60);
                while !over.load(Ordering::Relaxed) && Instant::now() < deadline {
                    taken = taken.or_else(|| TcpListener::bind((Ipv4Addr::LOCALHOST, live_port)).ok());
                    thread::sleep(Duration::from_millis(1));
                }
            });
            let asked = hub.ask(&["root", "fake", arg(docs)]);
            over.store(true, Ordering::Relaxed);
            asked
        })
    };
    // On a busy computer the new live server may have the port first, and all goes well: then again,
    // with other folders.
    let lost_its_port = |n: u32| {
        let docs = hub.user.join(format!("Docs{n}"));
        let (worked, said) = given(&docs);
        (!worked).then_some((docs, said))
    };
    let (docs, said) = (1..=5).find_map(lost_its_port).expect("the port is taken from the live server");
    assert!(said.contains(&format!("port {live_port} is already used by a program that does not answer")), "{said}");
    hub.wait_for_server(port, "the engine", |status| status["engine"]["state"] == "ready");
    assert!(hub.engine_args().contains(&arg(&docs).to_string()), "the engine still has the folders of before: {:?}", hub.engine_args());
}

/// What an engine can't take is refused before anything is saved or started: a folder that isn't
/// there, several folders for an engine that takes one, a save folder for an engine that saves
/// wherever it may use files.
fn root_refuses_folders_the_engine_cant_take() {
    let hub = TestHub::new("root_refuses_folders_the_engine_cant_take");
    hub.add_app("fake");
    // An engine that takes one folder only, started the way PDFCraft's tool is.
    hub.run(&["add", "solo", "--cli", arg(hub.engine()), "--like", "pdfcraft", "--port", &free_port().to_string(), "--off"]);
    let (one, two, missing) = (hub.user.join("One"), hub.user.join("Two"), hub.user.join("Missing"));
    for folder in [&one, &two] {
        fs::create_dir_all(folder).unwrap();
    }
    let (one, two, missing) = (arg(&one), arg(&two), arg(&missing));
    let file = config_file(&hub);
    let before = fs::read(&file).unwrap();

    let refusals: [(&[&str], String); 4] = [
        (&["root", "fake", one, missing], format!("There is no folder at {missing}.")),
        (&["root", "solo", one, two], "The solo engine takes one folder only. Give it a folder that holds everything it should reach.".to_string()),
        (&["root", "fake", "--save", one], "The fake engine saves wherever it may use files: it has no folder of its own to save into.".to_string()),
        (&["root", "fake", "--anywhere", one], "Give folders or --anywhere, not both.".to_string()),
    ];
    for (args, why) in refusals {
        let said = hub.run_failing(args);
        assert!(said.contains(&why), "`crafthub {}`: {said}", args.join(" "));
        assert_eq!(fs::read(&file).unwrap(), before, "`crafthub {}` changed the settings", args.join(" "));
    }
    assert!(hub.engine_starts().is_empty(), "a refusal started an engine");

    // One folder is what it takes.
    hub.run(&["root", "solo", one]);
    assert_eq!(app_settings(&hub, "solo").get("roots"), Some(&toml::Value::Array(vec![one.into()])));
}

/// PowerShell completes a folder's name with a separator at its end, and on Windows the case is
/// anybody's: the folder to save into is still one of the folders chosen.
fn a_folder_is_the_same_however_it_is_written() {
    let hub = TestHub::new("a_folder_is_the_same_however_it_is_written");
    hub.add_app_like("fake", "photocraft");
    let (photos, more) = (hub.user.join("Photos"), hub.user.join("More"));
    for folder in [&photos, &more] {
        fs::create_dir_all(folder).unwrap();
    }
    let (photos, more) = (arg(&photos), arg(&more));
    let ending = |folder: &str| format!("{folder}{}", std::path::MAIN_SEPARATOR);
    let typed = if cfg!(windows) { more.to_uppercase() } else { ending(more) };
    let said = hub.run(&["root", "fake", &ending(photos), &ending(more), "--save", &typed]);
    assert_eq!(said.trim(), format!("fake: only {photos}, {more}; it saves only into {more}."));
    let fake = app_settings(&hub, "fake");
    assert_eq!(fake["roots"], toml::Value::from(vec![photos, more]));
    // Settings written by hand, or by an older hub, are read the same way.
    let file = config_file(&hub);
    let settings = fs::read_to_string(&file).unwrap();
    let by_hand = settings.lines().map(|line| if line.starts_with("save_root") { format!("save_root = '{typed}'") } else { line.to_string() });
    fs::write(&file, by_hand.collect::<Vec<_>>().join("\n")).unwrap();
    assert_eq!(hub.run(&["root", "fake"]).trim(), format!("fake: only {photos}, {more}; it saves only into {more}."));
}

/// `~` is the home folder in every path a command takes: Windows PowerShell and cmd leave it as it is.
fn a_path_from_the_home_folder_is_understood() {
    let hub = TestHub::new("a_path_from_the_home_folder_is_understood");
    let (design, apps) = (hub.user.join("Design"), hub.user.join("My apps"));
    for folder in [&design, &apps] {
        fs::create_dir_all(folder).unwrap();
    }
    place_engine(&hub, &design.join(engine_name(&hub)));
    let tool = format!("~/Design/{}", engine_name(&hub));
    hub.on_free_port(|port| ["add", "fake", "--cli", &tool, "--app", &tool, "--like", "photocraft", "--port", port, "--off"].map(String::from).to_vec());
    hub.run(&["root", "fake", "~/Design", "--save", "~/Design/"]);
    hub.run(&["app-folders", "add", "~/My apps"]);
    let (fake, design) = (app_settings(&hub, "fake"), arg(&design));
    let program = Path::new(design).join(engine_name(&hub));
    assert_eq!(fake["cli"], toml::Value::from(vec![arg(&program)]));
    assert_eq!(fake["desktop"], toml::Value::from(arg(&program)));
    assert_eq!((&fake["roots"], &fake["save_root"]), (&toml::Value::from(vec![design]), &toml::Value::from(design)));
    assert_eq!(settings(&hub)["app_folders"], toml::Value::from(vec![arg(&apps)]));
    hub.run(&["app-folders", "remove", "~/My apps/"]);
    assert_eq!(settings(&hub).get("app_folders"), None);
    hub.run(&["clients", "add", "cline", "--file", "~/Design/mcp.json"]);
    let cline = settings(&hub)["custom_clients"]["cline"]["file"].as_str().map(PathBuf::from);
    assert_eq!(cline, Some(Path::new(design).join("mcp.json")));
}

/// The person opened the app with the control port the hub would choose, before turning its live
/// server on: that window is the one to use.
fn an_app_open_on_its_control_port_already_is_the_one_used() {
    let hub = TestHub::new("an_app_open_on_its_control_port_already_is_the_one_used");
    let engine = arg(hub.engine());
    // The hub would choose the control port 100 below the app's own port.
    let app = Program::on(free_port_and(100), drop);
    let port = app.port + 100;
    hub.run(&["add", "fake", "--cli", engine, "--app", engine, "--like", "figcraft", "--port", &port.to_string(), "--off"]);
    hub.on_free_port(|port| ["port", "fake-live", port].map(String::from).to_vec());
    assert_eq!(app_settings(&hub, "fake")["live"]["control"].as_integer(), Some(i64::from(app.port)));
}

/// A tool with the agent link finds the app's window by itself, and a window opened with a control
/// port never lets agents in: a port chosen for it would never be used.
fn a_window_found_by_itself_has_no_control_port() {
    let hub = TestHub::new("a_window_found_by_itself_has_no_control_port");
    hub.add_window_app("fake");
    let before = fs::read(config_file(&hub)).unwrap();
    for id in ["fake", "fake-live"] {
        let said = hub.run_failing(&["control", id, &free_port().to_string()]);
        assert!(said.contains("fake has no control port: its tool finds the app's open window by itself"), "{said}");
        assert_eq!(fs::read(config_file(&hub)).unwrap(), before);
    }
}

/// Every drive for any file and one drive chosen for it look alike to who only compares the engine's
/// folders without the drives: the change is known by the settings.
fn any_file_again_after_a_whole_drive_reaches_the_engine() {
    let hub = TestHub::new("any_file_again_after_a_whole_drive_reaches_the_engine");
    let port = hub.add_app_like("fake", "figcraft");
    let ready = || hub.wait_for_server(port, "the engine", |status| status["engine"]["state"] == "ready");
    let given = |folders: &[String]| {
        let each = |flag: &str| folders.iter().flat_map(|folder| [flag.to_string(), folder.clone()]).collect::<Vec<_>>();
        [vec!["mcp".to_string()], each("--automation-read-root"), each("--automation-write-root")].concat()
    };
    let home = crafthub::paths::home_drive();
    hub.run(&["root", "fake", &home]);
    hub.run(&["restart", "fake"]);
    ready();
    assert_eq!(hub.engine_args(), given(&[home]));
    hub.run(&["root", "fake", "--anywhere"]);
    ready();
    assert_eq!(hub.engine_args(), given(&crafthub::paths::drives()));
}

/// A folder given relative to where the command runs is kept as a full path: the server starts
/// the engine from another folder, where the relative one would mean something else.
fn a_folder_given_from_where_the_command_runs_is_kept_whole() {
    let hub = TestHub::new("a_folder_given_from_where_the_command_runs_is_kept_whole");
    hub.add_app("fake");
    // `crafthub` runs in the test's folder, which holds the hub's.
    let here = hub.home.parent().expect("the hub's folder is in the test's");
    fs::create_dir_all(here.join("Work")).unwrap();
    hub.run(&["root", "fake", "Work"]);
    let roots = app_settings(&hub, "fake").get("roots").cloned().unwrap_or_else(|| panic!("no roots: {}", fs::read_to_string(config_file(&hub)).unwrap()));
    let stored = roots.as_array().and_then(|roots| roots.first()).and_then(toml::Value::as_str).expect("one folder").to_string();
    assert!(Path::new(&stored).is_absolute(), "{stored}");
    assert!(same_folder(Path::new(&stored), &here.join("Work")), "{stored}");
    hub.run(&["check", "fake"]);
    let stored = stored.as_str();
    assert_eq!(hub.engine_args(), ["mcp", "--automation-read-root", stored, "--automation-write-root", stored]);
}

/// A live server has its app's folders: given for it, they are the app's, and that is what is said,
/// also when its own window can't be kept to them.
fn folders_given_for_a_live_server_are_said_to_be_its_apps() {
    let hub = TestHub::new("folders_given_for_a_live_server_are_said_to_be_its_apps");
    hub.run(&["clients", "off", "claude-code"]);
    hub.add_app_like("fake", "effectcraft");
    hub.add_app_like("fork", "photocraft");
    // As a build whose window has no option for folders.
    let config = config_file(&hub);
    let saved = fs::read_to_string(&config).unwrap();
    assert!(saved.contains("\nroots = true"), "{saved}");
    fs::write(&config, saved.replace("\nroots = true", "\nroots = false")).unwrap();
    let (photos, exports) = (hub.user.join("photos"), hub.user.join("exports"));
    for folder in [&photos, &exports] {
        fs::create_dir_all(folder).unwrap();
    }

    let (photos, exports) = (arg(&photos), arg(&exports));
    assert_eq!(hub.run(&["root", "fake-live", photos]).trim(), format!("fake: only {photos}."));
    let asked = "fake-live: this engine can't be restricted to a folder (its command-line tool has no option for it).";
    assert_eq!(hub.run(&["root", "fake-live"]).trim(), asked);
    // A folder to save into leaves the others as they are.
    hub.run(&["root", "fork", photos, exports]);
    let said = hub.run(&["root", "fork-live", "--save", exports]);
    assert_eq!(app_settings(&hub, "fork")["roots"], toml::Value::from(vec![photos, exports]), "{said}");
    assert!(said.starts_with("fork: only "), "{said}");
}

/// A port another app has, one the system keeps, or one another program listens on is refused, and
/// the settings stay as they were.
fn ports_already_given_or_taken_are_refused() {
    let hub = TestHub::new("ports_already_given_or_taken_are_refused");
    let a = hub.add_app("a").to_string();
    hub.add_app("b");
    let engine = arg(hub.engine());
    let (silent, waited_for_good) = silent();
    let held = silent.port.to_string();
    let file = config_file(&hub);
    let before = fs::read(&file).unwrap();

    let refusals: [(&[&str], String); 5] = [
        (&["add", "c", "--cli", engine, "--port", &a, "--off"], format!("Port {a} is already given to a.")),
        (&["port", "b", &a], format!("Port {a} is already given to a.")),
        (&["port", "a", "80"], "Port 80 is reserved by the system: use 1024 or higher.".to_string()),
        (&["port", "a", &held], format!("Port {held} is already used by ")),
        (&["add", "c", "--cli", engine, "--port", &held, "--off"], format!("Port {held} is already used by ")),
    ];
    for (args, why) in refusals {
        let said = hub.run_failing(args);
        assert!(said.contains(&why), "`crafthub {}`: {said}", args.join(" "));
        assert_eq!(fs::read(&file).unwrap(), before, "`crafthub {}` changed the settings", args.join(" "));
        // The hub gives a program on the port a few seconds to say what it is.
        assert!(!waited_for_good.load(Ordering::SeqCst), "`crafthub {}` waited for an answer that never comes", args.join(" "));
    }
}

/// Settings changed by hand can give an app a port another app's server has, or another program:
/// what is asked of the app's server is never asked of those.
fn a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps() {
    let hub = TestHub::new("a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps");
    let (a, b, c, d) = (hub.add_app("a"), hub.add_app("b"), hub.add_app("c"), hub.add_app("d"));
    let website = Program::anywhere(|mut connection| {
        let _ = connection.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        // Until who asked has read it and gone.
        let _ = std::io::copy(&mut connection, &mut std::io::sink());
    });
    let wordless = Program::anywhere(drop);
    let file = config_file(&hub);
    let mut settings = fs::read_to_string(&file).unwrap();
    for (own, now) in [(b, a), (c, website.port), (d, wordless.port)] {
        settings = settings.replace(&format!("port = {own}"), &format!("port = {now}"));
    }
    fs::write(&file, settings).unwrap();
    let library = library_at(hub.user.join("Photos").join("Spain"));
    let mut session = hub.connect("a");
    session.initialize("client-a");
    assert_eq!(session.tool("library_open", json!({ "path": arg(&library) }))["isError"], false);

    for command in ["check", "close-library"] {
        let said = hub.run_failing(&[command, "b"]);
        assert!(said.contains(&format!("port {a} is used by the hub server of a")), "`crafthub {command} b`: {said}");
        let said = hub.run_failing(&[command, "c"]);
        assert!(said.contains(&format!("port {} is used by another program", website.port)), "`crafthub {command} c`: {said}");
        // It may be the app's own server, stopping or too busy: nobody is blamed.
        let said = hub.run_failing(&[command, "d"]);
        assert!(said.contains(&format!("the program on port {} does not answer", wordless.port)), "`crafthub {command} d`: {said}");
    }
    let status = hub.status(a).expect("the server answers");
    assert_eq!(status["library"], arg(&library), "{status}");

    // Only its own server is an app's to restart, or what may be that.
    let said = hub.run_failing(&["restart", "all"]);
    let asked: Vec<&str> = said.lines().filter_map(|line| line.split_whitespace().next()).collect();
    assert!(asked == ["a", "d"] && said.contains("The d server may still run as it was"), "{said}");
}

/// A program that never answers: it takes each connection and holds it, saying nothing, until who
/// connected lets go, or for a while. So a hub that waits for its answer with no deadline is let go
/// too, and the test sees that it was, instead of hanging.
fn silent() -> (Program, Arc<AtomicBool>) {
    let waited_for_good = Arc::new(AtomicBool::new(false));
    let waited = waited_for_good.clone();
    let program = Program::anywhere(move |mut connection| {
        connection.set_read_timeout(Some(Duration::from_secs(15))).expect("a connection that waits for a while");
        let gave_up = std::io::copy(&mut connection, &mut std::io::sink()).is_err_and(|e| matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut));
        waited.fetch_or(gave_up, Ordering::SeqCst);
    });
    (program, waited_for_good)
}

/// A program that isn't the hub's has an app's port and never answers: each is waited for 3 seconds,
/// all at the same time, by what looks at the ports. What only says which apps are on doesn't.
fn programs_that_never_answer_on_the_apps_ports_are_waited_for_together() {
    let hub = TestHub::new("programs_that_never_answer_on_the_apps_ports_are_waited_for_together");
    let client = use_test_client(&hub);
    let ports: Vec<u16> = ["one", "two", "three", "four"].map(|id| hub.add_app(id)).to_vec();
    // Turned on, without a server started.
    fs::write(&client, hub.run(&["snippet"])).unwrap();
    // How many wait for an answer now, and the most that ever did at once.
    let waiting = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
    let _silent: Vec<Program> = ports
        .iter()
        .map(|port| {
            let waiting = waiting.clone();
            Program::on(*port, move |mut connection| {
                let now = waiting.0.fetch_add(1, Ordering::SeqCst) + 1;
                waiting.1.fetch_max(now, Ordering::SeqCst);
                let _ = std::io::copy(&mut connection, &mut std::io::sink());
                waiting.0.fetch_sub(1, Ordering::SeqCst);
            })
        })
        .collect();
    let most_at_once = || waiting.1.load(Ordering::SeqCst);

    assert!(hub.run(&["guide"]).contains("Apps that are on: four, one, three, two."));
    assert_eq!(serde_json::from_str::<Value>(&hub.run(&["snippet"])).unwrap()["mcpServers"], servers_in(&client));
    assert_eq!(most_at_once(), 0, "they have no need to look at the ports");
    let listed: Value = serde_json::from_str(&hub.run(&["list", "--json"])).unwrap();
    let taken = listed.as_array().unwrap().iter().filter(|app| app["state"] == "Port in use").count();
    assert_eq!(taken, 4, "{listed}");
    assert!(most_at_once() > 1, "one is waited for after the other");
}

/// Folders and a program whose paths have spaces and an accent: each reaches the engine as one
/// argument, the client is given the hub's real program, and the server started with them isn't
/// taken for one started with other settings.
fn paths_with_spaces_and_accents_reach_the_engine_whole() {
    let hub = TestHub::new("paths_with_spaces_and_accents_reach_the_engine_whole");
    let base = hub.user.join("a space é");
    hub.run(&["clients", "off", "claude-code"]);
    let client = base.join("AI client é").join("mcp.json");
    add_client(&hub, "e2e", &client, true);
    // The app's program, copied into such a folder.
    let program = base.join("Program Files é").join(engine_name(&hub));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    place_engine(&hub, &program);
    let port = free_port();
    hub.add_app_at("spaced", port);
    hub.run(&["add", "spaced", "--cli", arg(&program), "--off"]);
    let docs = base.join("Docs é");
    fs::create_dir_all(&docs).unwrap();
    let (program, docs_arg) = (arg(&program), arg(&docs));
    hub.run(&["root", "spaced", docs_arg]);

    hub.run(&["on", "spaced"]);
    hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");
    assert_eq!(hub.engine_args(), ["mcp", "--automation-read-root", docs_arg, "--automation-write-root", docs_arg]);
    let entry = servers_in(&client)["spaced"].clone();
    assert_eq!(entry["args"], json!(["connect", "spaced"]), "{entry}");
    assert!(entry["command"].as_str().is_some_and(|command| is_hub_program(&hub, command)), "{entry}");
    let shown = listed(&hub, "spaced");
    assert_eq!((&shown["state"], &shown["engine"][0]), (&json!("On"), &json!(program)), "{shown}");
    not_stale(&hub, "spaced");

    // A library in such a folder, opened by a session: one argument too.
    let library = library_at(docs.join("Photos é").join("Holiday 2026"));
    let library = arg(&library);
    let mut session = hub.connect("spaced");
    session.initialize("client-a");
    let opened = session.tool("library_open", json!({ "path": library }));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(hub.engine_args(), ["mcp", "--automation-read-root", docs_arg, "--automation-write-root", docs_arg, "--library", library]);
    not_stale(&hub, "spaced");
}

/// `crafthub list` shows the app on, and doesn't ask for a restart to apply its settings.
fn not_stale(hub: &TestHub, id: &str) {
    let said = hub.run(&["list", id]);
    let line = said.lines().find(|line| line.split_whitespace().next() == Some(id)).unwrap_or_else(|| panic!("{id} isn't listed: {said}"));
    assert_eq!(line.split_whitespace().nth(2), Some("on"), "{said}");
    assert!(!line.contains("restart to apply settings"), "{said}");
}

/// An engine kept to some folders keeps its libraries there too: a library outside them is refused,
/// `..` and all, without restarting the engine or making the folder; one inside opens as before.
fn a_library_outside_the_apps_folders_is_refused() {
    let hub = TestHub::new("a_library_outside_the_apps_folders_is_refused");
    let port = hub.add_app("fake");
    let docs = hub.user.join("Docs");
    fs::create_dir_all(&docs).unwrap();
    let elsewhere = hub.user.join("Elsewhere");
    hub.run(&["root", "fake", arg(&docs)]);
    let mut session = hub.connect("fake");
    session.initialize("client-a");
    hub.wait_for_server(port, "the engine", |status| status["engine"]["state"] == "ready");
    let starts = hub.engine_starts().len();

    let outside = [
        elsewhere.join("Lib"),
        docs.join("..").join("Elsewhere").join("Lib"),
        // Through a folder that isn't there yet: the system can't resolve the `..` after it.
        docs.join("not yet").join("..").join("..").join("Elsewhere").join("Lib"),
    ];
    for path in &outside {
        let path = arg(path);
        let refused = session.tool("library_open", json!({ "path": path, "create": true }));
        assert_eq!(refused["isError"], true, "{path}: {refused}");
        assert_eq!(
            text(&refused),
            format!(
                "{path} is outside the folders this app may use ({}). Choose a library in one of them, or let the app use that folder in the hub's panel \
                 (Change… next to its folders).",
                arg(&docs)
            )
        );
        assert_eq!(hub.engine_starts().len(), starts, "{path}: the engine was restarted");
        assert!(!elsewhere.exists(), "{path}: the folder was made");
    }

    // Inside them, a new library opens as before: the engine restarts on it.
    let inside = docs.join("Lib");
    let inside = arg(&inside);
    let opened = session.tool("library_open", json!({ "path": inside, "create": true }));
    assert_eq!(opened["isError"], false, "{opened}");
    assert_eq!(text(&opened), format!("Library open: {inside}"));
    assert_eq!(hub.engine_starts().len(), starts + 1);
    assert!(hub.engine_args().ends_with(&["--library".to_string(), inside.to_string()]), "{:?}", hub.engine_args());
    assert_eq!(hub.status(port).expect("the server answers")["library"], inside);
    // Whatever the case of the folder's name, where the system ignores it.
    if cfg!(windows) {
        let shouted = hub.user.join("DOCS").join("Lib 2");
        let opened = session.tool("library_open", json!({ "path": arg(&shouted), "create": true }));
        assert_eq!(opened["isError"], false, "{opened}");
    }
}
