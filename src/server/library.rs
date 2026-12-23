//! Engines that work on a photo library: the library_* tools, and switching the library, which
//! means restarting the engine on it.

use super::*;

/// Why a library can't be opened in this workspace: another one has it.
pub(super) fn library_held(path: &str, holder: &str) -> String {
    let there = if holder == SHARED { "workspace_leave".to_string() } else { format!("workspace_open {{\"name\": \"{holder}\"}}") };
    let place = if holder == SHARED { "the shared engine".to_string() } else { format!("workspace `{holder}`") };
    format!("`{path}` is open in {place}: a library can be open in one engine at a time. Work on it there ({there}), or close it there first (library_close).")
}

pub(super) fn is_library(dir: &Path) -> bool {
    dir.join("catalog.snap").is_file()
        || std::fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|e| e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lccat"))))
}

/// Library paths anywhere in an app's settings: `libraryPath`, `recentLibraries`, and the `paths`
/// of a recent-catalogs list.
pub(super) fn collect_library_paths(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if matches!(key.as_str(), "libraryPath" | "recentLibraries" | "paths") {
                    match value {
                        Value::String(path) => out.push(path.clone()),
                        Value::Array(paths) => out.extend(paths.iter().filter_map(|p| p.as_str().map(str::to_owned))),
                        _ => {}
                    }
                } else {
                    collect_library_paths(value, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_library_paths(item, out)),
        _ => {}
    }
}

impl Workspace {
    /// Restarts the engine on another library (`None`: no library), for a session or, with none, for
    /// the desktop app. On failure the previous one is reopened and the reason returned. The other
    /// sessions that worked in the engine are told so.
    pub(super) fn switch_library(&self, library: Option<String>, by: Option<&Client>) -> Result<(), String> {
        let _one_at_a_time = lock(&self.switch_gate);
        let restarted = |on: Option<&str>, why: &str| {
            let on = on.map_or("without a library".to_string(), |path| format!("on the library {path}"));
            self.gone(&format!("was started again {on}, {why}"))
        };
        let gone = match (&library, by) {
            (Some(path), _) => restarted(Some(path), "which another session opened"),
            (None, Some(_)) => restarted(None, "as another session closed it"),
            (None, None) => restarted(None, "as it was closed for the desktop app"),
        };
        if let Some(by) = by {
            self.let_go(by);
        }
        {
            // An engine stopped for being idle has nothing open: closing its library needs no start,
            // it just starts with none next time.
            let mut engine = lock(&self.engine);
            if library.is_none() && engine.state == EngineState::Idle {
                engine.library = None;
                engine.gone = gone;
                drop(engine);
                self.log("Library closed: the engine, stopped while idle, starts with none next time");
                return Ok(());
            }
        }
        let previous = std::mem::replace(&mut lock(&self.engine).library, library.clone());
        let asked = library.as_deref().unwrap_or("an empty session").to_string();
        self.log(&format!("Opening library: {}", library.as_deref().unwrap_or("(none, temporary session)")));
        match self.restart_engine(gone) {
            Ok(()) => Ok(()),
            Err(why) => {
                self.log(&format!("Library not opened: {why}"));
                let gone = restarted(previous.as_deref(), &format!("as {asked} could not be opened"));
                let had_one = previous.is_some();
                lock(&self.engine).library = previous;
                match self.restart_engine(gone) {
                    // Nor could that one, any more. An engine with none is better than no engine.
                    Err(why) if had_one => {
                        self.go_without_library(&why);
                        let gone = lock(&self.engine).gone.clone();
                        let _ = self.restart_engine(gone);
                    }
                    _ => {}
                }
                Err(why)
            }
        }
    }

    /// The libraries the app's settings list as recent, the open one first.
    pub(super) fn known_libraries(&self) -> Vec<String> {
        let mut libraries: Vec<String> = Vec::new();
        let mut add = |path: &str| {
            let path = if path.to_ascii_lowercase().ends_with(".lccat") || path.ends_with("catalog.snap") {
                Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
            } else {
                path.to_string()
            };
            let path = trim_path(&path).to_string();
            if !path.is_empty() && !libraries.iter().any(|known| same_path(known, &path)) {
                libraries.push(path);
            }
        };
        if let Some(open) = &lock(&self.engine).library {
            add(open);
        }
        for file in &self.common.spec.recent {
            let settings = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok());
            let mut paths = Vec::new();
            if let Some(settings) = settings {
                collect_library_paths(&settings, &mut paths);
            }
            for path in paths {
                add(&path);
            }
        }
        libraries
    }

    /// `library_list`.
    pub(super) fn call_library_list(&self) -> Result<String, String> {
        let open = lock(&self.engine).library.clone();
        let libraries: Vec<Value> = self
            .known_libraries()
            .iter()
            .map(|path| {
                let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                json!({ "name": name, "path": path, "available": Path::new(path).is_dir() })
            })
            .collect();
        Ok(json!({ "open": open, "libraries": libraries }).to_string())
    }

    /// `library_close`.
    pub(super) fn call_library_close(&self, client: &Client) -> Result<String, String> {
        if lock(&self.engine).library.is_none() {
            return Ok("No library was open: the engine is on an empty, temporary session.".to_string());
        }
        self.switch_library(None, Some(client))?;
        Ok("Library closed: the engine is on an empty, temporary session.".to_string())
    }
}

