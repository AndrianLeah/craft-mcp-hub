//! The apps as the hub sees them, and what can be done with them: add, turn on and off, move to
//! another port, check.

use crate::catalog::{self, Catalog, CatalogApp, UpdateError};
use crate::clients::{self, ClientError, Format, Snapshot};
use crate::config::{self, valid_id, AppConfig, Config, CustomClient, LiveConfig, PortOwner, ServerId, SettingsError, Theme, LIVE_SUFFIX};
use crate::control::{self, CheckError, CheckOk, CloseError, EngineState, NoWord, Occupant, StartError, Status, Stranger};
use crate::fetch::FetchError;
use crate::profiles::{self, LiveProfile, Profile, Start};
use crate::{agent_link, discover, fetch, files, paths, proc, timefmt, VERSION};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

mod actions;
mod all;
mod app;
mod assistants;
mod folders;
mod live;
mod outcome;
mod ports;
mod serve;
mod servers;
mod state;
mod tools;
pub use actions::*;
pub use all::*;
pub use app::*;
pub use assistants::*;
pub use folders::*;
pub use live::*;
pub use outcome::*;
pub use ports::*;
pub use serve::serve;
pub use servers::*;
pub use state::*;
pub use tools::*;

#[cfg(test)]
pub(crate) use app::tests::{app_with, figcraft_live};

/// A stable colour for an app the catalog gives none.
fn color_for(id: &str) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 6] = [[195, 139, 255], [91, 209, 230], [245, 185, 53], [61, 214, 140], [255, 107, 74], [140, 155, 255]];
    PALETTE[id.bytes().fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b as usize)) % PALETTE.len()]
}

pub struct Hub {
    pub config: Config,
    pub catalog: Catalog,
    /// Whether the apps' tools may be run, to read what their help says they can do.
    runs_tools: bool,
}

impl Hub {
    pub fn load() -> Hub {
        Hub { config: Config::load(), catalog: catalog::load(), runs_tools: true }
    }

    /// The hub as these settings and catalog make it, running none of the apps' tools: for made-up
    /// apps, in the panel's scenes and in tests.
    pub fn made_up(config: Config, catalog: Catalog) -> Hub {
        Hub { config, catalog, runs_tools: false }
    }

    fn resolve(&self, id: &str) -> Option<App> {
        let server = ServerId::parse(id);
        let live = if server.live { self.resolve_live(&server.app) } else { None };
        live.or_else(|| self.resolve_app(id))
    }

    /// An app's live server: there is one for every app whose tool can attach to its desktop app;
    /// it is configured once its ports have been given.
    fn resolve_live(&self, base: &str) -> Option<App> {
        self.live_of(self.resolve_app(base)?)
    }

    /// The live server of this app.
    fn live_of(&self, app: App) -> Option<App> {
        let base = app.id.as_str();
        let saved = self.config.apps.get(base);
        let ports = saved.and_then(|saved| saved.live);
        // A tool with the agent link drives the app's window, whatever its profile says. One that
        // can't be asked now (the app is uninstalled, its help can't be read) had the link if its
        // live server was set up and the profile has no other way: it is still there to be used or
        // taken out.
        let linked = app.agent_link() || (ports.is_some() && app.profile.live.is_none());
        let reach = match app.profile.live.clone() {
            _ if linked => Reach::AgentLink(agent_link::settings_dirs(&app.name, base)),
            Some(attach) => Reach::ControlPort(attach),
            None => return None,
        };
        let (port, control) = preferred_live_ports(app.port);
        let given = saved.and_then(|saved| saved.desktop.clone()).filter(|program| Path::new(program).is_file()).map(|program| vec![program]);
        let desktop = given.or_else(|| app.cli.as_deref().and_then(|cli| discover::find_desktop(self.listed(base), cli)));
        Some(App {
            id: live_id(base),
            name: format!("{} Live", app.name),
            tagline: format!("Drives the {} window open on your screen", app.name),
            port: ports.map_or(port.unwrap_or(0), |ports| ports.port),
            configured: ports.is_some(),
            live: Some(Live {
                base: base.to_string(),
                base_name: app.name.clone(),
                control: ports.map_or(control.unwrap_or(0), |ports| ports.control),
                desktop,
                reach,
            }),
            ..app
        })
    }

