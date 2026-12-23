//! The hub's settings and the AI clients' files when something is off: settings that can't be
//! read, a client's file that can't be, ports already given out, folders that aren't there, apps
//! that can't be added, paths with spaces, uninstalling. What must never happen: settings lost,
//! a client's file broken or left with a dead entry, an engine given folders it shouldn't have.

use crate::common::install_dir;
use crate::scenarios::Test;
use crate::support::{
    arg, free_port, library_at, listed, port_in_use, server_starts, servers_in, skip, text, use_test_client, wait_for, wait_gone, Process, Program, TestHub,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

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
    ("someone_elses_entry_is_replaced_once_with_a_copy_kept", someone_elses_entry_is_replaced_once_with_a_copy_kept),
    ("turning_off_leaves_someone_elses_entry_alone", turning_off_leaves_someone_elses_entry_alone),
    ("a_client_keeps_its_five_newest_copies", a_client_keeps_its_five_newest_copies),
    ("enabling_a_client_keeps_its_file_from_before_the_hub", enabling_a_client_keeps_its_file_from_before_the_hub),
    ("folders_given_for_a_live_server_are_said_to_be_its_apps", folders_given_for_a_live_server_are_said_to_be_its_apps),
    ("a_client_described_again_takes_its_servers_along", a_client_described_again_takes_its_servers_along),
    ("claude_code_gets_the_apps_through_its_own_program", claude_code_gets_the_apps_through_its_own_program),
    ("a_server_claude_code_refuses_takes_nothing_away", a_server_claude_code_refuses_takes_nothing_away),
    ("an_app_registered_by_the_hub_from_elsewhere_is_on", an_app_registered_by_the_hub_from_elsewhere_is_on),
    ("a_client_turned_off_is_left_as_it_was_found", a_client_turned_off_is_left_as_it_was_found),
    ("a_toml_client_gets_a_table_of_its_own", a_toml_client_gets_a_table_of_its_own),
    ("a_described_client_keeps_its_comments_and_an_unknown_format_is_said", a_described_client_keeps_its_comments_and_an_unknown_format_is_said),
    ("an_app_started_like_another_is_given_its_folders_the_same_way", an_app_started_like_another_is_given_its_folders_the_same_way),
    ("removing_an_app_finishes_when_a_clients_file_cant_be_read", removing_an_app_finishes_when_a_clients_file_cant_be_read),
    ("a_broken_file_that_cant_have_the_app_fails_nothing", a_broken_file_that_cant_have_the_app_fails_nothing),
    ("a_described_client_with_a_broken_file_can_be_forgotten", a_described_client_with_a_broken_file_can_be_forgotten),
    ("the_live_server_of_an_app_uninstalled_since_can_still_be_taken_out", the_live_server_of_an_app_uninstalled_since_can_still_be_taken_out),
    ("ports_already_given_or_taken_are_refused", ports_already_given_or_taken_are_refused),
    ("a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps", a_server_on_an_apps_port_is_asked_only_if_it_is_the_apps),
    ("programs_that_never_answer_on_the_apps_ports_are_waited_for_together", programs_that_never_answer_on_the_apps_ports_are_waited_for_together),
    ("add_refuses_what_it_cant_use_and_changes_nothing", add_refuses_what_it_cant_use_and_changes_nothing),
    ("a_former_id_adds_no_second_copy_and_hides_nothing", a_former_id_adds_no_second_copy_and_hides_nothing),
    ("an_app_renamed_since_it_was_added_is_reached_by_its_new_name", an_app_renamed_since_it_was_added_is_reached_by_its_new_name),
    ("a_custom_app_keeps_its_program_as_a_full_path_and_its_port", a_custom_app_keeps_its_program_as_a_full_path_and_its_port),
    ("adding_a_running_app_on_another_port_moves_its_server", adding_a_running_app_on_another_port_moves_its_server),
    ("only_an_app_that_was_added_is_restarted", only_an_app_that_was_added_is_restarted),
    ("on_starts_nothing_when_the_only_clients_file_is_broken", on_starts_nothing_when_the_only_clients_file_is_broken),
    ("on_registers_where_it_can_and_says_where_it_could_not", on_registers_where_it_can_and_says_where_it_could_not),
    ("on_says_where_it_could_not_register_when_the_engine_fails_too", on_says_where_it_could_not_register_when_the_engine_fails_too),
    ("on_without_a_client_says_how_to_enable_one", on_without_a_client_says_how_to_enable_one),
    ("uninstall_takes_out_what_the_hub_put_there_and_nothing_else", uninstall_takes_out_what_the_hub_put_there_and_nothing_else),
    ("uninstall_with_settings_that_cant_be_read_still_cleans_the_clients", uninstall_with_settings_that_cant_be_read_still_cleans_the_clients),
    ("uninstall_finds_the_programs_in_the_folder_they_were_installed_in", uninstall_finds_the_programs_in_the_folder_they_were_installed_in),
    ("an_update_goes_where_the_programs_were_put", an_update_goes_where_the_programs_were_put),
    ("uninstall_leaves_a_bin_folder_with_other_things_in_it", uninstall_leaves_a_bin_folder_with_other_things_in_it),
    ("paths_with_spaces_and_accents_reach_the_engine_whole", paths_with_spaces_and_accents_reach_the_engine_whole),
    ("a_library_outside_the_apps_folders_is_refused", a_library_outside_the_apps_folders_is_refused),
    ("a_hub_folder_given_from_the_current_one_is_the_servers_too", a_hub_folder_given_from_the_current_one_is_the_servers_too),
    ("apps_in_a_folder_named_for_them_are_found_and_run_from_there", apps_in_a_folder_named_for_them_are_found_and_run_from_there),
    ("setup_turns_on_what_is_installed_and_says_where", setup_turns_on_what_is_installed_and_says_where),
    ("all_stands_for_every_app_added", all_stands_for_every_app_added),
    ("a_snippet_is_what_on_writes", a_snippet_is_what_on_writes),
    ("an_app_the_hub_does_not_know_is_refused_everywhere", an_app_the_hub_does_not_know_is_refused_everywhere),
    ("the_catalog_and_the_tools_to_fetch_are_shown", the_catalog_and_the_tools_to_fetch_are_shown),
];

