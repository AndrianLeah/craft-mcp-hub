//! The AI clients the hub registers the apps with: which ones, and those described by hand.

use super::*;
use std::fmt;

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
    client.register(&as_strs(&on)).map_err(|why| ActionError::from(Problem::Client(why)).after(Done::ClientOn))?;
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
    let may_run: Vec<Problem> = left_out(&apps, clients::registered_anywhere).filter_map(|app| stop_server(app).err()).collect();
    let stopped = may_run.is_empty();
    outcome(Some(Done::ClientOff { stopped }), removed.err().map(Problem::Client).into_iter().chain(may_run).collect())
}

/// The apps that have been added and that no client has any more.
fn left_out<'a>(apps: &'a [App], registered: impl Fn(&str) -> bool + 'a) -> impl Iterator<Item = &'a App> {
    apps.iter().filter(move |app| app.configured && !registered(&app.id))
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

/// Why a client can't be described to the hub like this, or be forgotten. As text it is what the
/// command line prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescriptionError {
    BadId(String),
    /// The hub knows this client by itself: it is only turned on.
    AlreadyKnown(String),
    /// The hub knows this client by itself: it is only turned off.
    BuiltIn(String),
    /// The settings file was given like this, which depends on the folder one is in.
    NotFullPath(String),
    NoFolder(PathBuf),
    /// The settings file isn't the plain JSON it was said to be, but JSON with comments.
    HasComments(PathBuf),
    /// The settings file isn't in the format it was said to be in.
    OtherFormat {
        file: PathBuf,
        format: Format,
    },
}

impl fmt::Display for DescriptionError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            DescriptionError::BadId(id) => write!(f, "`{id}` can't be a client id: use lowercase letters, digits and dashes."),
            DescriptionError::AlreadyKnown(id) => write!(f, "The hub already knows `{id}`: enable it with `crafthub clients on {id}`."),
            DescriptionError::BuiltIn(id) => write!(f, "`{id}` is built in and can't be removed: `crafthub clients off {id}` disables it."),
            DescriptionError::NotFullPath(file) => write!(f, "Give the settings file as a full path, not `{file}`."),
            DescriptionError::NoFolder(file) => {
                write!(f, "The folder of {} does not exist. Check where the client really keeps its MCP settings.", file.display())
            }
            DescriptionError::HasComments(file) => {
                write!(f, "{} could not be read as json, but as JSON with comments it can: add `--format jsonc`, which keeps them.", file.display())
            }
            DescriptionError::OtherFormat { file, format } => write!(
                f,
                "{} could not be read as {format}, so the hub can't edit it. Add the servers by hand instead: `crafthub snippet` prints them.",
                file.display()
            ),
        }
    }
}

impl From<DescriptionError> for ActionError {
    fn from(why: DescriptionError) -> ActionError {
        Problem::Description(why).into()
    }
}