    /// The app of the catalog that this id is here. A former id is one only for the app that was
    /// added under it: it is free otherwise, also for a build of the person's own.
    pub(crate) fn listed(&self, id: &str) -> Option<&CatalogApp> {
        let added_under_it = || self.config.apps.get(id).is_some_and(|saved| !saved.custom);
        self.catalog.get(id).filter(|app| app.id == id || added_under_it())
    }

    /// The ids the settings have this app of the catalog under: its own, or the one it had when it
    /// was added, if ArtCraft has renamed it since. That one stays its id here: the AI clients and
    /// the chats under way start it by it.
    fn saved_ids<'a>(&'a self, listed: &'a CatalogApp) -> impl Iterator<Item = &'a str> {
        let its_own = |id: &&str| self.config.apps.contains_key(*id) && self.listed(id).is_some_and(|app| app.id == listed.id);
        std::iter::once(&listed.id).chain(&listed.former_ids).map(String::as_str).filter(its_own)
    }

    /// The hub's own profile for this app, which it keeps when ArtCraft renames it: the profile may
    /// have any of the app's names.
    fn builtin(&self, id: &str) -> Option<&'static Profile> {
        let names = self.listed(id).into_iter().flat_map(|app| std::iter::once(&app.id).chain(&app.former_ids));
        std::iter::once(id).chain(names.map(String::as_str)).find_map(profiles::builtin)
    }

    /// The id this app has here, or would be added under: `id`, unless ArtCraft has given it that
    /// one since it was added.
    fn own_id<'a>(&'a self, id: &'a str) -> &'a str {
        self.listed(id).filter(|app| app.id == id).and_then(|app| self.saved_ids(app).next()).unwrap_or(id)
    }

    fn resolve_app(&self, id: &str) -> Option<App> {
        let id = self.own_id(id);
        let listed = self.listed(id);
        let saved = self.config.apps.get(id);
        if listed.is_none() && saved.is_none() {
            return None;
        }
        let builtin = self.builtin(id);
        let mut profile = builtin.cloned().unwrap_or_default();
        if let Some(saved) = saved {
            profile.settings = saved.settings.clone().unwrap_or(profile.settings);
            if started_as_saved(builtin, saved.custom) {
                saved.start.clone().apply(&mut profile);
            }
        }
        let given = saved.map(|s| &s.cli).filter(|cli| !cli.is_empty());
        let cli = match given {
            // A catalog app's tool given by hand that has since moved: found again where it is now.
            Some(cli) if !cli_exists(cli) && !saved.is_some_and(|s| s.custom) => listed.and_then(|listed| discover::find_cli(listed, &self.config.app_folders)),
            Some(cli) => cli_exists(cli).then(|| cli.clone()),
            None => listed.and_then(|listed| discover::find_cli(listed, &self.config.app_folders)),
        };
        let custom = listed.is_none() || saved.is_some_and(|s| s.custom);
        let fetchable = cli.is_none() && given.is_none() && listed.is_some_and(discover::cli_fetchable);
        Some(App {
            id: id.to_string(),
            name: saved.and_then(|s| s.name.clone()).or_else(|| listed.map(|l| l.name.clone())).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string()),
            tagline: listed.map(|l| l.tagline.clone()).unwrap_or_default(),
            origin: match listed {
                _ if custom => Origin::Custom,
                Some(CatalogApp { kind, .. }) if kind == "community" => Origin::Community,
                _ => Origin::Official,
            },
            color: listed.and_then(|l| l.color).unwrap_or_else(|| color_for(id)),
            cli,
            fetchable,
            port: saved.map(|s| s.port).or(profile.port).unwrap_or(0),
            profile,
            agent_link: if self.runs_tools { OnceLock::new() } else { OnceLock::from(false) },
            configured: saved.is_some(),
            idle_stop: self.config.idle_stop(id),
            quiet_stop: self.config.quiet_stop(id),
            // `root` is how one folder was saved before an engine could have several.
            roots: saved.and_then(|s| s.roots.clone().or_else(|| s.root.clone().map(|root| vec![root]))),
            save_root: saved.and_then(|s| s.save_root.clone()),
            live: None,
        })
    }

    pub fn app(&self, id: &str) -> Option<App> {
        self.resolve(id)
    }

    /// Every app: the catalog's in its order, then the custom ones. An app's live server follows
    /// it once it has been set up.
    pub fn apps(&self) -> Vec<App> {
        let listed = self.catalog.apps.iter().flat_map(|app| {
            let saved: Vec<&str> = self.saved_ids(app).collect();
            if saved.is_empty() {
                vec![app.id.as_str()]
            } else {
                saved
            }
        });
        let custom = self.config.apps.keys().map(String::as_str).filter(|id| self.listed(id).is_none());
        listed
            .chain(custom)
            .filter_map(|id| self.resolve_app(id))
            .flat_map(|app| {
                let set_up = self.config.apps.get(&app.id).is_some_and(|saved| saved.live.is_some());
                let live = if set_up { self.live_of(app.clone()) } else { None };
                std::iter::once(app).chain(live)
            })
            .collect()
    }
}

