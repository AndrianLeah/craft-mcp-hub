//! What `crafthub serve` runs: the server of an app, or of its live server, set up from the app as
//! the hub knows it.

use super::*;
use crate::logger::Logger;
use crate::server::{self, LiveSpec, Note, ServerSpec};
use crate::token;
use std::sync::Arc;

/// How long the desktop app may take to open its control port, or its window to agents.
const APP_OPENS_WITHIN: Duration = Duration::from_secs(60);

/// Runs the server until it ends. Returns the program's exit code: what went wrong is in its log.
pub fn serve(id: &str) -> i32 {
    let log = Logger::new(id);
    if let Err(why) = token::load() {
        log.write(&why);
        eprintln!("crafthub {id}: {why}");
        return 2;
    }
    // The tool is the app's, for its live server too. One the hub fetched that has gone missing is
    // fetched again before anything starts; one that is only out of date is updated by the server
    // in the background (`ServerSpec::update`).
    let base = live_base(id).unwrap_or_else(|| id.to_string());
    if Hub::load().app(&base).is_some_and(|app| !app.installed() && app.fetchable) {
        match update_tool(&base) {
            Ok(_) => log.write("Fetched the engine's program"),
            Err(why) => log.write(&format!("Could not fetch the engine's program: {why}")),
        }
    }
    let app = Hub::load().app(id).ok_or_else(|| format!("`{id}` is not an app the hub knows"));
    match app.and_then(|app| app.server_spec()) {
        Ok(spec) => server::run(spec),
        Err(why) => {
            log.write(&why);
            2
        }
    }
}

impl App {
    /// What its server is started with.
    fn server_spec(&self) -> Result<ServerSpec, String> {
        let engine = self.engine_command().ok_or_else(|| format!("{} is not installed: its command-line tool was not found", self.name))?;
        let live = self.live.as_ref().map(|live| LiveSpec {
            base: live.base.clone(),
            name: live.base_name.clone(),
            control: live.control,
            open: self.desktop_command().unwrap_or_default(),
            cache: live_cache_file(&live.base),
            open_timeout: APP_OPENS_WITHIN,
            window: match &live.reach {
                Reach::ControlPort(_) => None,
                Reach::AgentLink(settings) => Some(settings.clone()),
            },
        });
        // The windowless server tells sessions how to bring the work into the open app, once the
        // app's live server is set up.
        let note = self.can_go_live().then(|| {
            let (id, name) = (self.id.clone(), self.name.clone());
            Arc::new(move || live_note(&id, &name)) as Note
        });
        let base = self.base_id().to_string();
        Ok(ServerSpec {
            app: self.id.clone(),
            port: self.port,
            engine,
            roots: self.given_roots(),
            library_tools: self.profile.library && self.live.is_none(),
            recent: self.recent_files(),
            update: Some(Arc::new(move || update_tool(&base).map_err(|why| why.to_string()))),
            update_timing: Default::default(),
            idle_stop: self.idle_stop,
            quiet_stop: self.quiet_stop,
            live,
            env: self.control_env(),
            note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::app::tests::{app_with, figcraft_live};

    #[test]
    fn a_windowless_server_runs_the_tool_with_the_apps_folders() {
        let mut figcraft = app_with("figcraft", Some(vec!["/design".into()]));
        figcraft.idle_stop = Some(Duration::from_secs(600));
        figcraft.quiet_stop = Some(Duration::from_secs(1800));
        let spec = figcraft.server_spec().unwrap();
        assert_eq!((spec.app.as_str(), spec.port), ("figcraft", figcraft.port));
        assert_eq!(spec.engine, figcraft.engine_command().unwrap());
        assert_eq!(spec.roots, ["/design"]);
        assert_eq!((spec.idle_stop, spec.quiet_stop), (Some(Duration::from_secs(600)), Some(Duration::from_secs(1800))));
        assert!(spec.live.is_none() && spec.env.is_empty() && spec.update.is_some());
        assert!(!spec.library_tools);
        assert!(spec.note.is_some(), "its sessions hear of its live server, once there is one");

        figcraft.cli = None;
        assert_eq!(figcraft.server_spec().err().as_deref(), Some("figcraft is not installed: its command-line tool was not found"));
    }

    #[test]
    fn an_app_with_libraries_gets_their_tools_on_its_windowless_server_only() {
        let mut lightcraft = app_with("lightcraft", None);
        let spec = lightcraft.server_spec().unwrap();
        assert!(spec.library_tools);
        assert!(!spec.recent.is_empty(), "where its recent libraries are listed");
        // In its window, the person opens the library.
        lightcraft.live = figcraft_live(None).live;
        assert!(!lightcraft.server_spec().unwrap().library_tools);
    }

    #[test]
    fn a_live_server_opens_the_app_with_its_control_port_or_plainly() {
        let mut app = figcraft_live(Some(vec!["/design".into()]));
        let spec = app.server_spec().unwrap();
        assert_eq!(spec.app, "figcraft-live");
        assert_eq!(spec.engine, app.engine_command().unwrap());
        let live = spec.live.unwrap();
        assert_eq!((live.base.as_str(), live.name.as_str(), live.control), ("figcraft", "FigCraft", 7705));
        assert_eq!(live.open, app.desktop_command().unwrap());
        assert_eq!(live.cache, live_cache_file("figcraft"));
        assert_eq!((live.window, live.open_timeout), (None, Duration::from_secs(60)));
        assert!(spec.note.is_none(), "it is the live server");

        // With the agent link the tool finds the window itself, and the app is opened plainly.
        let folders = vec![PathBuf::from("/settings/FigCraft")];
        app.live.as_mut().unwrap().reach = Reach::AgentLink(folders.clone());
        let live = app.server_spec().unwrap().live.unwrap();
        assert_eq!(live.window, Some(folders));
        assert_eq!(live.open, ["/apps/figcraft"]);

        // No desktop app: the person opens it.
        app.live.as_mut().unwrap().desktop = None;
        assert!(app.server_spec().unwrap().live.unwrap().open.is_empty());
    }
}