/// Describes an AI client to the hub, so it can register apps with it like the built-in ones. A new
/// one is not enabled yet: `None`. One described before may be: the hub's servers go from where they
/// were to where it says now, and the ids of the apps registered there are returned.
pub fn add_client(id: &str, options: ClientOptions) -> Result<Option<Vec<String>>, ActionError> {
    config::ensure_writable()?;
    if !valid_id(id) {
        return Err(DescriptionError::BadId(id.to_string()).into());
    }
    if clients::is_built_in(id) {
        return Err(DescriptionError::AlreadyKnown(id.to_string()).into());
    }
    let format = options.format;
    let file = paths::from_home(&options.file);
    if !file.is_absolute() {
        return Err(DescriptionError::NotFullPath(options.file).into());
    }
    if !file.parent().is_some_and(Path::is_dir) {
        return Err(DescriptionError::NoFolder(file).into());
    }
    let described = CustomClient {
        name: options.name.unwrap_or_default(),
        file: file.to_string_lossy().into_owned(),
        format: format.to_string(),
        key: options.key.unwrap_or_default(),
        typed: options.typed,
        restart: options.restart,
    };
    let before = clients::get(id);
    // Only its format was wrong, and is put right: the hub's servers are where they should be.
    let unknown_format = before.is_some_and(|client| client.problem().is_some());
    let on = registered_apps();
    let (moved, enabled) = config::update_or::<_, ActionError>(|config| {
        let place = |client: &CustomClient| {
            let format = if unknown_format { String::new() } else { client.format.clone() };
            (client.file.clone(), format, client.key.clone(), client.typed)
        };
        let moved = config.custom_clients.get(id).is_some_and(|old| place(old) != place(&described));
        // It must be a file the hub can read, or registering the first app would fail later.
        let mut can_read = |described: &CustomClient| {
            config.custom_clients.insert(id.to_string(), described.clone());
            clients::all_in(config).into_iter().find(|client| client.id == id).is_some_and(|client| client.registered().is_some())
        };
        if !can_read(&described) {
            let with_comments = CustomClient { format: Format::Jsonc.to_string(), ..described.clone() };
            let has_comments = format == Format::Json && can_read(&with_comments);
            let file = file.clone();
            return Err(if has_comments { DescriptionError::HasComments(file) } else { DescriptionError::OtherFormat { file, format } }.into());
        }
        Ok((moved, clients::enabled(config).iter().any(|client| client.id == id)))
    })?;
    let mut problems = Vec::new();
    if let Some(before) = before.filter(|_| moved) {
        // Taken out through the old description: only it says where they are.
        let all: Vec<String> = Hub::load().apps().into_iter().map(|app| app.id).collect();
        problems.extend(before.unregister(&as_strs(&all)).err().map(Problem::OldPlace));
    }
    if enabled {
        let client = clients::get(id).ok_or_else(|| Problem::UnknownClient(id.to_string()))?;
        problems.extend(client.register(&as_strs(&on)).err().map(Problem::Client));
    }
    outcome(Some(Done::DescribedAnew { id: id.to_string() }), problems)?;
    Ok(enabled.then_some(on))
}

/// Forgets a client that was described to the hub, taking the hub's servers out of it first.
pub fn remove_client(id: &str) -> Result<(), ActionError> {
    config::ensure_writable()?;
    if clients::is_built_in(id) {
        return Err(DescriptionError::BuiltIn(id.to_string()).into());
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
    left.map_err(|error| error.after(Done::Forgotten { id: id.to_string() }))
}

pub(super) fn unknown_client(id: &str) -> String {
    let known: Vec<&str> = clients::all().iter().map(|client| client.id).collect();
    format!(
        "`{id}` is not an AI client the hub knows. It knows: {}. Another one is described with `crafthub clients add` (see `crafthub guide`).",
        known.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is on the usual port of an app that was never added is no server of the hub's: when it says
    /// nothing, it would be waited for, and said to be a server that may still run.
    #[test]
    fn turning_a_client_off_stops_the_servers_of_apps_that_were_added_only() {
        let never_added = App { configured: false, ..super::app::tests::app_with("wordcraft", None) };
        let apps = [super::app::tests::app_with("figcraft", None), super::app::tests::app_with("photocraft", None), never_added];
        let stopped: Vec<&str> = left_out(&apps, |id| id == "photocraft").map(|app| app.id.as_str()).collect();
        assert_eq!(stopped, ["figcraft"]);
    }

    /// What scripts and people have read so far is printed to the letter.
    #[test]
    fn the_command_line_refuses_a_description_in_the_same_words_as_ever() {
        let (id, file) = (|| "mine".to_string(), || PathBuf::from("mcp.json"));
        let said = [
            (DescriptionError::BadId(id()), "`mine` can't be a client id: use lowercase letters, digits and dashes."),
            (DescriptionError::AlreadyKnown(id()), "The hub already knows `mine`: enable it with `crafthub clients on mine`."),
            (DescriptionError::BuiltIn(id()), "`mine` is built in and can't be removed: `crafthub clients off mine` disables it."),
            (DescriptionError::NotFullPath("mcp.json".to_string()), "Give the settings file as a full path, not `mcp.json`."),
            (DescriptionError::NoFolder(file()), "The folder of mcp.json does not exist. Check where the client really keeps its MCP settings."),
            (
                DescriptionError::HasComments(file()),
                "mcp.json could not be read as json, but as JSON with comments it can: add `--format jsonc`, which keeps them.",
            ),
            (
                DescriptionError::OtherFormat { file: file(), format: Format::Toml },
                "mcp.json could not be read as toml, so the hub can't edit it. Add the servers by hand instead: `crafthub snippet` prints them.",
            ),
        ];
        for (error, text) in said {
            assert_eq!(error.to_string(), text);
        }
    }
}