// ---------------------------------------------------------------- helpers

/// The stand-in engine's program at `to` too: a hard link, so that it is never a file just written.
/// On Linux a program can't start while a file it was copied to is still open for writing, and
/// with every test running at once, another test's new process may hold it open a moment.
fn place_engine(hub: &TestHub, to: &Path) {
    if fs::hard_link(hub.engine(), to).is_err() {
        fs::copy(hub.engine(), to).unwrap();
        thread::sleep(Duration::from_millis(500));
    }
}

/// Puts the stand-in engine where PdfCraft's tool is installed. ArtCraft's list has the app under
/// `pdfcraft`, with `printcraft` as the id it had before.
fn install_pdfcraft(hub: &TestHub) -> PathBuf {
    let program = install_dir(&hub.user, "PdfCraft").join(crafthub::paths::exe_name("pdfcraft-cli"));
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    place_engine(hub, &program);
    program
}

/// Describes a JSON client to the hub, with its settings file there, and enables it if asked.
fn add_client(hub: &TestHub, id: &str, file: &Path, enable: bool) {
    fs::create_dir_all(file.parent().expect("a settings file has a folder")).unwrap();
    hub.run(&["clients", "add", id, "--file", arg(file)]);
    if enable {
        hub.run(&["clients", "on", id]);
    }
}

fn config_file(hub: &TestHub) -> PathBuf {
    hub.home.join("config.toml")
}

/// The hub's settings, parsed.
fn settings(hub: &TestHub) -> toml::Table {
    let text = fs::read_to_string(config_file(hub)).unwrap_or_default();
    text.parse().unwrap_or_else(|e| panic!("the settings don't parse ({e}): {text}"))
}

