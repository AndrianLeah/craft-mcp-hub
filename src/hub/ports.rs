//! Which port is whose: the ones the hub has given out, what else may have one, and a free one for
//! an app.

use super::*;
use crate::control::Stranger;
use std::fmt;

/// Why a port can't be an app's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortConflict {
    /// The system keeps the ports below 1024.
    Reserved(u16),
    /// The hub has already given it out, to this.
    Given { port: u16, to: PortOwner },
    /// Something is on it that isn't the app's server.
    Used { port: u16, by: Stranger },
}

impl fmt::Display for PortConflict {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            PortConflict::Reserved(port) => write!(f, "Port {port} is reserved by the system: use 1024 or higher."),
            PortConflict::Given { port, to } => write!(f, "Port {port} is already given to {to}."),
            PortConflict::Used { port, by } => write!(f, "Port {port} is already used by {by}."),
        }
    }
}

/// Why this port can't be given to `owner`, from the ports the hub has already given out; `None`
/// when it can.
pub(super) fn port_taken(config: &Config, owner: &PortOwner, port: u16) -> Option<PortConflict> {
    if port < 1024 {
        return Some(PortConflict::Reserved(port));
    }
    let (to, _) = config.port_owners().into_iter().find(|(other, given)| other != owner && *given == port)?;
    Some(PortConflict::Given { port, to })
}

/// Why this app can't use the port, or `None` when it can.
pub fn port_conflict(config: &Config, id: &str, port: u16) -> Option<PortConflict> {
    conflict(config, id, port, control::occupant)
}

/// Why this app can't use the port it has. What is there may be its own server, slow to say so.
pub(super) fn own_port_conflict(config: &Config, app: &App) -> Option<PortConflict> {
    conflict(config, &app.id, app.port, control::occupant_if_slow)
}

fn conflict(config: &Config, id: &str, port: u16, look: fn(&str, u16) -> Occupant) -> Option<PortConflict> {
    if let Some(taken) = port_taken(config, &PortOwner::Server(config.server(id)), port) {
        return Some(taken);
    }
    match look(id, port) {
        Occupant::Free | Occupant::Ours(_) => None,
        Occupant::Other(by) => Some(PortConflict::Used { port, by }),
    }
}

/// A port for an app: the one it would prefer if no other app has it, else the first one from
/// 7830 that no app has, no known app uses by default and nothing is listening on.
pub fn free_port(config: &Config, preferred: Option<u16>) -> u16 {
    let given = config.port_owners();
    let taken = |port: u16| given.iter().any(|(_, given)| *given == port);
    if let Some(port) = preferred.filter(|p| !taken(*p) && !control::port_in_use(*p)) {
        return port;
    }
    let reserved = profiles::reserved_ports();
    (profiles::FIRST_FREE_PORT..u16::MAX).find(|p| !taken(*p) && !reserved.contains(p) && !control::port_in_use(*p)).unwrap_or(profiles::FIRST_FREE_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_ports_are_given_out_once() {
        let config: Config =
            toml::from_str("[apps.figcraft]\nport = 7805\n\n[apps.figcraft.live]\nport = 7905\ncontrol = 7705\n\n[apps.wordcraft]\nport = 7806\n").unwrap();
        assert_eq!(preferred_live_ports(7806), (Some(7906), Some(7706)));
        assert_eq!(preferred_live_ports(1100), (Some(1200), None));
        let server = |name: &str| PortOwner::Server(config.server(name));
        let desktop = |app: &str| PortOwner::Desktop(app.to_string());
        let why = |owner: &PortOwner, port: u16| port_taken(&config, owner, port).map(|conflict| conflict.to_string());
        assert_eq!(why(&server("wordcraft-live"), 7905).as_deref(), Some("Port 7905 is already given to figcraft-live."));
        assert_eq!(why(&desktop("wordcraft"), 7705).as_deref(), Some("Port 7705 is already given to the desktop app of figcraft-live (its control port)."));
        assert_eq!(why(&server("wordcraft"), 80).as_deref(), Some("Port 80 is reserved by the system: use 1024 or higher."));
        // Its own ports are its own.
        assert_eq!(port_taken(&config, &server("figcraft-live"), 7905), None);
        assert_eq!(port_taken(&config, &desktop("figcraft"), 7705), None);
        assert_eq!(port_taken(&config, &server("wordcraft-live"), 7906), None);
        // A new app doesn't get them either.
        assert_eq!(free_port(&config, Some(7905)), free_port(&config, None));
        // Nor one another program listens on.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = listener.local_addr().unwrap().port();
        assert_ne!(free_port(&config, Some(busy)), busy);
    }

    /// The panel offers another port by what is wrong, and shows this.
    #[test]
    fn a_port_something_uses_says_what_uses_it() {
        let used = |by: Stranger| PortConflict::Used { port: 7802, by }.to_string();
        assert_eq!(used(Stranger::App("wordcraft".into())), "Port 7802 is already used by the hub server of wordcraft.");
        assert_eq!(used(Stranger::Program), "Port 7802 is already used by another program.");
    }
}
