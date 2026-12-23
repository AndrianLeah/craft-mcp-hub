//! The AI clients the hub registers the apps with: which ones, and those described by hand.

use super::*;

/// What to tell someone who turns an app on while no AI client is enabled.
pub fn no_client_hint() -> String {
    let found: Vec<&str> = clients::all().iter().filter(|client| client.detected()).map(|client| client.id).collect();
    let found = if found.is_empty() {
        "none of the clients the hub knows was found on this computer".to_string()
    } else {
        format!("found on this computer: {}", found.join(", "))
    };
    format!("No AI client is enabled, so there is nowhere to register the app. Enable one with `crafthub clients on <client>` ({found}).")
}

/// The ids of the apps registered with some client, enabled or not.
fn registered_apps() -> Vec<String> {
    Hub::load().apps().into_iter().map(|app| app.id).filter(|id| clients::registered_anywhere(id)).collect()
}

fn as_strs(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

/// Starts registering apps with a client, beginning with the ones that are on. Returns their ids.
pub fn enable_client(id: &str) -> Result<Vec<String>, ActionError> {
    config::ensure_writable()?;
    let client = clients::get(id).ok_or_else(|| Problem::UnknownClient(id.to_string()))?;
    let on = registered_apps();
    config::update(|config| {
        let mut ids: Vec<String> = clients::enabled(config).iter().map(|c| c.id.to_string()).collect();
        if !ids.iter().any(|enabled| enabled == id) {
            ids.push(id.to_string());
        }
        config.clients = Some(ids);
        Ok(())
    })?;
    client.register(&as_strs(&on)).map_err(|why| ActionError::from(why).after(Done::ClientOn))?;
    Ok(on)
}

/// Stops registering apps with a client and takes ours out of it. Servers of apps that are then
/// registered nowhere are stopped.
pub fn disable_client(id: &str) -> Result<(), ActionError> {
    config::ensure_writable()?;
    let client = clients::get(id).ok_or_else(|| Problem::UnknownClient(id.to_string()))?;
    let hub = Hub::load();
    let apps = hub.apps();
    let removed = client.unregister(&apps.iter().map(|app| app.id.as_str()).collect::<Vec<_>>());
    config::update(|config| {
        config.clients = Some(clients::enabled(config).iter().map(|c| c.id.to_string()).filter(|enabled| enabled != id).collect());
        Ok(())
    })?;
    for app in apps.iter().filter(|app| app.port != 0 && !clients::registered_anywhere(&app.id)) {
        control::shutdown(&app.id, app.port);
    }
    removed.map_err(|why| ActionError::from(why).after(Done::ClientOff))
}

/// How an AI client the hub doesn't know keeps its MCP servers.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub name: Option<String>,
    /// The client's settings file, as a full path (`~/` is the home folder).
    pub file: String,
    pub format: Format,
    /// The object or table holding the servers.
    pub key: Option<String>,
    pub typed: bool,
    pub restart: bool,
}

/// Describes an AI client to the hub, so it can register apps with it like the built-in ones. A new
/// one is not enabled yet: `None`. One described before may be: the hub's servers go from where they
/// were to where it says now, and the ids of the apps registered there are returned.
pub fn add_client(id: &str, options: ClientOptions) -> Result<Option<Vec<String>>, ActionError> {
    config::ensure_writable()?;
    if !valid_id(id) {
        return Err(format!("`{id}` can't be a client id: use lowercase letters, digits and dashes.").into());
    }
    if clients::is_built_in(id) {
        return Err(format!("The hub already knows `{id}`: enable it with `crafthub clients on {id}`.").into());
    }
    let format = options.format;
    let file = paths::from_home(&options.file);
    if !file.is_absolute() {
        return Err(format!("Give the settings file as a full path, not `{}`.", options.file).into());
    }
    if !file.parent().is_some_and(Path::is_dir) {
        return Err(format!("The folder of {} does not exist. Check where the client really keeps its MCP settings.", file.display()).into());
    }
    let described = CustomClient {
        name: options.name.unwrap_or_default(),
        file: file.to_string_lossy().into_owned(),
        format: format.to_string(),
        key: options.key.unwrap_or_default(),
        typed: options.typed,
        restart: options.restart,
    };
    let in_part = |why: String| ActionError::from(why).after(Done::Changed);
    let before = clients::get(id);
    let on = registered_apps();
    let (moved, enabled) = config::update_or::<_, ActionError>(|config| {
        let place = |client: &CustomClient| (client.file.clone(), client.format.clone(), client.key.clone(), client.typed);
        let moved = config.custom_clients.get(id).is_some_and(|old| place(old) != place(&described));
        config.custom_clients.insert(id.to_string(), described);
        // It must be a file the hub can read, or registering the first app would fail later.
        let readable = clients::all_in(config).into_iter().find(|client| client.id == id).is_some_and(|client| client.registered().is_some());
        if !readable {
            return Err(format!(
                "{} could not be read as {format}, so the hub can't edit it. Add the servers by hand instead: `crafthub snippet` prints them.",
                file.display()
            )
            .into());
        }
        Ok((moved, clients::enabled(config).iter().any(|client| client.id == id)))
    })?;
    // Taken out through the old description: only it says where they are.
    let left =
        before.filter(|_| moved).and_then(|before| before.unregister(&as_strs(&Hub::load().apps().into_iter().map(|app| app.id).collect::<Vec<_>>())).err());
    if enabled {
        let client = clients::get(id).ok_or_else(|| Problem::UnknownClient(id.to_string()))?;
        client.register(&as_strs(&on)).map_err(in_part)?;
    }
    match left {
        Some(why) => Err(in_part(format!("{id} is described anew, but the hub's servers may still be where they were:\n{why}"))),
        None => Ok(enabled.then_some(on)),
    }
}

/// Forgets a client that was described to the hub, taking the hub's servers out of it first.
pub fn remove_client(id: &str) -> Result<(), ActionError> {
    config::ensure_writable()?;
    if clients::is_built_in(id) {
        return Err(format!("`{id}` is built in and can't be removed: `crafthub clients off {id}` disables it.").into());
    }
    if !Config::load().custom_clients.contains_key(id) {
        return Err(Problem::UnknownClient(id.to_string()).into());
    }
    // A client whose file can't be read is forgotten all the same: it is said afterwards.
    let left = disable_client(id);
    config::update(|config| {
        config.custom_clients.remove(id);
        Ok(())
    })?;
    left.map_err(|why| ActionError::from(format!("{id} is forgotten, but the hub's servers could not be taken out of it:\n{why}")).after(Done::ClientOff))
}

pub(super) fn unknown_client(id: &str) -> String {
    let known: Vec<&str> = clients::all().iter().map(|client| client.id).collect();
    format!(
        "`{id}` is not an AI client the hub knows. It knows: {}. Another one is described with `crafthub clients add` (see `crafthub guide`).",
        known.join(", ")
    )
}