/// An app's settings, parsed.
fn app_settings(hub: &TestHub, id: &str) -> toml::Value {
    settings(hub).get("apps").and_then(|apps| apps.get(id)).cloned().unwrap_or_else(|| panic!("{id} isn't in the settings"))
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

/// Whether `command` is the hub's own program, though perhaps by another path (macOS's temporary
/// folder is behind a link, and Windows may give a short name for it).
fn is_hub_program(hub: &TestHub, command: &str) -> bool {
    let real = fs::canonicalize(command).ok();
    real.is_some() && real == fs::canonicalize(hub.program()).ok()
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

fn same_folder(a: &Path, b: &Path) -> bool {
    let a = fs::canonicalize(a).ok();
    a.is_some() && a == fs::canonicalize(b).ok()
}

/// The stand-in engine's program name on this system.
fn engine_name(hub: &TestHub) -> String {
    hub.engine().file_name().expect("a program has a name").to_string_lossy().into_owned()
}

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

// ---------------------------------------------------------------- settings that can't be read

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
/// must have let go of its own port. Read from the tests as they are on disk.
fn checks_that_nothing_started_ask_the_hub() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("e2e");
    // Spelled in two parts, so this line isn't one it finds.
    let free = concat!("port", "_in_use(");
    let mut wrong = Vec::new();
    for entry in fs::read_dir(&dir).expect("the tests' folder").flatten() {
        let path = entry.path();
        let Ok(source) = fs::read_to_string(&path) else { continue };
        // The whole statement: a long one goes over several lines.
        for (at, _) in source.match_indices(free) {
            let start = source[..at].rfind([';', '{', '}']).map_or(0, |before| before + 1);
            let end = source[at..].find(';').map_or(source.len(), |after| at + after);
            if source[start..end].to_lowercase().contains("started") {
                let line = source[..at].lines().count();
                wrong.push(format!("{}:{line}: {}", path.file_name().unwrap_or_default().to_string_lossy(), source[start..end].trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "these tell whether a server started by whether its port is free; ask `hub.server_started_on(port)`:\n{}", wrong.join("\n"));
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

// ---------------------------------------------------------------- folders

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
    let docs = hub.user.join("Docs");
    fs::create_dir_all(&docs).unwrap();

    let over = AtomicBool::new(false);
    let said = thread::scope(|scope| {
        scope.spawn(|| {
            let mut taken = None;
            // (Not for ever: `run_failing` ends the test when the command does well.)
            let deadline = Instant::now() + Duration::from_secs(60);
            while !over.load(Ordering::Relaxed) && Instant::now() < deadline {
                taken = taken.or_else(|| TcpListener::bind((Ipv4Addr::LOCALHOST, live_port)).ok());
                thread::sleep(Duration::from_millis(1));
            }
            assert!(taken.is_some(), "the live server never let go of its port");
        });
        let said = hub.run_failing(&["root", "fake", arg(&docs)]);
        over.store(true, Ordering::Relaxed);
        said
    });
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
    let mut programs = std::iter::repeat_with(|| Program::anywhere(drop));
    let app = programs.find(|app| !port_in_use(app.port + 100)).unwrap();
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

// ---------------------------------------------------------------- the clients' files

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
    assert!(!port_in_use(port), "the server still runs");

    // The person puts a server of their own under the name in the enabled client: `off` keeps it.
    hub.run(&["on", "fake"]);
    fs::write(&client, other).unwrap();
    hub.run(&["off", "fake"]);
    assert_eq!(fs::read_to_string(&client).unwrap(), other);
    assert!(!port_in_use(port), "the server still runs");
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

// ---------------------------------------------------------------- ports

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

/// A program that isn't the hub's has an app's port and never answers: each is waited for 3 seconds.
fn programs_that_never_answer_on_the_apps_ports_are_waited_for_together() {
    let hub = TestHub::new("programs_that_never_answer_on_the_apps_ports_are_waited_for_together");
    let client = use_test_client(&hub);
    let ports: Vec<u16> = ["one", "two", "three", "four"].map(|id| hub.add_app(id)).to_vec();
    // Turned on, without a server started.
    fs::write(&client, hub.run(&["snippet"])).unwrap();
    let _silent: Vec<TcpListener> = ports.iter().map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).unwrap()).collect();

    let timed = |args: &[&str]| {
        let began = Instant::now();
        let said = hub.run(args);
        assert!(began.elapsed() < Duration::from_secs(9), "`crafthub {}`: one after the other they take 12 s: {:?}", args.join(" "), began.elapsed());
        said
    };
    assert!(timed(&["guide"]).contains("Apps that are on: four, one, three, two."));
    assert_eq!(serde_json::from_str::<Value>(&timed(&["snippet"])).unwrap()["mcpServers"], servers_in(&client));
    let listed: Value = serde_json::from_str(&timed(&["list", "--json"])).unwrap();
    let taken = listed.as_array().unwrap().iter().filter(|app| app["state"] == "Port in use").count();
    assert_eq!(taken, 4, "{listed}");
}

// ---------------------------------------------------------------- adding apps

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
    let before = hub.wait_for_server(port, "the server on its new port", ready);
    hub.run(&["restart", "pdfcraft"]);
    assert_ne!(hub.wait_for_server(port, "the server again", ready)["pid"], before["pid"]);
    // Adding it again changes the one there is.
    hub.run(&["add", "pdfcraft", "--name", "Papers", "--off"]);
    assert_eq!((kept(), app_settings(&hub, "printcraft")["name"].as_str()), (vec!["printcraft".to_string()], Some("Papers")));

    hub.move_app("pdfcraft-live");
    hub.run(&["on", "pdfcraft-live"]);
    assert_eq!(on(), ["printcraft", "printcraft-live"]);
    hub.run(&["remove", "pdfcraft-live"]);
    assert_eq!((on(), app_settings(&hub, "printcraft").get("live")), (vec!["printcraft".to_string()], None));

    hub.run(&["off", "pdfcraft"]);
    assert!(on().is_empty() && !port_in_use(port), "{:?}", on());
    hub.run(&["on", "pdfcraft"]);
    hub.run(&["remove", "pdfcraft"]);
    assert!(on().is_empty() && !port_in_use(port), "{:?}", on());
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

// ---------------------------------------------------------------- turning on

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

// ---------------------------------------------------------------- uninstalling

/// Uninstalling turns the apps off, takes them out of the clients and deletes the files the hub
/// keeps, half-written ones included; whatever else is in the hub's folder stays, and so does the
/// folder. Without --yes and nobody at a terminal to ask, it does nothing.
fn uninstall_takes_out_what_the_hub_put_there_and_nothing_else() {
    let test = "uninstall_takes_out_what_the_hub_put_there_and_nothing_else";
    let hub = TestHub::new(test);
    let client = use_test_client(&hub);
    let port = hub.add_app("fake");
    hub.run(&["on", "fake"]);
    hub.wait_for_server(port, "the server", |status| status["engine"]["state"] == "ready");
    // What a crash halfway through saving the settings leaves, and a file of the person's own.
    let half = hub.home.join("config.toml.crafthub-tmp-1-2");
    fs::write(&half, "half written").unwrap();
    let notes = hub.home.join("notes.txt");
    fs::write(&notes, "mine").unwrap();
    let (saved, registered) = (fs::read(config_file(&hub)).unwrap(), fs::read(&client).unwrap());

    let said = hub.run_failing(&["uninstall"]);
    assert!(said.contains("Uninstalling Craft MCP Hub will:") && said.contains("Run `crafthub uninstall --yes` to uninstall without being asked."), "{said}");
    assert_eq!(fs::read(config_file(&hub)).unwrap(), saved);
    assert_eq!(fs::read(&client).unwrap(), registered);
    assert!(half.exists() && hub.status(port).is_some(), "uninstall did something without being told to");

    let said = hub.run(&["uninstall", "--yes"]);
    assert!(said.contains("fake turned off") && said.contains("Craft MCP Hub is uninstalled."), "{said}");
    assert!(said.contains(&format!("The hub's files deleted from {} (other files in it were kept)", hub.home.display())), "{said}");
    assert_eq!(servers_in(&client), json!({}));
    wait_for("the server to stop", || (!port_in_use(port)).then_some(()));
    let left: Vec<String> = fs::read_dir(&hub.home).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["notes.txt"], "{said}");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "mine");

    let said = hub.run(&["uninstall"]);
    assert_eq!(said.trim(), "Craft MCP Hub is not installed here: there is nothing to remove.");
}

/// Settings that can't be read don't say which apps are on: every app the catalog knows, and its
/// live server, is taken out of every client, and the settings file is kept, saying so.
fn uninstall_with_settings_that_cant_be_read_still_cleans_the_clients() {
    let test = "uninstall_with_settings_that_cant_be_read_still_cleans_the_clients";
    let hub = TestHub::new(test);
    // Cursor has the hub's PhotoCraft and PhotoCraft Live, and a server of its own.
    let cursor = hub.user.join(".cursor").join("mcp.json");
    fs::create_dir_all(cursor.parent().unwrap()).unwrap();
    let program = arg(hub.program());
    let ours = |app: &str| json!({ "type": "stdio", "command": program, "args": ["connect", app] });
    let keep = json!({ "command": "npx", "args": ["keep"] });
    let servers = json!({ "mcpServers": { "photocraft": ours("photocraft"), "photocraft-live": ours("photocraft-live"), "keep": keep } });
    fs::write(&cursor, serde_json::to_string_pretty(&servers).unwrap()).unwrap();
    let file = config_file(&hub);
    fs::write(&file, "[apps.photocraft]\nport = 70000\n").unwrap();
    let broken = fs::read(&file).unwrap();
    fs::create_dir_all(hub.home.join("logs")).unwrap();
    fs::write(hub.home.join("logs").join("photocraft.log"), "a line").unwrap();

    // What the person is asked to agree to is what is done.
    let plan = hub.run_failing(&["uninstall"]);
    assert!(plan.contains("Turn off every app the hub knows") && plan.contains("take them out of Cursor\n"), "{plan}");
    assert!(plan.contains("keep config.toml, which can't be read"), "{plan}");

    let said = hub.run_failing(&["uninstall", "--yes"]);
    assert!(said.contains("PhotoCraft taken out of the AI clients") && said.contains("PhotoCraft Live taken out of the AI clients"), "{said}");
    assert_eq!(servers_in(&cursor), json!({ "keep": keep }), "{said}");
    assert_eq!(fs::read(&file).unwrap(), broken, "{said}");
    assert!(said.contains(&format!("{} can't be read: ", file.display())) && said.contains("it may name custom apps still in an AI client"), "{said}");
    assert!(said.contains("Uninstalled, except for what is listed above."), "{said}");
    for name in ["logs", "backup", "token", "config.lock"] {
        assert!(!hub.home.join(name).exists(), "{name} is still there");
    }
}

/// Installed in a folder of the person's choice, which the install script noted, the programs are
/// deleted from there. On Windows a running program can't be: they are left, and named.
fn uninstall_finds_the_programs_in_the_folder_they_were_installed_in() {
    let hub = TestHub::new("uninstall_finds_the_programs_in_the_folder_they_were_installed_in");
    let tools = hub.user.join("My tools");
    fs::create_dir_all(&tools).unwrap();
    let programs = ["crafthub", "crafthub-panel"].map(|name| tools.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)));
    for program in &programs {
        fs::write(program, "a program").unwrap();
    }
    let said = |also: Option<&Path>| {
        fs::create_dir_all(&hub.home).unwrap();
        fs::write(hub.home.join("install-dir"), format!("{}\n", tools.display())).unwrap();
        if let Some(mine) = also {
            fs::write(mine, "mine").unwrap();
        }
        hub.run(&["uninstall", "--yes"])
    };
    if cfg!(windows) {
        let alone = said(None);
        assert!(alone.contains(&format!("Leave the programs in {} for you to delete", tools.display())), "{alone}");
        assert!(alone.contains(&format!("Delete {} once this window is closed, and take it out of your PATH", tools.display())), "{alone}");
        let mine = tools.join("mine.exe");
        let shared = said(Some(&mine));
        assert!(shared.contains(&format!("Delete {} and {} once", programs[0].display(), programs[1].display())), "{shared}");
        assert!(shared.contains(&format!("take {} out of your PATH if nothing else there needs it", tools.display())), "{shared}");
        // Installed again since, in the usual folder: the note of the first one stays.
        let bin = hub.home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("crafthub.exe"), "a program").unwrap();
        let both = said(None);
        for folder in [&tools, &bin] {
            assert!(both.contains(&format!("Leave the programs in {} for you to delete", folder.display())), "{both}");
        }
        assert!(both.contains(&format!("take {} out of your PATH if nothing else there needs it", tools.display())), "{both}");
        assert!(both.contains(&format!("Delete {} once this window is closed, and take it out of your PATH", bin.display())), "{both}");
        fs::remove_dir_all(&hub.home).unwrap();
    } else {
        let mine = tools.join("mine");
        // Installed again since, in the usual folder: the note of the first one stays.
        let usual = hub.user.join(".local/bin/crafthub");
        fs::create_dir_all(usual.parent().unwrap()).unwrap();
        fs::write(&usual, "a program").unwrap();
        let gone = said(Some(&mine));
        assert!(!usual.exists(), "{gone}");
        assert!(gone.contains(&format!("{} deleted", programs[0].display())) && gone.contains("Craft MCP Hub is uninstalled."), "{gone}");
        assert!(mine.is_file() && !programs[0].exists() && !programs[1].exists(), "{gone}");
    }
    assert!(!hub.home.exists());
}

