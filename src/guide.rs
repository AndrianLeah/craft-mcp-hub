//! `crafthub guide`: how an AI agent sets the hub up for itself.
//!
//! The hub can't know every AI client there is. Instead, a person asks their AI to set it up, the
//! AI reads this guide, and tells the hub where it keeps its own MCP servers.

use crate::clients::{self, Snapshot};
use crate::hub::{self, App, Hub};
use crate::paths;

/// What the guide says of the computer it is read on.
#[derive(Debug, Default)]
pub struct Here<'a> {
    /// The hub's program, and the folder of its own files.
    pub program: String,
    pub home: String,
    pub installed: usize,
    /// The apps that are on, by id.
    pub on: Vec<&'a str>,
    /// Those with a live server: in the window that lets agents use it, or on a control port.
    pub in_window: Vec<&'a str>,
    pub on_control_port: Vec<&'a str>,
    /// The AI clients the hub knows, and those that are enabled.
    pub known: Vec<&'a str>,
    pub enabled: Vec<&'a str>,
}

pub fn text() -> String {
    let hub = Hub::load();
    let registered = Snapshot::take(&hub.config);
    let apps = hub.apps();
    let ids = |which: &dyn Fn(&App) -> bool| -> Vec<&str> { apps.iter().filter(|app| which(app)).map(|app| app.id.as_str()).collect() };
    let live = |app: &App| app.installed() && app.can_go_live();
    text_for(&Here {
        program: paths::hub_exe().display().to_string(),
        home: paths::hub_home().display().to_string(),
        installed: apps.iter().filter(|app| app.installed()).count(),
        on: ids(&|app| hub::is_on(app, &registered)),
        in_window: ids(&|app| live(app) && app.agent_link()),
        on_control_port: ids(&|app| live(app) && !app.agent_link()),
        known: clients::all_in(&hub.config).iter().map(|client| client.id).collect(),
        enabled: registered.clients().map(|client| client.id).collect(),
    })
}

