# Contributing

Thanks for looking. Craft MCP Hub is a small project with one maintainer, and it is not affiliated with ArtCraft.

## What helps most

- **macOS and Linux.** The hub has been tried with the real apps on Windows only; on the other two its tests run in CI, against a stand-in engine. Where it looks for the apps there ([`src/discover.rs`](src/discover.rs)) follows what the ArtCraft launcher installs on macOS, and the app catalog and the usual conventions on Linux. If you use one of them, an issue with the output of `crafthub list` and `crafthub doctor <app>` is enough to fix it.
- **Apps the hub has no profile for.** It starts them the way their help suggests; a profile in [`assets/profiles.toml`](assets/profiles.toml), tested against the real tool with and without folders, is better. An unverified one is marked `probe = true`. A new app goes in the two tables of apps in [TECHNICAL.md](TECHNICAL.md) too (a test checks).
- **AI clients the hub can't register with.** Say where the client keeps its MCP servers, and in what format. To add one: its entry in [`src/clients/table.rs`](src/clients/table.rs), where its file is in [`locations.rs`](src/clients/locations.rs), and its row in [TECHNICAL.md](TECHNICAL.md)'s table (a test checks).
- **The control panel in your language.** A language is one file: [The panel's language](TECHNICAL.md#the-panels-language) says how to write it.

## Building and checking

You need [Rust](https://rustup.rs) 1.89 or later. On Linux the panel also needs the window-system packages listed in [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

CI runs the first three on Windows, macOS and Linux, and checks once that `cargo fmt` would change nothing (`cargo fmt --check`); a pull request has to pass them all.

`cargo test` includes end-to-end tests ([`tests/e2e`](tests/e2e)): they run the real `crafthub`, its shared server and the bridge AI clients launch, against a stand-in engine, as a client would (a stand-in for Claude Code's `claude` too). Each test has its own hub folder, home folder and ports, and finds no app but the ones it puts there (`isolate` in [`tests/common`](tests/common/mod.rs), which the panel's tests use too), so your own setup, apps and AI clients are never touched. `cargo test --test e2e <name>` runs only the tests whose name contains `<name>`; a test that fails prints the server's log. [`scenarios.rs`](tests/e2e/scenarios.rs) has what the hub does day to day; the others, what it does when something is off: [`settings_cases.rs`](tests/e2e/settings_cases.rs) with the settings and the AI clients' files (one that can't be read, ports already taken, folders that aren't there, uninstalling), [`session_cases.rs`](tests/e2e/session_cases.rs) with sessions and servers (a token file cut short, a session that leaves mid-request or stops reading, lines that aren't JSON), [`bridge_cases.rs`](tests/e2e/bridge_cases.rs) with a chat whose server goes away, [`engine_cases.rs`](tests/e2e/engine_cases.rs) with an engine that stops, crashes or changes library under its sessions, and [`doctor_cases.rs`](tests/e2e/doctor_cases.rs) with what the diagnosis says of it all. A test waits for what it is about (a line in a log, a state, a message), never for a time: the computer that runs it may be busy. To check that a command started no server, a test asks `hub.server_started_on(port)` (a server of its hub answers there, or a log says one started there), never whether the port is free: any program on the computer may hold a port for an instant, and the suite fails on a check that does.

The control panel has tests of two kinds, in [`src/bin/crafthub-panel`](src/bin/crafthub-panel): the logic of what it shows ([`src/bin/crafthub-panel/model.rs`](src/bin/crafthub-panel/model.rs)), and tests that drive the real panel with made-up apps, frame by frame, with clicks and typing, and read it back through what it tells screen readers: the filters and the search change the list, a menu where several things can be picked stays open, a button asks for its action. One of them opens every demo scene at every width from 480 pixels, in English and in Italian, and fails when words or controls cover each other or reach past the window's edge. Another does the same for every window and menu, and also fails when one keeps changing size once it has found it: a row laid out right to left (`Layout::right_to_left`) goes inside `ui.horizontal`, because straight in a window's column it takes all the height left, and the window grows a pixel each frame. A new control needs a name screen readers can read (egui's `widget_info`, which its own widgets have), so a test can find it. `CRAFTHUB_PANEL_DEMO=<scene>` opens the panel on a scene to look at.

## Trying a change without touching your own setup

The hub edits your AI clients' settings, so point it somewhere else while you experiment:

```sh
export CRAFTHUB_HOME=/tmp/crafthub-test      # the hub's settings, token and logs
export CLAUDE_CONFIG_DIR=/tmp/claude-test    # where Claude Code keeps its settings
crafthub add figcraft --port 17805
```

To work on the control panel's look, `CRAFTHUB_PANEL_DEMO=main crafthub-panel` fills it with made-up apps instead of yours, and runs and saves nothing; the other scenes are listed, each with its name, in the `scenes!` of [`src/bin/crafthub-panel/demo.rs`](src/bin/crafthub-panel/demo.rs). A scene added there is one the tests open too, once `open_in` in `ui_tests.rs` says what it has open. `CRAFTHUB_LANG=it` shows it in Italian, `CRAFTHUB_PANEL_THEME=light` or `dark` in a theme, and `CRAFTHUB_PANEL_SCREENSHOT=<file.png>` saves a picture of it and closes, at the size `CRAFTHUB_PANEL_SIZE=800x500` gives and, with `CRAFTHUB_PANEL_DIAGNOSE=<app>`, with that app's diagnosis open. The panel's design is [`docs/mockups/panel-redesign.figcraft`](docs/mockups/panel-redesign.figcraft) (FigCraft, kept with Git LFS: install it before cloning), made by [`panel-redesign.py`](docs/mockups/panel-redesign.py), which says how; its pictures aren't kept.

In a fresh `CRAFTHUB_HOME` only Claude Code is enabled, and the other clients' real settings files are left alone unless you enable them. Use ports away from the defaults if your own servers are running. On Windows, run test servers from a copy of the build: a running `crafthub.exe` can't be overwritten by the next `cargo build`.

## Pull requests

Keep them small and about one thing, and say what you tested and on which system. Changes to how the hub edits other programs' settings files ([`src/clients`](src/clients), [`src/files.rs`](src/files.rs)) need tests.

Some mistakes are easy to make again, so there is one way to do each of these things:

- **Changing the settings** goes through `config::update`, which takes the lock, reads the file afresh and touches only the lines that change; changing an AI client's file through `clients::edit`, which does the same and puts nothing in a file it can't read.
- **Writing a file, taking a lock and running a program** go through [`src/files.rs`](src/files.rs), [`src/sync.rs`](src/sync.rs) (between threads) or [`src/lock.rs`](src/lock.rs) (between programs) and [`src/proc`](src/proc/mod.rs). [`clippy.toml`](clippy.toml) says why, and `cargo clippy` refuses the standard library's calls outside the tests.
- **What two of the hub's programs say to each other** is spelt once, in [`src/protocol.rs`](src/protocol.rs) and [`src/status.rs`](src/status.rs). A server of the previous version may still be running after an update: names can be added, not changed.
- **What can go wrong is a type, not a sentence**: the library returns what happened (`hub::ActionError`, `doctor::Found`, `control::CheckError`), the command line prints it, and the panel says it in its own words ([`words.rs`](src/bin/crafthub-panel/words.rs)), in its language. A new case doesn't compile until it has them. Only an error the panel never shows may be a sentence (`token::load`, `hub::all_on`).
- **A session is never left without an answer**: every request ends with one, or with the session's own cancellation, also when the engine or the server goes away meanwhile.

Text the control panel shows is written as `tr!("…")`, with the words to fill in named (`tr!("{name} is on.", name = app.name)`), or with a count in it as `trn!("1 app", "{n} apps", n)`, and needs its Italian line in [`assets/lang/it.toml`](assets/lang/it.toml): the tests check that every one has it, and that no language's file has a line nothing says any more.

For a security problem, don't open an issue: see [SECURITY.md](SECURITY.md).
