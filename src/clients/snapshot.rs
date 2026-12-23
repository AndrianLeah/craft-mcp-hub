//! What all the enabled clients have registered, read once.

use super::formats::Servers;
use super::{enabled, registration, Client, Registration};
use crate::config::Config;
use crate::paths;
use std::path::Path;

/// What the enabled clients have registered, read once for a whole list of apps.
pub struct Snapshot {
    entries: Vec<(&'static Client, Option<Servers>)>,
}

#[cfg(test)]
impl Snapshot {
    /// The servers these clients have, as their settings files would give them.
    pub fn of_servers(entries: Vec<(&'static Client, Servers)>) -> Snapshot {
        Snapshot { entries: entries.into_iter().map(|(client, servers)| (client, Some(servers))).collect() }
    }
}

/// Where one app stands in the enabled clients.
#[derive(Default)]
pub struct Summary {
    /// Clients where the hub's bridge is registered.
    pub ours: Vec<&'static Client>,
    /// Clients that don't have it, or can't start the one they have.
    pub missing: Vec<&'static Client>,
    /// Clients where something else is registered under the app's name, with what.
    pub other: Vec<(&'static Client, String)>,
}

impl Snapshot {
    pub fn take(config: &Config) -> Snapshot {
        Snapshot { entries: enabled(config).into_iter().map(|client| (client, client.registered())).collect() }
    }

    pub fn clients(&self) -> impl Iterator<Item = &'static Client> + '_ {
        self.entries.iter().map(|(client, _)| *client)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether clients are enabled but none of their settings could be read just now.
    pub fn unreadable(&self) -> bool {
        !self.entries.is_empty() && self.entries.iter().all(|(_, servers)| servers.is_none())
    }

    /// The clients whose settings couldn't be read just now.
    pub fn unread(&self) -> impl Iterator<Item = &'static Client> + '_ {
        self.entries.iter().filter(|(_, servers)| servers.is_none()).map(|(client, _)| *client)
    }

    pub fn of(&self, app: &str) -> Summary {
        let mut summary = Summary::default();
        for (client, servers) in &self.entries {
            // A client whose settings can't be read right now is left out rather than guessed at.
            match servers.as_ref().map(|servers| registration(servers, app)) {
                Some(Registration::Ours) => summary.ours.push(*client),
                // It goes on working from there, until that copy of the hub is taken away.
                Some(Registration::OursElsewhere(hub)) if is_there(&hub) => summary.ours.push(*client),
                Some(Registration::OursElsewhere(_)) => summary.missing.push(*client),
                Some(Registration::Missing) => summary.missing.push(*client),
                Some(Registration::Other(what)) => summary.other.push((*client, what)),
                None => {}
            }
        }
        summary
    }
}

/// Whether the program of an entry is there: a path, or a name found on PATH.
fn is_there(program: &str) -> bool {
    if program.contains(['/', '\\']) {
        Path::new(program).is_file()
    } else {
        paths::find_in_path(program).is_some()
    }
}