/// The guide, with what it says of this computer.
pub fn text_for(here: &Here) -> String {
    let list = |items: &[&str]| if items.is_empty() { "none".to_string() } else { items.join(", ") };
    let live = [here.in_window.as_slice(), &here.on_control_port].concat();

    format!(
        r#"# Craft MCP Hub: guide for AI agents

You are reading this because someone asked you to set up Craft MCP Hub for yourself. It gives you
the ArtCraft apps (image editing, vector illustration, photo library, PDF, interface design,
documents, slides, spreadsheets and more) as MCP servers. Each app runs once on this computer,
without a window, and every AI session shares it.

Everything is done with the `crafthub` command:

    {exe}

Do not edit the hub's own files ({home}) by hand.

If your commands run in a sandbox, run these outside it, asking the person first if you must: from
inside, neither the hub's files nor the settings of the AI clients can be changed.

## Where things stand

- Apps installed here: {installed}. Apps that are on: {on}.
- AI clients the hub knows: {known}. Enabled: {enabled}.

`crafthub list --json` and `crafthub clients --json` give the details.

## 1. Make yourself a client

The hub registers each app in an AI client's MCP settings as a stdio server that runs
`crafthub connect <app>`.

If you are one of the clients it knows, enable yourself:

    crafthub clients on <id>

If you are not, tell the hub where you keep your MCP servers, then enable yourself:

    crafthub clients add <id> --name "<your name>" --file <full path of your MCP settings file>
    crafthub clients on <id>

Options of `clients add`, when your settings differ from the defaults:

    --format json|jsonc|toml   the file's format (default: json; jsonc: JSON with comments)
    --key <name>         the object or table that holds the servers
                         (default: mcpServers for json, mcp_servers for toml)
    --typed              your JSON entries carry "type": "stdio"
    --restart            you only read your settings when you start

The hub then changes only its own entries in that file, keeps a backup of it, and refuses a file
it can't parse. From then on it keeps you in step: apps turned on or off later are added to or
removed from your settings too.

If your servers aren't kept in a JSON or TOML file like that, add them yourself. This prints them:

    crafthub snippet                 every app that is on, as an mcpServers object
    crafthub snippet --format toml   the same as [mcp_servers.<app>] tables
    crafthub snippet <app>           one app

## 2. Turn apps on

    crafthub setup        add and turn on every installed app
    crafthub on <app>     one app (`crafthub off <app>` undoes it)

Every app that is on adds its tools to every session, so if the person didn't say which apps they
want, ask rather than turning all of them on.

### With the app open on the person's screen

Some apps' tools can also drive the desktop app itself, so the person watches the work as it is
done and corrects it by hand: {live}. Each of those has a second server for that, `<app>-live`,
turned on and off on its own:

    crafthub on <app>-live

It opens the app the first time a tool needs it, not when a session connects, and never closes it.
Documents made through the windowless `<app>` server are not in the app: save them to a file
there, then open that file through `<app>-live`. Turn it on when the person wants to see or check
the work in the app; it adds the app's tools a second time to every session.

How it reaches the app depends on the app:

- Here, in the window itself: {in_window}. The app's window must let AI agents use it, and only the
  person can allow that: ask them to turn on *Preferences › AI agents › Let AI agents use this
  window* in the app (with the ArtCraft Launcher's `AI-MCP` flag on: the launcher's *Settings › AI
  agents* switch instead). When a tool answers that the window doesn't let agents in, ask for that
  and call again: no command changes it, and a control port doesn't help.
- Here, on a control port that the hub opens the app with: {on_control_port}. An app the person
  opened without it can't be reached: ask them to close it, and the next call opens it again.
  `crafthub control <app> <port>` changes the port, if another program has it.

## 3. Check, then reload

    crafthub check          a full MCP round trip through every app that is on
    crafthub doctor <app>   when one fails: what is wrong, and what to do

Reload your MCP servers (or restart, if you only read your settings at startup), then tell the
person which apps you can now use.

## Good to know

- The servers start on demand. Nothing has to be open, and closing the hub's panel stops nothing.
- Photo apps start with no library open. Call `library_list`, then `library_open` with the one
  the person means; `library_close` releases it for the desktop app.
- Engines may use any file the person can, unless the person keeps them to some folders
  (`crafthub root <app>` shows what an app may use now). When a tool answers that a path is
  outside its folders, don't work around it: tell the person, who can widen it with
  `crafthub root <app> <folder>…` or `crafthub root <app> --anywhere`. PhotoCraft saves into one
  folder only, which `crafthub root photocraft --save <folder>` changes.
- Each app has its own local port: `crafthub port <app> <port>` moves it.
- An app installed somewhere unusual, such as a portable app the ArtCraft launcher unpacked into a
  folder of the person's choice: `crafthub app-folders add <folder>` (it looks in the folders
  inside it too), then `crafthub setup`.
- A fork or custom build of an app: `crafthub add <id> --cli <path to its command-line tool>`.
- Every command: `crafthub --help`, and `crafthub <command> --help`.
"#,
        exe = here.program,
        home = here.home,
        installed = here.installed,
        on = list(&here.on),
        live = if live.is_empty() { "none of the apps installed here".to_string() } else { live.join(", ") },
        in_window = list(&here.in_window),
        on_control_port = list(&here.on_control_port),
        known = list(&here.known),
        enabled = list(&here.enabled),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A live server works in the app's window only while the person lets agents use it, or on a
    /// control port, by the app: the guide says which is which, and what to ask the person.
    #[test]
    fn each_live_server_has_its_own_way_to_the_app() {
        let here = Here { in_window: vec!["figcraft"], on_control_port: vec!["deckcraft", "solidcraft"], ..Default::default() };
        let text = text_for(&here).split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("corrects it by hand: figcraft, deckcraft, solidcraft."), "{text}");
        assert!(text.contains("in the window itself: figcraft. The app's window must let AI agents use it"), "{text}");
        assert!(text.contains("Let AI agents use this window*"), "{text}");
        assert!(text.contains("on a control port that the hub opens the app with: deckcraft, solidcraft."), "{text}");
        assert!(text_for(&Here::default()).contains("corrects it by hand: none of the apps installed here."));
    }
}