/// Whether an app (a `custom` one or not) is started as its settings say, rather than by the hub's
/// own profile. How to start it was saved when it was worked out from its tool's help: once the hub
/// has a verified profile for the app, that one knows it better.
fn started_as_saved(builtin: Option<&Profile>, custom: bool) -> bool {
    custom || builtin.is_none_or(|builtin| builtin.probe)
}

#[cfg(test)]
mod tests {
    use super::app::tests::app_with;
    use super::*;

    /// The panel draws an app it hasn't asked yet without running its tool.
    #[test]
    fn an_app_not_asked_yet_doesnt_say_whether_it_can_go_live() {
        let mut gridcraft = app_with("gridcraft", None);
        gridcraft.agent_link = OnceLock::new();
        assert_eq!(gridcraft.known_to_go_live(), None);
        gridcraft.agent_link = OnceLock::from(true);
        assert_eq!((gridcraft.known_to_go_live(), gridcraft.can_go_live()), (Some(true), true));
        // What the profile says needs no asking, nor does an app that isn't installed.
        let mut figcraft = app_with("figcraft", None);
        figcraft.agent_link = OnceLock::new();
        assert_eq!(figcraft.known_to_go_live(), Some(true));
        gridcraft.cli = None;
        assert_eq!(gridcraft.known_to_go_live(), Some(false));
    }

