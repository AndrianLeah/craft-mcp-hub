//! Updating and uninstalling: what goes, what stays, and in which folder.

use crate::scenarios::Test;
use crate::support::{arg, config_file, port_in_use, servers_in, skip, use_test_client, wait_for, TestHub};
use serde_json::json;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const ALL: &[Test] = &[
    ("uninstall_takes_out_what_the_hub_put_there_and_nothing_else", uninstall_takes_out_what_the_hub_put_there_and_nothing_else),
    ("uninstall_with_settings_that_cant_be_read_still_cleans_the_clients", uninstall_with_settings_that_cant_be_read_still_cleans_the_clients),
    ("uninstall_finds_the_programs_in_the_folder_they_were_installed_in", uninstall_finds_the_programs_in_the_folder_they_were_installed_in),
    ("an_update_goes_where_the_programs_were_put", an_update_goes_where_the_programs_were_put),
    ("uninstall_leaves_a_bin_folder_with_other_things_in_it", uninstall_leaves_a_bin_folder_with_other_things_in_it),
];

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
    // What a version up to 1.3.0 kept. Not a token: the apps have their usual ports here, where whoever
    // runs the tests may have a hub of such a version, and its servers could then be this one's.
    fs::write(hub.home.join("token"), "a token").unwrap();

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
    for name in ["logs", "backup", "access-token", "token", "config.lock"] {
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
        let text = file.with_extension("text");
        fs::write(&text, format!("#!/bin/sh\n{lines}\n")).unwrap();
        // Copied by another program: one that a test starts meanwhile would have the file open for
        // writing if this one wrote it, and Linux doesn't run a file that is.
        if cfg!(unix) {
            assert!(Command::new("sh").args(["-c", "cp \"$1\" \"$2\" && chmod 755 \"$2\"", "sh", arg(&text), arg(&file)]).status().unwrap().success());
        } else {
            fs::copy(&text, &file).unwrap();
        }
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
    // In front of the system's, so that nothing is asked of the network. The shell puts them there:
    // the `sh` in the `bin` of Git for Windows starts by putting its own programs before all others.
    let with_stubs = r#"PATH="$(CDPATH='' cd "$STUBS" && pwd):$PATH"; . "$1""#;
    let slashes = |path: &Path| arg(path).replace('\\', "/");
    let install = |dir: Option<&str>| {
        let mut sh = Command::new("sh");
        sh.args(["-c", with_stubs, "sh", &slashes(&Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh"))]).current_dir(&hub.user);
        sh.env("STUBS", slashes(&stubs)).env("HOME", slashes(&hub.user)).env("CRAFTHUB_HOME", slashes(&hub.home)).env("RELEASE", slashes(&release));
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