/// The install script for macOS and Linux, with a release of our own in the network's place: also the
/// line without a folder, which is what an update is, puts the programs where they are.
fn an_update_goes_where_the_programs_were_put() {
    let hub = TestHub::new("an_update_goes_where_the_programs_were_put");
    let (stubs, release) = (hub.user.join("stubs"), hub.user.join("release"));
    let script = |file: PathBuf, lines: &str| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("#!/bin/sh\n{lines}\n")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    };
    script(stubs.join("uname"), "case $1 in -s) echo Linux ;; -m) echo x86_64 ;; esac");
    script(
        stubs.join("curl"),
        "for out; do :; done\n\
         case $out in\n\
         *.sha256) { sha256sum \"${out%.sha256}\" 2>/dev/null || shasum -a 256 \"${out%.sha256}\"; } > \"$out\" ;;\n\
         *) tar -czf \"$out\" -C \"$RELEASE\" crafthub ;;\n\
         esac",
    );
    script(release.join("crafthub"), "if [ \"$1\" = --version ]; then echo 'crafthub 9.9'; fi");
    // In front of the system's: nothing is asked of the network.
    let path = std::env::join_paths(std::iter::once(stubs).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let slashes = |path: &Path| arg(path).replace('\\', "/");
    let install = |dir: Option<&str>| {
        let mut sh = Command::new("sh");
        sh.arg(slashes(&Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh"))).current_dir(&hub.user);
        sh.env("PATH", &path).env("HOME", slashes(&hub.user)).env("CRAFTHUB_HOME", slashes(&hub.home)).env("RELEASE", slashes(&release));
        sh.env_remove("CRAFTHUB_INSTALL_DIR").envs(dir.map(|dir| ("CRAFTHUB_INSTALL_DIR", dir)));
        // Where the shell of who has set it looks for a folder before the one it is in.
        sh.env("CDPATH", "elsewhere");
        let output = match sh.output() {
            Err(why) if why.kind() == ErrorKind::NotFound && cfg!(windows) => skip("there is no sh here (Git for Windows has one)"),
            output => output.unwrap(),
        };
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{said}{}", String::from_utf8_lossy(&output.stderr));
        said
    };
    let (chosen, usual) = (hub.user.join("My tools"), hub.user.join(".local/bin"));
    let program = |dir: &Path| dir.join("crafthub").is_file();

    fs::create_dir_all(hub.user.join("elsewhere").join("My tools")).unwrap();

    // Given from the folder one is in, it is said and noted in full.
    let said = install(Some("My tools"));
    assert!(said.contains("Installed in /") && said.contains("export PATH=\"/") && said.contains("/My tools:$PATH\""), "{said}");
    assert!(fs::read_to_string(hub.home.join("install-dir")).unwrap().starts_with('/'), "{said}");
    script(chosen.join("crafthub"), "echo the version before");
    let said = install(None);
    assert!(said.contains("crafthub restart all"), "it is an update: {said}");
    assert_eq!((fs::read_to_string(chosen.join("crafthub")).unwrap().contains("9.9"), program(&usual)), (true, false), "{said}");
    // That folder is no more: the usual one.
    fs::remove_dir_all(&chosen).unwrap();
    let said = install(None);
    assert_eq!((program(&chosen), program(&usual)), (false, true), "{said}");
}

/// The hub's folder may be one that holds other things, a `bin` of the person's own among them.
fn uninstall_leaves_a_bin_folder_with_other_things_in_it() {
    let hub = TestHub::new("uninstall_leaves_a_bin_folder_with_other_things_in_it");
    hub.add_app("fake");
    let mine = hub.home.join("bin").join("mine");
    fs::create_dir_all(mine.parent().unwrap()).unwrap();
    fs::write(&mine, "mine").unwrap();
    let said = hub.run(&["uninstall", "--yes"]);
    assert_eq!(fs::read_to_string(&mine).unwrap(), "mine", "{said}");
    fs::remove_file(&mine).unwrap();
    let said = hub.run(&["uninstall"]);
    assert_eq!(said.trim(), "Craft MCP Hub is not installed here: there is nothing to remove.");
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

// ---------------------------------------------------------------- paths with spaces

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

// ---------------------------------------------------------------- folders named for apps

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

/// `crafthub list` shows the app on, and doesn't ask for a restart to apply its settings.
fn not_stale(hub: &TestHub, id: &str) {
    let said = hub.run(&["list", id]);
    let line = said.lines().find(|line| line.split_whitespace().next() == Some(id)).unwrap_or_else(|| panic!("{id} isn't listed: {said}"));
    assert_eq!(line.split_whitespace().nth(2), Some("on"), "{said}");
    assert!(!line.contains("restart to apply settings"), "{said}");
}

// ---------------------------------------------------------------- libraries and folders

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