    /// ArtCraft renames an app that was added under its old name: it keeps its port, its folders and
    /// its live server, and there is one of it, under the id the AI clients have.
    #[test]
    fn an_app_renamed_since_it_was_added_is_the_same_app() {
        let settings = "[apps.photocraft]\nport = 7123\nroots = [\"D:/Art\"]\n[apps.photocraft.live]\nport = 7223\ncontrol = 7023\n";
        let imagecraft = CatalogApp { id: "imagecraft".into(), name: "ImageCraft".into(), former_ids: vec!["photocraft".into()], ..Default::default() };
        let other = CatalogApp { id: "wordcraft".into(), name: "WordCraft".into(), former_ids: vec!["penncraft".into()], ..Default::default() };
        let catalog = || Catalog { apps: vec![imagecraft.clone(), other.clone()], source: String::new(), signed: false, skipped: Vec::new() };
        let hub = Hub::made_up(toml::from_str(settings).unwrap(), catalog());
        let ids: Vec<String> = hub.apps().into_iter().map(|app| app.id).collect();
        assert_eq!(ids, ["photocraft", "photocraft-live", "wordcraft"]);
        for id in ["photocraft", "imagecraft"] {
            let app = hub.app(id).unwrap();
            assert_eq!((app.id.as_str(), app.name.as_str(), app.port, app.configured), ("photocraft", "ImageCraft", 7123, true), "{id}");
            assert_eq!((app.origin, app.roots.as_deref()), (Origin::Official, Some(&["D:/Art".to_string()][..])));
            assert_eq!(&app.profile, profiles::builtin("photocraft").unwrap());
        }
        assert!(hub.app("penncraft").is_none(), "nothing was added under it");

        // A build of the person's own under a former id is an app beside the renamed one.
        let own = Hub::made_up(toml::from_str("[apps.photocraft]\nport = 7123\ncustom = true\ncli = [\"my-build\"]\n").unwrap(), catalog());
        let apps: Vec<(String, Origin, bool)> = own.apps().into_iter().map(|app| (app.id, app.origin, app.configured)).collect();
        let expected = [("imagecraft", Origin::Official, false), ("wordcraft", Origin::Official, false), ("photocraft", Origin::Custom, true)];
        assert_eq!(apps, expected.map(|(id, origin, added)| (id.to_string(), origin, added)));
        assert_eq!(own.app("imagecraft").unwrap().id, "imagecraft");

        // Added anew under the new name too, both are there to be used or taken out.
        let both = Hub::made_up(toml::from_str(&format!("{settings}[apps.imagecraft]\nport = 7124\n")).unwrap(), catalog());
        assert_eq!((both.app("photocraft").unwrap().port, both.app("imagecraft").unwrap().port), (7123, 7124));
        assert_eq!(both.apps().iter().filter(|app| app.name == "ImageCraft").count(), 2);
        // Never added: it is started as it was under its old name.
        let fresh = Hub::made_up(Config::default(), catalog());
        let app = fresh.app("imagecraft").unwrap();
        assert_eq!((app.id.as_str(), app.configured), ("imagecraft", false));
        assert_eq!(&app.profile, profiles::builtin("photocraft").unwrap());
        // So it is added as it is shown: on its usual port, by the hub's profile, not its help.
        let tool = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let given = AddOptions { cli: Some(tool), ..Default::default() };
        let added = prepare(&fresh, "imagecraft", &given).unwrap();
        assert_eq!((added.usual_port, added.custom, added.start), (Some(app.port), false, None));
        let refused = prepare(&fresh, "imagecraft", &AddOptions { like: Some("vectorcraft".into()), ..given.clone() }).err().unwrap();
        assert_eq!(refused, Problem::OwnProfile { id: "imagecraft".to_string() }.into());
        // And another is started like it, by either name.
        for like in ["imagecraft", "photocraft"] {
            let added = prepare(&fresh, "my-imagecraft", &AddOptions { like: Some(like.into()), ..given.clone() }).unwrap();
            assert_eq!(added.start, Some(Start::of(&app.profile)), "{like}");
        }
    }

    #[test]
    fn a_verified_profile_wins_over_what_was_worked_out_from_the_help() {
        // TextureCraft was added before its profile was verified: how to start it came from its help.
        let config = toml::from_str(
            "[apps.texturecraft]
port = 7817
args = [\"mcp\", \"--old\"]
root_flags = []
root_required = false
             attach = { args = [\"mcp\", \"--old\", \"{port}\"] }
",
        )
        .unwrap();
        let empty = || Catalog { apps: Vec::new(), source: String::new(), signed: false, skipped: Vec::new() };
        let hub = Hub::made_up(config, empty());
        let texturecraft = hub.resolve_app("texturecraft").unwrap();
        assert_eq!(&texturecraft.profile, profiles::builtin("texturecraft").unwrap());
        // A custom app keeps what was saved.
        let mut config: Config = toml::from_str(
            "[apps.texturecraft]
port = 7817
args = [\"mcp\", \"--old\"]
custom = true
",
        )
        .unwrap();
        config.apps.get_mut("texturecraft").unwrap().cli = vec!["texturecraft-cli".into()];
        let hub = Hub::made_up(config, empty());
        assert_eq!(hub.resolve_app("texturecraft").unwrap().profile.args, ["mcp", "--old"]);
    }
}
