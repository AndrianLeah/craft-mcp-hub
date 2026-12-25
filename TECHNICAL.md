# Craft MCP Hub: technical details

How it works inside, and every setting, for those who want them. The [README](README.md) covers what it is for and how to use it; [CONTRIBUTING](CONTRIBUTING.md) covers the code, the tests and pull requests.

*Unofficial. This project is not affiliated with ArtCraft or its apps.*

The words used here:

- **AI client:** a program whose AI assistant uses MCP servers, such as Claude Desktop, Claude Code, Cursor or Codex.
- **Session:** one chat in an AI client, connected to an app through the bridge, `crafthub connect <app>`.
- **Engine:** an app's command-line tool running as an MCP server, without a window: `photocraft-cli mcp`.
- **Server:** the hub's program for one app, `crafthub serve <app>`, which runs the engine and shares it between sessions.

In this guide:

- [How it fits together](#how-it-fits-together)
- [Install in detail](#install-in-detail)
- [Update in detail](#update-in-detail)
- [Uninstall in detail](#uninstall-in-detail)
- [The command line](#the-command-line)
- [AI clients](#ai-clients)
- [Adding apps](#adding-apps)
- [Files the apps may use](#files-the-apps-may-use)
- [Ports](#ports)
- [When nothing uses an app](#when-nothing-uses-an-app)
- [Live servers](#live-servers)
- [Private engines](#private-engines)
- [Photo libraries](#photo-libraries)
- [The panel's language](#the-panels-language)
- [Troubleshooting](#troubleshooting)
- [Security](#security)
- [Platform status](#platform-status)
- [Build from source](#build-from-source)

## How it fits together

```
AI client session ──stdio──▶ crafthub connect photocraft ─┐
AI client session ──stdio──▶ crafthub connect photocraft ─┼─▶ crafthub serve photocraft ──▶ photocraft-cli mcp
control panel / crafthub ────────────────────────────────┘        (127.0.0.1:7801)            (one engine)
```

- **`crafthub connect <app>`** is what the AI client launches. It starts the app's server if none is running, so nothing has to be open beforehand, and reconnects by itself when the server restarts, back into its private workspace if it was in one: it waits up to 40 seconds for a server and then a minute for its engine, and starts the server again if it is gone and the app hasn't been turned off. The client is then told that its lists of tools, prompts and resources may have changed.
- **`crafthub serve <app>`** is the shared server: it runs the engine, forwards each session's requests, returns each answer to whoever asked, and stops the engine, then itself, when [nothing uses them](#when-nothing-uses-an-app). A session that [works apart](#private-engines) gets an engine of its own from the same server, and its requests go there. The engine is always windowless: a tool whose plain `mcp` would work in the app's open window once you let agents use the app (its help names `--when-closed` and `--headless`) is started with `--headless`. What each tool's help said is kept for each version of the tool in `~/.crafthub/tool-help.json`.
- **Every program the hub starts ends with it.** An engine runs with every program it starts as one group: a job on Windows, a process group on macOS and Linux. Whatever stops an engine (nothing using it, a library change, a private workspace ending, a crash, an update, turning the app off) ends the whole group, and an engine that doesn't exit when its input closes is ended after 5 seconds. A server ended hard takes its engines along on Windows; on macOS and Linux the next server for the app ends what it left. A server stops its engines on SIGTERM, SIGINT and SIGHUP before it goes. The programs the hub runs to look at things (an app's help, a download, a signature check) are ended if they hang. The panel's **Details** lists each engine's group: the engine, the programs it started, how long each has run and the memory each holds, and the server's own.
- **Questions from the engine** (a model's answer through sampling, or a question for you through elicitation) go to the session whose request the engine is working on, and are refused rather than sent to the wrong one. When the engine asks which folders it may use (`roots/list`), the server answers with the app's [folders](#files-the-apps-may-use).
- **`crafthub serve <app>-live`** is a [live server](#live-servers): its engine is the app's tool working in the desktop app's open window, started when a request needs it, after opening the app. It keeps what the engine listed last time in `~/.crafthub/live`, to answer while the app is closed.
- **The list of apps** comes from the ArtCraft launcher's signed catalog, so a new app shows up as soon as the launcher knows it, plus the hub's own [extra apps](#adding-apps).

## Install in detail

The install commands are in the [README](README.md#install).

The script takes the build for your system from the [latest release](https://github.com/AndrianLeah/craft-mcp-hub/releases/latest), checks it against the release's checksum, and needs no administrator rights. If an update can't be completed, the programs of the previous version stay. `CRAFTHUB_INSTALL_DIR` puts the programs in another folder, which the script notes in `~/.crafthub/install-dir` for the next update. Both scripts are short enough to read first: [`install.ps1`](install.ps1), [`install.sh`](install.sh).

| System | Programs (`crafthub`, `crafthub-panel`) | Control panel |
| --- | --- | --- |
| Windows | `%USERPROFILE%\.crafthub\bin`, added to your PATH | Start menu: **Craft MCP Hub** |
| macOS | `~/.local/bin`, pointing into the app | **Craft MCP Hub** in Applications (Launchpad, Spotlight) |
| Linux | `~/.local/bin` | App menu entry with its icon |

The programs aren't code-signed. The commands above avoid "unknown publisher" warnings; a release downloaded by hand needs **More info → Run anyway** on Windows, or **System Settings → Privacy & Security → Open Anyway** on macOS. You can also [build from source](#build-from-source).

## Update in detail

The panel says when a newer version is out (`crafthub update-check` asks from the command line). It asks GitHub at most once a day; `CRAFTHUB_NO_UPDATE_CHECK=1` turns that off.

To update, run the install command again: it puts the new version where the programs are, also in a folder chosen with `CRAFTHUB_INSTALL_DIR`. A panel left open is still the old version: close it, and open it again. Running servers keep the old version until restarted, and restarting closes what their engines have open, so do it when no AI session is busy:

```sh
crafthub restart all
```

What changed is in the [changelog](CHANGELOG.md).

## Uninstall in detail

```sh
crafthub uninstall
```

Or **Uninstall…** in the panel. It shows what it will do and asks first, then turns every app off, takes the apps out of your AI clients, and deletes the hub's app or menu entry, its programs and `~/.crafthub` (settings, access token, logs, backups of your clients' settings, downloaded tools). The ArtCraft apps aren't touched. On Windows a running program can't delete itself, so delete its programs' folder (`bin`, or the one you installed them in with `CRAFTHUB_INSTALL_DIR`) and its PATH entry afterwards: the uninstaller says where they are. Settings that can't be read are kept, and every app the hub knows is taken out of your AI clients then.

## The command line

```sh
crafthub setup     # add and turn on every installed ArtCraft app
crafthub panel     # open the control panel
```

| Command | What it does |
| --- | --- |
| `crafthub list` | Every app: installed or not, its port, and what its server is doing |
| `crafthub setup` | Add and turn on every installed app that isn't in the hub yet |
| `crafthub add <app>` | Add one app, for example one you just installed |
| `crafthub on <app>`<br>`crafthub off <app>` | Turn an app on or off (`all` for every added app); `<app>-live` is its [live server](#live-servers) |
| `crafthub remove <app>` | Turn an app off and forget it: its port, folders and other settings |
| `crafthub port <app> <port>` | Move an app's server to another port |
| `crafthub control <app> <port>` | The control port its [live server](#live-servers) opens the desktop app with, for the apps that need one |
| `crafthub check [<app>]` | A full MCP round trip through the server, as a client would do |
| `crafthub doctor <app>` | Check everything between the client and the engine, and say what to do |
| `crafthub restart <app>` | Restart an app's server (`all` for every server that is running) |
| `crafthub close-library <app>` | Close the photo library an app has open |
| `crafthub root <app> [<folder>…]` | Show or set the [files](#files-the-apps-may-use) an app's engine may use |
| `crafthub app-folders [add\|remove <folder>]` | Show, add or remove the [folders the hub also looks in for apps](#adding-apps) (portable apps) |
| `crafthub tools [<app>]` | Fetch the command-line tools of apps installed without one (macOS) |
| `crafthub clients [on\|off <client>]` | Show the AI clients, or enable or disable one |
| `crafthub clients add <id> --file <path>` | Describe a client the hub doesn't know (`remove <id>` forgets it) |
| `crafthub snippet [<app>]` | Print the MCP servers, for a client you set up by hand |
| `crafthub catalog [--update]` | Show which copy of the app list is used, or fetch the current one, signed |
| `crafthub update-check` | Check GitHub for a newer version of the hub |
| `crafthub guide` | For AI agents: how to set the hub up for themselves |
| `crafthub panel` | Open the control panel |
| `crafthub uninstall` | [Take the hub off this computer](#uninstall-in-detail) (`--yes` doesn't ask first) |

`crafthub <command> --help` tells each one's options.

### Environment variables

| Variable | What it does |
| --- | --- |
| `CRAFTHUB_HOME` | The hub's folder, instead of `~/.crafthub`: its settings, access token, logs and backups. The AI clients must run with the same one, since the bridges they start read it |
| `CRAFTHUB_INSTALL_DIR` | The folder the install script puts the programs in |
| `CRAFTHUB_CLAUDE` | Claude Code's `claude` program, when it is somewhere the hub [doesn't look](#ai-clients) |
| `CRAFTHUB_LANG` | The [panel's language](#the-panels-language), for one run |
| `CRAFTHUB_NO_UPDATE_CHECK` | Set, the hub doesn't ask GitHub for a newer version |
| `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`, `COPILOT_HOME` | The clients' own, for where they keep their settings: the hub follows them when it is run with them |

### Let your AI set it up

Tell your AI:

> Run `crafthub guide` and set Craft MCP Hub up for yourself.

The guide tells it how to see what is installed, register itself (with `crafthub clients add` if it is a client the hub doesn't know), ask you which apps to turn on, and check the result.

An AI that runs its commands in a sandbox has to run these outside it, and may ask you first: from inside, it can't change your AI clients' settings, and on Windows, where a sandbox's commands can run as another user, the hub's folder is closed to them. `crafthub` says so there.

## AI clients

The hub registers the apps that are on with every client you enable, and all their sessions share the same engines.

| Client | id | Where the hub registers the servers | Restart after enabling |
| --- | --- | --- | --- |
| Claude Code | `claude-code` | its user settings, through `claude mcp` | |
| Claude Desktop | `claude-desktop` | `claude_desktop_config.json` | yes |
| Cursor | `cursor` | `~/.cursor/mcp.json` | |
| VS Code | `vscode` | `mcp.json` in the user profile | |
| Codex | `codex` | `~/.codex/config.toml` | yes |
| Devin (Windsurf) | `devin` | `~/.config/devin/mcp_config.json` (`%APPDATA%\devin\` on Windows) | yes |
| Gemini CLI | `gemini-cli` | `~/.gemini/settings.json` | |
| Antigravity | `antigravity` | `~/.gemini/config/mcp_config.json` | yes, or `/mcp` reload in the CLI |
| GitHub Copilot CLI | `copilot-cli` | `~/.copilot/mcp-config.json` | |
| Kiro | `kiro` | `~/.kiro/settings/mcp.json` | |
| LM Studio | `lm-studio` | `~/.lmstudio/mcp.json` | |
| Zed | `zed` | `context_servers` in its `settings.json` (`~/.config/zed`, `%APPDATA%\Zed` on Windows) | |

Claude Code is enabled by default when it is installed; enable the others in the panel, or:

```sh
crafthub clients              # which clients are on this computer, which are enabled
crafthub clients on vscode    # register the apps that are on, and new ones from now on
crafthub clients off vscode   # take the hub's servers out of it again
```

- **The files stay the clients'.** The hub changes only its own entries, keeps the rest (key order, indentation, comments, which VS Code, Gemini CLI and Zed allow), backs the file up to `~/.crafthub/backup` first (the five newest copies, and always the newest one from before the hub was in it), and leaves alone a file it can't parse, telling you so.
- **Claude Code** is told through its `claude` program, which the hub looks for on PATH, in `~/.local/bin` and `~/.claude/local`, in the copy inside the Claude desktop app, and in the copy inside Claude Code's extension for VS Code, Cursor and Windsurf (the newest one, since its folder changes with each update). `CRAFTHUB_CLAUDE` names another one. Without it, `crafthub list` and `crafthub clients` say so.
- **Claude Desktop** can write its settings back while it runs, dropping servers added meanwhile, so enable it while it is closed. If it happens, the app's row offers *Add it to Claude Desktop too*.
- Devin Desktop and Devin CLI share one file, as do Antigravity's IDE and CLI. The clients' own [variables](#environment-variables) for where they keep their settings are followed.
- **Another client** that keeps its MCP servers in a JSON or TOML file can be described, by you or by the AI:

  ```sh
  crafthub clients add cline --name "Cline CLI" --file ~/.cline/data/settings/cline_mcp_settings.json
  crafthub clients on cline
  ```

  `--format toml` (or `jsonc`: JSON with comments, which are kept), `--key <object holding the servers>`, `--typed` (entries carry `"type": "stdio"`) and `--restart` cover clients that differ. For a client whose settings can't be edited at all, `crafthub snippet` prints the servers to add by hand.

## Adding apps

- **A newly installed app:** press **Add** in the panel (it says *Not added*), or run `crafthub add <app>`; `crafthub setup` adds all new ones.
- **A portable app, or one installed somewhere unusual:** the hub finds the apps where installers put them (Program Files, `%LOCALAPPDATA%\Programs`, `/Applications`, Flatpak and the like). For an app elsewhere, such as one the ArtCraft launcher unpacked as a portable app, tell it the folder: **Look in a folder…** in the panel, or

  ```sh
  crafthub app-folders add "D:\Portable\ArtCraft"
  ```

  It looks for each app's command-line tool (`photocraft-cli.exe`) in that folder and in the folders inside it, three levels down, skipping hidden folders and stopping after 5,000 folders, so even a whole drive is fine. While the panel is open it looks through them again every five minutes, when an app found there has gone, and when you click *Look again*. These folders come first: an app there is used rather than an installed copy. They are kept in `app_folders` in `~/.crafthub/config.toml`; `crafthub app-folders` lists them with the apps in each, and `crafthub app-folders remove <folder>` takes one away.
- **An app the launcher doesn't list yet:** the hub has its own short list, [`assets/extra-apps.toml`](assets/extra-apps.toml) (for now [ShapeCraft](https://github.com/jackharvest/shapecraft)). An entry steps aside by itself once its app joins the launcher; a pull request adding one is welcome.
- **A fork or your own build**, as long as its command-line tool has an `mcp` command. In the panel: **Add a custom app…** in its **···** menu, then drop the tool on the window. Or:

  ```sh
  crafthub add chromaforge --cli "C:\Program Files\Chromaforge\chromaforge-cli.exe" --name Chromaforge
  ```

  The hub reads the tool's `--help` to work out how to start it; `--like lightcraft` starts it exactly like a known app instead, and `--settings <folder>` says where a photo app lists its recent libraries.

## Files the apps may use

An engine may open and save any file you can, as when its tool runs on its own, until you keep it to some folders: then it can't open or save anything outside them.

| Engine | Any file | Kept to folders |
| --- | --- | --- |
| VectorCraft, DeckCraft, DesignCraft, EffectCraft, SoundCraft, SolidCraft | yes | several |
| PdfCraft, CADCraft | yes | one |
| FigCraft, LoopCraft | every drive of the computer | several |
| PhotoCraft, AniCraft, BoxCraft | reads every drive, saves into one folder | several, saving into one of them |
| WordCraft, TextureCraft, MaterialCraft, MailCraft | the drive of your home folder | one |
| GridCraft, LightCraft, FilmCraft, Craft Anything, StencilCraft, NoteCraft, ShapeCraft | always: their tools have no option for it | – |

- **FigCraft, LoopCraft, PhotoCraft, AniCraft and BoxCraft** have no file access at all without folders, so for any file they are given every drive of the computer: its disks and what is plugged in when the app starts, not network drives (keep it to a folder there to reach one).
- **WordCraft, TextureCraft, MaterialCraft and MailCraft** have none either, and take one folder only: for any file they get the drive of your home folder, and a folder elsewhere to reach another drive. TextureCraft and MaterialCraft take paths relative to it. MailCraft's folder holds what it imports and saves for the AI; its mailbox stays yours to open and save.
- **PhotoCraft, AniCraft and BoxCraft save into one folder only.** With any file, it is the drive of your home folder until you choose another; with folders, one of them.
- **NoteCraft works in its notebooks folder** (*Documents/NoteCraft*, or `NOTECRAFT_NOTEBOOKS`), and opens, creates or backs up a notebook elsewhere only when it is asked to by its folder.
- **BoxCraft only looks at your virtual machines.** Its tool changes, starts or controls them only when it is started with options of its own, which the hub doesn't give it.
- **StencilCraft, LoopCraft, BoxCraft and NoteCraft** were added from what their tools say of themselves, and not tried with the real apps yet. LoopCraft and BoxCraft have only test versions (nightlies) so far.

Change them with **Change…** in the app's row, or:

```sh
crafthub root figcraft                       # what it may use now
crafthub root figcraft ~/Design D:\Assets    # these folders, and everything in them
crafthub root figcraft --anywhere            # any file again
crafthub root photocraft --save D:\Exports   # where PhotoCraft saves
```

The restriction is the engine's own: `--automation-read-root` and `--automation-write-root`, with the same folders for both except the save folder of PhotoCraft, AniCraft and BoxCraft, SolidCraft's `--allow-path` and MailCraft's `--files`. A running app restarts to apply it.

## Ports

Each app has a default port, 7801 and up ([`assets/profiles.toml`](assets/profiles.toml)). Change it in the panel or with `crafthub port`; open sessions follow the server to its new port.

## When nothing uses an app

Engines can hold a lot of memory, some use the GPU, and on macOS a running engine keeps the
ArtCraft launcher from updating its app. So nothing of the hub runs longer than it is used:

- **No session for 10 minutes:** the server stops its engine and exits, and nothing is left
  running. The next AI session starts it again, and the app shows as **Ready** meanwhile. A photo
  library the engine had open is not reopened: the AI opens it again with `library_open`.
- **Sessions connected, but no request for 30 minutes:** AI clients such as Claude Desktop keep
  their sessions connected for as long as they run, so the engine is stopped anyway, with the
  documents it had open. The next request starts a new one, on the library it had open (or with none,
  when another program has opened that library meanwhile). Pings and other notifications are not
  requests.
- **A session that is done** calls `app_release` (the sessions are told to, when they connect): the engine stops at once, unless another session sent it a request within the quiet time (30 minutes), in which case it keeps running for them. Sessions that never sent one don't hold it. A private workspace the session leaves empty ends at once; a live server lets go of the app, which stays open.
- **An engine that exits while no request waits for it**, as when the app's updater closes it, starts again on the next request, not at once: started again, it would hold the app's files while the update replaces them. One that exits during a request, or as it starts, is started again after a pause that grows while it keeps failing.
- Requests that arrive while an engine starts wait for it, each session's in order. One that its session gives up on meanwhile is never made; one the engine already has is cancelled there, as are those of a session that disconnects.
- **A session is told once that the engine it worked in is gone**, with the documents it had open, whatever ended it: nothing asking for it, another session letting it go or opening another library, the desktop app taking its library back, an update, a crash. Its next tool call is answered with what happened instead of running on an engine that has nothing of its own; sent again, it goes through. Sessions that never worked in the engine, nor opened a library in it, aren't told, nor is the one that asked for the change, nor one whose own request failed with the engine. A live server's sessions aren't either: their documents are in the open app.

Set the minutes in `~/.crafthub/config.toml`, for every app or for one: `idle_stop_minutes` with
no session (also how long a server with nothing connected waits before it exits) and
`quiet_stop_minutes` with sessions connected but silent (also how long the panel shows a silent
chat as using the app). A fraction is fine; 0 never stops. For one app they go in the table the hub
wrote when the app was added, below its port. A running server applies them when restarted:

```toml
idle_stop_minutes = 30
quiet_stop_minutes = 60

[apps.photocraft]
port = 7801
idle_stop_minutes = 0
```

The hub's own changes to the file keep your comments. A setting it doesn't know, such as a mistyped
one, stays too and does nothing: `crafthub list` and `crafthub doctor` name it.

## Live servers

The servers are windowless, so what the AI makes is seen only when it is saved and opened. To
watch it as it is done and correct it by hand, an app can also be driven in its desktop app, open
on your screen. Its second server, `<app>-live`, does that, next to the windowless one:

```sh
crafthub on figcraft-live    # or, in the panel's Details, the app's ··· → Also with the app open
```

Then say in the chat which one you mean, for example "in FigCraft Live". A good way to work is to
start windowless, then ask the AI to save the document and open it in the app.

![The panel's Details: FigCraft with a server of its own and with its window open, and an app's ··· menu with "Also with the app open"](docs/panel-live.webp)

- **It opens the app when a tool needs it**: only for work (a tool call, a read or a prompt).
  Connecting a session doesn't open it, nor does anything else a session asks: until then,
  sessions list the tools from the last time the app was open. The very first time, they get
  `app_open` alone, then hear that the tools changed. A client's probe for a newer MCP
  (`server/discover`, which Claude Code sends before `initialize`) is answered by the hub, on
  every server, as unknown, which tells the client to use `initialize`.
- **The app's window must let AI agents use it**, for the apps whose tools find their window by
  themselves (their help names `--when-closed` and `--headless`): turn on *Preferences › AI agents ›
  Let AI agents use this window* in the app, or, with the ArtCraft Launcher's `AI-MCP` flag on, the
  launcher's *Settings › AI agents* switch. Only you can: the apps refuse it from agents, and the
  hub never changes it. The hub opens the app plainly (a window opened with a control port never
  lets agents in), and checks before each call that the window lets them in: the tool would
  otherwise do the work without a window, out of your sight. When the app keeps them out, a session
  whose AI client can put questions to you (MCP elicitation) asks you to turn it on, once for all
  the calls it is waiting with, and goes on once you have; other sessions are told what to turn on.
- **Other apps are opened with a control port** (`--control <port>`, 7707 for DeckCraft and so on),
  and the app's tool attaches to it. `crafthub control <app> <port>` changes it. An app already open
  on that port is used as it is, so you can open it yourself, from the ArtCraft launcher for
  instance, with `--control <port>`. An app opened without it can't be reached: close it, and the
  next tool call opens it again.
- **Closing the app is yours to do.** The hub never closes it, and doesn't open it again until a
  tool needs it.
- Sessions share the one window, as they share the engine.

| App | Live server | Kept to folders |
| --- | --- | --- |
| FigCraft, WordCraft, VectorCraft, PhotoCraft, LightCraft, CADCraft, TextureCraft, MaterialCraft | yes, in the window while you let agents use it | to the app's own agent folders (its *Preferences › AI agents*) |
| DeckCraft, DesignCraft, SolidCraft, SoundCraft, FilmCraft, EffectCraft, MailCraft, StencilCraft, NoteCraft | yes, on a control port | no: their desktop apps have no option for it |
| AniCraft, LoopCraft | no: in this mode their tools want folders too, which the hub gives only the windowless engine | – |
| PdfCraft, GridCraft, Craft Anything, BoxCraft | no: their tools' `mcp` can't attach to the app | – |
| ShapeCraft | no: its author describes no way for its tool to | – |

Older versions of the apps in the first row work on a control port too: FigCraft, VectorCraft and
PhotoCraft opened with the folders the app may use, WordCraft before 0.21 not at all (its tool
refused to attach). A custom app gets a live server when its tool's help names the agent link,
`--attach`, `--connect` or `--bridge`; give its desktop app with
`crafthub add <id> --cli <tool> --app <app>` when it isn't next to the tool.

## Private engines

Sessions share an app's engine: its open documents, its selection and its undo history. When two
AIs should work on separate things at once, ask one of them to work apart: it calls
`workspace_open` and moves onto a private engine of its own, a workspace named `w1`, `w2` and so
on. Only the shared engine runs until a session asks, and there is no limit: each private
workspace in use has its engine, and one left with no session runs on until it ends.

- **Another session can join** a private workspace by its name, to work on the same documents.
  `workspace_leave` goes back to the shared engine, and `workspace_list` shows them all.
- **Documents don't move with a session:** save one to a file and open it in the other workspace.
  The same file open in two workspaces is two copies, and the last save wins.
- **A private workspace with no session ends** after the [idle](#when-nothing-uses-an-app) time (10 minutes),
  with its unsaved documents.
- **A session is told once when another is working.** Its first tool call on the shared engine (or in a live server's window), `library_open` and `library_close` included, while another session has a request under way, or sent one in the last 2 minutes, is answered instead with a notice naming that session's client: ask the user whether to wait, or to work apart (`workspace_open`). Sent again, the call goes through. Sessions that only connected, as an AI client connects to every app it knows, don't count as working; nor is there a notice in a private workspace, which its sessions joined on purpose.
- **What can't be done is refused, saying why.** A [photo library](#photo-libraries) can be open in
  one engine at a time, so opening it in another names where it is open. A live server drives one
  window, so it has no private engines.
- **If the server restarts**, a session goes back into its workspace, which starts again empty;
  its next tool call says so, as it does for a session that had worked in the shared engine. One
  whose connection alone was lost finds its documents where they were, or hears what became of
  them meanwhile.
- The panel's Details and `crafthub list` show the private engines (*2 sessions · 1 private engine*),
  and `crafthub doctor` lists them.

## Photo libraries

LightCraft-style engines pick their library when they start, and a library can be open in only one program at a time. So the hub starts them with **no library**, leaving the desktop app free, and gives the AI three tools: `library_list`, `library_open` and `library_close`. An engine kept to some folders opens or makes libraries only in them. **Release** in the panel, or `crafthub close-library`, closes it again for the desktop app.

## The panel's language

The panel is in English and Italian, and follows the system's language. Its **···** menu switches it; the choice is kept as `language` in `~/.crafthub/config.toml`, and `CRAFTHUB_LANG=it` sets it for one run. The theme, light or dark, follows the system's too until one is chosen in the same menu (`theme` in the settings). The command-line tool is in English.

To add a language, copy [`assets/lang/it.toml`](assets/lang/it.toml) to `~/.crafthub/lang/<code>.toml` (**Another language…** in the panel's **···** menu opens the folder), set `name`, and replace the Italian on the right of each `=`, keeping words in braces like `{name}`. Lines you haven't translated show in English. A language where the word changes with more numbers than one and the others adds each further form after the rest of the file, with the endings of its numbers and the `{n} …` texts as they read there, as in Polish:

```toml
[[forms]]
ends_in = [2, 3, 4]
except = [12, 13, 14]
[forms.text]
"{n} apps" = "{n} aplikacje"
```

A file with a mistake in it is greyed in the menu, with the line to look at. A pull request adding the file to `assets/lang` is welcome (it also needs a line in `BUILT_IN` in [`src/bin/crafthub-panel/lang.rs`](src/bin/crafthub-panel/lang.rs), and the landing page in that language: [`site/README.md`](site/README.md#a-new-language) says how).

## Troubleshooting

`crafthub doctor <app>`, or **Diagnose** in the panel, checks in order: the app catalog in use, the app's program, its registration in each client, the server, the engine, a real MCP round trip, and the errors the client logged in the last day. It ends with what to do; in the panel, each check is a line with the fix for what failed.

Settings, the access token and logs are in `~/.crafthub` (`%USERPROFILE%\.crafthub` on Windows).

## Security

- **Local only, with a token.** Servers listen on `127.0.0.1`, and every connection begins with both sides proving that they have the token in `~/.crafthub/access-token`, which only you can read; otherwise any local program, or a web page posting to localhost, could drive the engines. Each sends a random number, and answers with an HMAC-SHA256 made with the token over both numbers, the port and which side it is: a proof is good for that connection alone, and the server gives its own first. Until then a connection can send at most 4 KB and is closed after five seconds, and a browser's HTTP request is refused at its first line.
- **The hub's folder is yours alone.** It holds the token, the logs and the copies of your AI clients' settings. On macOS and Linux each of these is made for you only. On Windows, every program of the hub looks at the folder as it starts, and closes it to all but you, Windows and the computer's administrators, also when another program has opened it. Whoever could run the hub's programs in `bin` still can, but not change them. When the folder can't be closed, as on a disk without permissions, the servers' logs say so. In a `CRAFTHUB_HOME` that holds other things too, only the hub's own are closed.
- **Versions up to 1.3.0 have a token of their own,** in `~/.crafthub/token`, and present it as it is. After an update from one of them, the hub uses it only with a server that its log shows to be the hub's own, until that server is restarted, and the servers take it from chats opened before the update for two weeks. A hub first installed with a later version has no such token.
- **Downloads are checked.** The install scripts check each download against the checksum published with its release. From 0.7.0 on, every release archive also has a build provenance attestation, signed through GitHub and [Sigstore](https://www.sigstore.dev), proving this repository's release workflow built it. A file replaced in the release along with its checksum would fail it. The install scripts don't check it, since that needs the [GitHub CLI](https://cli.github.com); to check a file yourself:

  ```sh
  gh attestation verify crafthub-windows-x86_64.zip --repo AndrianLeah/craft-mcp-hub
  ```

- **The app catalog is signed.** It says what each app's program is called and where its releases are. The hub uses a copy (the launcher's own, or the one it fetched itself, whichever is newer) only when its Ed25519 signature matches the key the launcher pins, [`assets/launcher-catalog-public-key.pem`](assets/launcher-catalog-public-key.pem). Otherwise it falls back to the other copy, then to the snapshot built into the hub, and `crafthub catalog` says which copy is used and why. Nothing the catalog names runs until you turn that app on.

Known limits:

- **Engines use any file you can until you keep them to folders**, as when their tools run on their own; GridCraft, LightCraft, FilmCraft, Craft Anything, StencilCraft, NoteCraft and ShapeCraft can't be kept to any.
- **A desktop app's window is the app's, not the hub's.** A live server's engine reaches it without the hub's token: the app decides who may drive it, with the token it keeps for agents in its settings folder, or the control token PhotoCraft asks for on a control port, which the hub gives it and its tool. The same goes for its folders: the app keeps agents to its own agent folders, or, on a control port, only FigCraft, VectorCraft and PhotoCraft can be opened kept to some, and an app you open yourself uses the folders you open it with.
- **An older signed catalog passes too:** a signature says who published it, not when. That is as much as the launcher checks.
- **The update check** is one request a day to github.com, sending nothing but the request itself. The hub asks for two things more: the current list of apps, from getartcraft.com, only when you click *Look again* or *Refresh the list* or run `crafthub catalog --update`; and on macOS an app's command-line tool, from the app's releases on github.com, when you turn on an app installed without it or run `crafthub tools`, and again by itself when the app is updated.
- **Programs running as you are trusted:** they can read the token, as they can read everything else of yours.

## Platform status

| System | State |
| --- | --- |
| Windows | Tested with the installed apps |
| macOS | Tried by users with their installed apps, and works. It finds the apps the ArtCraft launcher installed, and fetches their command-line tools (`crafthub tools`) |
| Linux | Tried by users with their installed apps, and works. It finds installed apps, Flatpak included |

The hub itself is tested end to end on Windows, macOS and Linux in CI, against a stand-in engine. On macOS and Linux, the output of `crafthub list` and `crafthub doctor <app>` is exactly what is needed to fix app locations in [`src/discover.rs`](src/discover.rs); apps whose start-up arguments haven't been verified are marked in [`assets/profiles.toml`](assets/profiles.toml).

## Build from source

With [Rust](https://rustup.rs) 1.89 or later installed:

```sh
git clone https://github.com/AndrianLeah/craft-mcp-hub
cd craft-mcp-hub
cargo build --release
```

- The programs are `target/release/crafthub` and `target/release/crafthub-panel`: keep them in the same folder. `crafthub install-app` then adds the panel to Applications (macOS) or the app menu (Linux), as the install script does.
- `cargo build --release --no-default-features` builds the command-line tool alone, which needs no display.
- On Linux the panel needs the usual window-system development packages (see [`.github/workflows/ci.yml`](.github/workflows/ci.yml)). Its file and folder pickers use the desktop portal (`xdg-desktop-portal`); without one, drop the file or folder on the window instead.
