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
    /// Restarts the engine on another library (`None`: no library). On failure the previous one is
    /// reopened and the reason returned.
    pub(super) fn switch_library(&self, library: Option<String>) -> Result<(), String> {
        let _one_at_a_time = lock(&self.switch_gate);
        {
            // An engine stopped for being idle has nothing open: closing its library needs no start,
            // it just starts with none next time.
            let mut engine = lock(&self.engine);
            if library.is_none() && engine.state == EngineState::Idle {
                engine.library = None;
                drop(engine);
                self.log("Library closed: the engine, stopped while idle, starts with none next time");
                return Ok(());
            }
        }
        let previous = std::mem::replace(&mut lock(&self.engine).library, library.clone());
        // (`restart_engine` sets `switching` before it ends the engine; an engine started meanwhile
        // sees it and goes, see `run_engine`.)
        self.log(&format!("Opening library: {}", library.as_deref().unwrap_or("(none, temporary session)")));
        match self.restart_engine() {
            Ok(()) => Ok(()),
            Err(why) => {
                self.log(&format!("Library not opened: {why}"));
                lock(&self.engine).library = previous;
                let _ = self.restart_engine();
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

    /// `held_elsewhere`: the workspace that has a library open, when it is another one.
    pub(super) fn call_library_tool(&self, tool: &str, arguments: &Value, held_elsewhere: &dyn Fn(&str) -> Option<String>) -> Value {
        let open = lock(&self.engine).library.clone();
        match tool {
            "library_list" => {
                let libraries: Vec<Value> = self
                    .known_libraries()
                    .iter()
                    .map(|path| {
                        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        json!({ "name": name, "path": path, "available": Path::new(path).is_dir() })
                    })
                    .collect();
                tool_result(false, &json!({ "open": open, "libraries": libraries }).to_string())
            }
            "library_close" => {
                if open.is_none() {
                    return tool_result(false, "No library was open: the engine is on an empty, temporary session.");
                }
                match self.switch_library(None) {
                    Ok(()) => tool_result(false, "Library closed: the engine is on an empty, temporary session."),
                    Err(why) => tool_result(true, &why),
                }
            }
            _ => {
                let Some(path) = arguments.get("path").and_then(Value::as_str).filter(|p| !p.is_empty()) else {
                    return tool_result(true, "path is required");
                };
                let create = arguments.get("create").and_then(Value::as_bool).unwrap_or(false);
                let mut path = PathBuf::from(path);
                if path.is_file() {
                    path.pop();
                }
                let path = trim_path(&path.to_string_lossy()).to_string();
                // An engine kept to some folders keeps its libraries there too.
                let roots = &self.common.spec.roots;
                if !roots.is_empty() && !roots.iter().any(|root| inside(&path, root)) {
                    return tool_result(
                        true,
                        &format!(
                            "{path} is outside the folders this app may use ({}). Choose a library in one of them, or let the app use that folder in the hub's panel (Change… next to its folders).",
                            roots.join(", ")
                        ),
                    );
                }
                if !create && !Path::new(&path).is_dir() {
                    return tool_result(true, &format!("This folder does not exist: {path}"));
                }
                if !create && !is_library(Path::new(&path)) {
                    return tool_result(
                        true,
                        &format!("This folder is not a library (no catalog.snap or .lccat): {path}. Pass create: true to make a new library there."),
                    );
                }
                let ready = lock(&self.engine).state == EngineState::Ready;
                if ready && open.as_deref().is_some_and(|open| same_path(open, &path)) {
                    return tool_result(false, &format!("Already open: {path}"));
                }
                // Two engines writing one catalog would spoil it.
                if let Some(holder) = held_elsewhere(&path) {
                    return tool_result(true, &library_held(&path, &holder));
                }
                match self.switch_library(Some(path.clone())) {
                    Ok(()) => tool_result(false, &format!("Library open: {path}")),
                    Err(why) => tool_result(true, &format!("Could not open {path}: {why}")),
                }
            }
        }
    }
}

impl Server {
    pub(super) fn call_library_tool(&self, workspace: &Arc<Workspace>, tool: &str, arguments: &Value) -> Value {
        // One opening at a time, so two workspaces can't both find a library free and open it.
        let _one_at_a_time = (tool == "library_open").then(|| lock(&self.library_gate));
        let held_elsewhere = |path: &str| {
            self.workspaces()
                .into_iter()
                .filter(|other| other.name != workspace.name)
                .find(|other| lock(&other.engine).library.as_deref().is_some_and(|open| same_place(open, path)))
                .map(|other| other.name.clone())
        };
        workspace.call_library_tool(tool, arguments, &held_elsewhere)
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