impl Server {
    /// `library_open`, in the session's workspace.
    pub(super) fn call_library_open(&self, client: &Client, workspace: &Workspace, arguments: &Value) -> Result<String, String> {
        // One opening at a time, so two workspaces can't both find a library free and open it.
        let _one_at_a_time = lock(&self.library_gate);
        let open = lock(&workspace.engine).library.clone();
        let path = arguments.get("path").and_then(Value::as_str).filter(|p| !p.is_empty()).ok_or("path is required")?;
        let create = arguments.get("create").and_then(Value::as_bool).unwrap_or(false);
        let mut path = PathBuf::from(path);
        if path.is_file() {
            path.pop();
        }
        let path = trim_path(&path.to_string_lossy()).to_string();
        // An engine kept to some folders keeps its libraries there too.
        let roots = &self.common.spec.roots;
        if !roots.is_empty() && !roots.iter().any(|root| inside(&path, root)) {
            return Err(format!(
                "{path} is outside the folders this app may use ({}). Choose a library in one of them, or let the app use that folder in the hub's panel (Change… next to its folders).",
                roots.join(", ")
            ));
        }
        if !create && !Path::new(&path).is_dir() {
            return Err(format!("This folder does not exist: {path}"));
        }
        if !create && !is_library(Path::new(&path)) {
            return Err(format!("This folder is not a library (no catalog.snap or .lccat): {path}. Pass create: true to make a new library there."));
        }
        let ready = {
            let engine = lock(&workspace.engine);
            (engine.state == EngineState::Ready).then_some(engine.generation)
        };
        if let Some(generation) = ready.filter(|_| open.as_deref().is_some_and(|open| same_path(open, &path))) {
            workspace.stands_on(client, generation);
            return Ok(format!("Already open: {path}"));
        }
        // Two engines writing one catalog would spoil it.
        let holder = self.workspaces().into_iter().filter(|other| other.name != workspace.name).find(|other| {
            let open = lock(&other.engine).library.clone();
            open.is_some_and(|open| same_place(&open, &path))
        });
        if let Some(holder) = holder {
            return Err(library_held(&path, &holder.name));
        }
        self.wait_for_retiring(|open| same_place(open, &path))?;
        workspace.switch_library(Some(path.clone()), Some(client)).map_err(|why| format!("Could not open {path}: {why}"))?;
        // Its next call is for this library: if another session changes it first, it hears so.
        let generation = lock(&workspace.engine).generation;
        workspace.stands_on(client, generation);
        Ok(format!("Library open: {path}"))
    }

    /// Waits until no private engine that is ending has a library, as `wanted` picks it, any more.
    /// (Looked for after the open workspaces: one that ends goes from those to these.)
    pub(super) fn wait_for_retiring(&self, wanted: impl Fn(&str) -> bool) -> Result<(), String> {
        // Longer than an engine has to exit, and then takes to be ended.
        let deadline = Instant::now() + 2 * EXIT_GRACE;
        loop {
            let retiring = lock(&self.common.retiring).clone();
            let held = retiring.iter().find_map(|workspace| {
                let library = lock(&workspace.engine).library.clone();
                library.filter(|library| wanted(library)).map(|library| (library, &workspace.name))
            });
            match held {
                None => return Ok(()),
                Some((library, name)) if Instant::now() >= deadline => {
                    return Err(format!("`{library}` is still being closed by workspace `{name}`, which has ended. Try again in a moment."));
                }
                Some(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_library_paths_in_settings() {
        let settings = json!({
            "library": { "libraryPath": "F:\\Photos\\Spain", "recentLibraries": ["F:\\Photos\\Spain", "F:\\Photos\\Vienna"] },
            "paths": ["F:\\Classic\\Classic.lccat"],
            "other": { "libraryPath": "" }
        });
        let mut paths = Vec::new();
        collect_library_paths(&settings, &mut paths);
        assert!(paths.contains(&"F:\\Photos\\Vienna".to_string()));
        assert!(paths.contains(&"F:\\Classic\\Classic.lccat".to_string()));
    }
}
