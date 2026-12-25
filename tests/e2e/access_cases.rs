//! Who may open the hub's folder: on Windows a program can open it to other users, and there a
//! sandbox's commands run as one.

use crate::common::close_to_me;
#[cfg(windows)]
use crate::common::{access_list, icacls, GUESTS};
use crate::scenarios::Test;
#[cfg(windows)]
use crate::support::{arg, log, use_test_client};
use crate::support::{skip, TestHub};
use std::fs;

pub const ALL: &[Test] = &[
    ("a_user_the_hubs_folder_is_closed_to_is_told_what_to_do", a_user_the_hubs_folder_is_closed_to_is_told_what_to_do),
    ("a_hub_folder_opened_to_others_is_closed_by_the_next_command", a_hub_folder_opened_to_others_is_closed_by_the_next_command),
    ("a_hub_folder_is_closed_as_soon_as_it_is_made", a_hub_folder_is_closed_as_soon_as_it_is_made),
    ("a_hub_folder_that_cant_be_closed_is_used_and_the_log_says_so", a_hub_folder_that_cant_be_closed_is_used_and_the_log_says_so),
];

/// Whatever the command: also the one that an AI agent reads the guide with, and the bridge.
fn a_user_the_hubs_folder_is_closed_to_is_told_what_to_do() {
    let hub = TestHub::new("a_user_the_hubs_folder_is_closed_to_is_told_what_to_do");
    let open_again = close_to_me(&hub.home);
    let still_open = fs::read_dir(&hub.home).is_ok();
    let said = (!still_open).then(|| [&["list"][..], &["guide"], &["connect", "fake"]].map(|args| hub.ask(args)));
    open_again();
    let Some(said) = said else { skip("nothing is closed to the computer's administrator") };
    for (worked, said) in said {
        assert!(!worked && said.contains("is closed to this user. In a sandbox, run this command outside it."), "{said}");
        assert_eq!(said.trim().lines().count(), 1, "nothing else: {said}");
    }
}

#[cfg(not(windows))]
const ELSEWHERE: &str = "on macOS and Linux each file is made for the user alone";

fn a_hub_folder_opened_to_others_is_closed_by_the_next_command() {
    #[cfg(not(windows))]
    skip(ELSEWHERE);
    #[cfg(windows)]
    {
        let hub = TestHub::new("a_hub_folder_opened_to_others_is_closed_by_the_next_command");
        use_test_client(&hub);
        hub.add_app("fake");
        hub.run(&["on", "fake"]);
        icacls(&hub.home, &["/grant", &format!("{GUESTS}:(OI)(CI)(M)")]);
        let token = hub.home.join("access-token");
        assert!(access_list(&token).contains(";BG)"), "the test's own work");
        hub.run(&["list"]);
        for path in [&hub.home, &token, &hub.home.join("config.toml"), &hub.home.join("logs").join("fake.log")] {
            assert!(!access_list(path).contains(";BG)"), "{}: {}", path.display(), access_list(path));
        }
        // The server that was running goes on, and its app with it.
        assert!(hub.run(&["check", "fake"]).contains("OK"));
    }
}

fn a_hub_folder_is_closed_as_soon_as_it_is_made() {
    #[cfg(not(windows))]
    skip(ELSEWHERE);
    #[cfg(windows)]
    {
        let hub = TestHub::new("a_hub_folder_is_closed_as_soon_as_it_is_made");
        fs::remove_dir_all(&hub.home).unwrap();
        icacls(hub.home.parent().unwrap(), &["/grant", &format!("{GUESTS}:(OI)(CI)(M)")]);
        // One command, which finds no folder as it starts.
        hub.run(&["clients", "add", "mine", "--file", arg(&hub.user.join("mine.json"))]);
        assert!(hub.home.join("config.toml").exists());
        assert!(!access_list(&hub.home).contains(";BG)"), "{}", access_list(&hub.home));
    }
}

fn a_hub_folder_that_cant_be_closed_is_used_and_the_log_says_so() {
    #[cfg(not(windows))]
    skip(ELSEWHERE);
    #[cfg(windows)]
    {
        let hub = TestHub::new("a_hub_folder_that_cant_be_closed_is_used_and_the_log_says_so");
        use_test_client(&hub);
        hub.add_app("fake");
        let me = std::env::var("USERNAME").unwrap();
        // The last is the folder's owner, who otherwise can always say who may use it.
        let all = [me.as_str(), GUESTS, "*S-1-3-4"].map(|who| format!("{who}:(OI)(CI)(M)"));
        icacls(&hub.home, &["/reset"]);
        icacls(&hub.home, &["/inheritance:r", "/grant:r", &all[0], "/grant:r", &all[1], "/grant:r", &all[2]]);
        hub.run(&["on", "fake"]);
        assert!(hub.run(&["check", "fake"]).contains("OK"));
        let log = log(&hub, "fake");
        assert!(log.contains("may be open to others, and can't be closed") && log.contains(&*hub.home.to_string_lossy()), "{log}");
    }
}
