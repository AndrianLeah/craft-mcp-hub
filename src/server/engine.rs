//! A workspace's engine from start to stop: starting it and watching it come up, waiting for it,
//! stopping it when nobody uses it, restarting it, and what happens when it fails or exits.
//!
//! Its state and what is to become of it are in [`Engine`], under one lock. Whoever stops it says
//! what comes next there ([`Ending`]), as it stops taking requests; the engine loop, once the engine
//! has ended, does it ([`after_exit`]).

use super::*;

/// What comes after an engine that is being stopped on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    /// The next one at once: on another library, an updated program, or in the app's window.
    Restart,
    /// Nothing until a request needs it: nobody used it, or the session that did is done.
    Rest,
}

/// How an engine's run ended.
#[derive(Debug, Default)]
pub(super) struct Run {
    pub(super) why: String,
    /// It had got ready.
    pub(super) was_ready: bool,
    /// The library it had before its rest, when a request started it again on that.
    pub(super) reopening: Option<String>,
}

/// What the engine loop does once an engine has ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    /// Starts it again at once.
    Restart,
    /// Starts it again when a request needs it.
    Rest,
    /// Starts it again at once, with no library.
    WithoutLibrary,
    /// Starts it again after a pause that grows while it keeps failing.
    Backoff,
    /// Nothing more: the server is stopping, or the private workspace has ended.
    End,
}

/// What to do after an engine has ended: `ending` when it was stopped on purpose; `app_closed` when
/// it is a live server's and the desktop app is closed; `in_flight` requests were waiting for it.
pub(super) fn after_exit(over: bool, ending: Option<Ending>, app_closed: bool, run: &Run, in_flight: usize) -> Next {
    match ending {
        _ if over => Next::End,
        Some(Ending::Restart) => Next::Restart,
        Some(Ending::Rest) => Next::Rest,
        // A live server's engine ends when the desktop app is closed. That is the person's call, not
        // a failure: the app isn't opened again until a request needs it.
        None if app_closed => Next::Rest,
        // An engine that was working and exits with no request waiting (the app's updater closing
        // it, a crash between requests) starts again on the next request, not now: started again at
        // once, it would hold the app's files while the update replaces them.
        None if run.was_ready && in_flight == 0 => Next::Rest,
        // Another program, the desktop app most likely, opened the library while the engine rested.
        // Tried again and again it would keep every chat out, and take the library back the moment
        // the app closes. (Whoever changes the library has a way back of its own.)
        None if run.reopening.is_some() && !run.was_ready => Next::WithoutLibrary,
        // One that fails as it starts, or during a request.
        None => Next::Backoff,
    }
}

impl Workspace {
    /// The engine's command line, on the library it is to have open.
    fn engine_command(&self, library: Option<&String>) -> Vec<String> {
        let mut command = self.common.spec.engine.clone();
        if let Some(library) = library {
            command.push("--library".to_string());
            command.push(library.clone());
        }
        command
    }

    /// Keeps an engine running, or at rest until it is needed: see [`after_exit`].
    pub(super) fn engine_loop(self: Arc<Self>) {
        let mut failures: u32 = 0;
        // Whether a request started it, from its rest.
        let mut woken = false;
        // A live server's engine needs the desktop app, which may well be closed: it waits for a
        // request instead of starting with the server.
        if let Some(live) = &self.common.spec.live {
            self.rest_until_woken("", &format!("The engine starts when a request needs it, opening {} if it isn't open.", live.name));
        }
        while !self.ended() {
            let began = Instant::now();
            let run = self.run_engine(std::mem::take(&mut woken));
            let (ending, gone) = {
                let mut engine = lock(&self.engine);
                (engine.ending.take(), engine.gone.clone())
            };
            let closed = self.common.spec.live.as_ref().filter(|live| ending.is_none() && !self.ended() && app_closed(live));
            match after_exit(self.ended(), ending, closed.is_some(), &run, self.in_flight()) {
                Next::End => break,
                Next::Restart => {
                    failures = 0;
                    self.log("Restarting the engine");
                    // Requests it was asked before: they went with it.
                    self.drop_pending(if gone.is_empty() { "The engine is being restarted: send the request again" } else { &gone });
                }
                Next::Rest => {
                    failures = 0;
                    let (dropped, note) = match (ending, closed) {
                        (Some(_), _) => (
                            "The engine was stopped as this request reached it: send it again".to_string(),
                            "Engine stopped. It starts again on the next request.".to_string(),
                        ),
                        (None, Some(live)) => (
                            format!("{} was closed as this request reached it: send it again to open it", live.name),
                            format!("{} is not open: the engine waits for a request that needs it.", live.name),
                        ),
                        (None, None) => (
                            "The engine exited as this request reached it: send it again".to_string(),
                            "Nothing was waiting for the engine: it starts again on the next request.".to_string(),
                        ),
                    };
                    if ending.is_none() {
                        self.log(&run.why);
                        lock(&self.engine).last_error = run.why;
                    }
                    self.rest_until_woken(&dropped, &note);
                    woken = true;
                }
                Next::WithoutLibrary => {
                    self.log(&run.why);
                    self.go_without_library(&run.reopening.unwrap_or_default(), &run.why);
                }
                Next::Backoff => {
                    self.fail(&run.why);
                    failures = if began.elapsed() > Duration::from_secs(60) { 0 } else { failures + 1 };
                    // A library change cuts the wait short.
                    let pause = Duration::from_secs((1u64 << failures.min(5)).min(30));
                    let woken = lock(&self.wake);
                    let (mut woken, _) = self.wake_changed.wait_timeout_while(woken, pause, |woken| !*woken).unwrap_or_else(|p| p.into_inner());
                    *woken = false;
                }
            }
        }
    }

    /// The engine couldn't open the library it was to have: it is to have none from now on, unless a
    /// session has asked for another meanwhile.
    pub(super) fn go_without_library(&self, library: &str, why: &str) {
        let mut engine = lock(&self.engine);
        if engine.library.as_deref() != Some(library) {
            return;
        }
        engine.library = None;
        let gone = self.gone(&format!("was started again without the library {library}, which it could not open again ({why})"));
        engine.gone = format!("{gone} library_open opens the library again, once nothing else has it.");
        drop(engine);
        self.log(&format!("The library {library} could not be opened again: the engine starts with none"));
    }

    /// Stops the engine once nobody has used it for long enough (see [`IdleLimits`]).
    pub(super) fn idle_loop(self: Arc<Self>, limits: IdleLimits) {
        let tick = idle_tick(limits.shortest());
        while !self.ended() {
            let idle = self.idle_now(limits, &lock(&self.engine)).0;
            let pause = match idle {
                Idle::InUse => tick,
                Idle::NotYet(left) => left.min(tick),
                Idle::Stop => {
                    self.stop_idle_engine(limits);
                    tick
                }
            };
            thread::sleep(pause.max(Duration::from_millis(10)));
        }
    }

    /// Whether to stop the engine now, with the limit that applies and how many sessions are
    /// connected.
    fn idle_now(&self, limits: IdleLimits, engine: &Engine) -> (Idle, Option<Duration>, usize) {
        let sessions = self.sessions();
        // A private workspace nobody is in ends instead (`Server::retire_loop`).
        if self.is_private() && sessions == 0 {
            return (Idle::InUse, None, sessions);
        }
        let limit = if sessions == 0 { limits.alone } else { limits.quiet };
        (idle_decision(limit, engine.state, self.in_flight(), engine.last_activity.elapsed()), limit, sessions)
    }

    /// Stops the engine if it is still idle. The engine loop then waits for a request to start it
    /// again.
    fn stop_idle_engine(&self, limits: IdleLimits) {
        // Not while a library change or an update restarts it.
        let _one_at_a_time = lock(&self.switch_gate);
        let mut engine = lock(&self.engine);
        // Decided again: a session may have arrived meanwhile.
        let (Idle::Stop, Some(limit), sessions) = self.idle_now(limits, &engine) else { return };
        let span = timefmt::span(limit);
        let gone = self.gone(&format!("was stopped after {span} with no request, to free its memory and let the app be updated"));
        let running = self.begin_stop(&mut engine, Ending::Rest, gone);
        drop(engine);
        self.log(&match &self.common.spec.live {
            _ if sessions == 0 => format!("No session for {span}: stopping the engine to free its memory. The next request starts it again."),
            // Its documents are in the open app, which stays: the sessions have nothing to be told.
            Some(live) => format!(
                "No request for {span} from the {sessions} session(s) connected: detaching from {}, which stays open. The next request attaches again.",
                live.name
            ),
            None => format!(
                "No request for {span} from the {sessions} session(s) connected: stopping the engine to free its memory and let the app be updated. The next request starts it again."
            ),
        });
        self.finish_stop(running, EXIT_GRACE);
    }

    /// After the engine was stopped for being idle (or, for a live server, ended with the desktop
    /// app): waits until a request (or a library change) wakes it. `dropped` is what requests that
    /// reached it as it ended are told, `note` what the log says.
    pub(super) fn rest_until_woken(&self, dropped: &str, note: &str) {
        {
            let mut engine = lock(&self.engine);
            // Unless whoever ends the workspace, or asks for the next start, got here first.
            if engine.ending.is_none() && !self.ended() {
                engine.state = EngineState::Idle;
            }
            engine.pid = 0;
            engine.init = None;
        }
        self.engine_changed.notify_all();
        // Requests that reached it while it was exiting; there should be none.
        self.drop_pending(dropped);
        self.log(note);

        let woken = lock(&self.wake);
        let mut woken = self.wake_changed.wait_while(woken, |woken| !*woken && !self.ended()).unwrap_or_else(|p| p.into_inner());
        *woken = false;
        drop(woken);
        if self.ended() {
            return;
        }
        let first = {
            let engine = lock(&self.engine);
            engine.generation == 0
        };
        self.log(if first { "Starting the engine" } else { "Starting the engine again" });
    }

    /// Waits until the engine is ready, waking it when it was stopped for being idle. Gives up after
    /// `timeout`, and at once when the engine has failed. Returns it held, ready.
    pub(super) fn wait_ready(&self, timeout: Duration) -> Result<MutexGuard<'_, Engine>, String> {
        let deadline = Instant::now() + timeout;
        let mut engine = lock(&self.engine);
        // The start this wait asked for, by the engine's count of starts when it asked.
        let mut woken_at: Option<u64> = None;
        loop {
            match engine.state {
                EngineState::Ready => {
                    // Counted from now, not from before a cold start: the caller is about to use it.
                    engine.last_activity = Instant::now();
                    return Ok(engine);
                }
                EngineState::Failed | EngineState::Stopped => return Err(self.not_ready(&engine.last_error)),
                // A live server's engine that came back to rest has ended with the desktop app:
                // starting it again would only end it again.
                EngineState::Idle if self.common.spec.live.is_some() && woken_at.is_some_and(|asked| engine.generation > asked) => {
                    return Err(self.not_ready(&engine.last_error));
                }
                EngineState::Idle if self.common.spec.live.is_some() && woken_at.is_some() => {}
                EngineState::Idle => {
                    *lock(&self.wake) = true;
                    self.wake_changed.notify_all();
                    woken_at = Some(engine.generation);
                }
                // (Unknown is only ever read from another server.)
                EngineState::Starting | EngineState::Unknown => {}
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(self.not_ready(&engine.last_error));
            }
            let wait = (deadline - now).min(Duration::from_millis(200));
            engine = self.engine_changed.wait_timeout(engine, wait).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// Starts the engine and relays what it says until it exits. `woken`: a request started it.
    fn run_engine(self: &Arc<Self>, woken: bool) -> Run {
        let failed = |why: String| Run { why, ..Run::default() };
        let (command_line, reopening) = {
            let mut engine = lock(&self.engine);
            if self.ended() {
                return failed(engine.last_error.clone());
            }
            engine.state = EngineState::Starting;
            engine.started_at = timefmt::now_secs();
            if engine.generation > 0 && !woken {
                engine.restarts += 1;
            }
            engine.generation = self.common.starts.fetch_add(1, Ordering::SeqCst) + 1;
            engine.init = None;
            engine.stderr_tail.clear();
            // This start answers every wake and every restart asked for before it.
            *lock(&self.wake) = false;
            let restarted = engine.ending.take().is_some();
            (self.engine_command(engine.library.as_ref()), engine.library.clone().filter(|_| woken && !restarted))
        };
        if let Some(live) = self.common.spec.live.as_ref().filter(|live| live.window.is_some()) {
            self.without_window.store(!live.app_open(), Ordering::SeqCst);
        }
        *lock(&self.exit_note) = None;
        self.engine_changed.notify_all();

        let Some((program, args)) = command_line.split_first() else { return failed("No engine command".to_string()) };
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.envs(self.common.spec.env.iter().map(|(name, value)| (name, value)));
        if let Some(dir) = Path::new(program).parent().filter(|d| d.is_dir()) {
            command.current_dir(dir);
        }
        let mut child = match proc::Owned::spawn(proc::quiet(&mut command)) {
            Ok(child) => child,
            Err(e) => return failed(format!("{NO_PROGRAM} {program}: {e}")),
        };
        let pid = child.id();
        if !child.contained() {
            self.log("The engine could not be put in a job of its own: programs it starts may outlive it");
        }
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.child.stdin.take(), child.child.stdout.take(), child.child.stderr.take()) else {
            child.finish(Duration::ZERO);
            return failed("Could not open the engine's pipes".to_string());
        };
        // So that the next server ends it if this one dies without doing so (Unix).
        orphans::note(&self.common.spec.app, pid);
        self.log(&format!("Engine started (pid {pid}): {}", proc::display_command(&command_line)));
        let (to_engine, lines) = mpsc::channel::<Vec<u8>>();
        let generation = {
            let mut engine = lock(&self.engine);
            engine.pid = pid;
            let mut running = lock(&self.child);
            let child = running.insert(child);
            // A library change, or the end of a private workspace, that came while this engine was
            // being started found nothing to end: the engine was started for an older state of
            // things, so it goes at once and the engine loop starts the right one (or stops).
            if engine.ending.is_some() || self.ended() {
                child.end_tree();
            } else {
                *lock(&self.engine_in) = Some(to_engine);
            }
            engine.generation
        };
        let watched = self.clone();
        thread::spawn(move || watched.watch_exit(pid));
        let watched = self.clone();
        thread::spawn(move || watched.watch_start(generation, start_deadline()));
        thread::spawn(move || {
            for line in lines {
                if stdin.write_all(&line).is_err() {
                    break;
                }
            }
        });

        let (kept, logged) = (self.clone(), self.clone());
        let all_read = hear(
            stderr,
            move |line| {
                let mut engine = lock(&kept.engine);
                // What it left running may still speak when the next one has started.
                if engine.generation == generation {
                    engine.stderr_tail.push_back(clip(line, 500));
                    while engine.stderr_tail.len() > 20 {
                        engine.stderr_tail.pop_front();
                    }
                }
            },
            move |line| logged.log(&format!("[engine] {}", clip(line, 2000))),
        );

        self.send_to_engine(
            &json!({
                "jsonrpc": "2.0", "id": ENGINE_INIT_ID, "method": "initialize",
                "params": {
                    "protocolVersion": MCP_VERSION,
                    "capabilities": route::hub_capabilities(),
                    "clientInfo": { "name": "craft-mcp-hub", "version": VERSION }
                }
            })
            .to_string(),
        );

        let mut stdout = BufReader::new(stdout);
        while let Some(line) = read_line(&mut stdout) {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Value>(&line) {
                Ok(Value::Object(message)) => self.handle_engine_message(message, &line),
                _ => self.log(&format!("Not JSON from the engine: {}", clip(&line, 300))),
            }
        }

        // The engine closed its output: it has exited, or is about to. Requests wait for what comes
        // next.
        let was_ready = {
            let mut engine = lock(&self.engine);
            *lock(&self.engine_in) = None;
            let was_ready = engine.state == EngineState::Ready;
            if was_ready {
                engine.state = EngineState::Starting;
                engine.init = None;
                engine.gone = self.gone("exited on its own");
            }
            was_ready
        };
        self.engine_changed.notify_all();
        let code = self.finish_engine(EXIT_GRACE);
        orphans::forget(&self.common.spec.app, pid);
        if let Some(why) = lock(&self.exit_note).take() {
            return Run { why, was_ready, reopening };
        }
        // Why it ended is the last thing it said, which may still be on its way.
        let _ = all_read.recv_timeout(LAST_LINES);
        let tail: Vec<String> = lock(&self.engine).stderr_tail.iter().rev().take(2).rev().cloned().collect();
        let code = code.map_or("unknown".to_string(), |c| c.to_string());
        let why = if tail.is_empty() { format!("The engine exited (code {code})") } else { format!("The engine exited (code {code}): {}", tail.join(" ")) };
        Run { why, was_ready, reopening }
    }

    pub(super) fn send_to_engine(&self, line: &str) -> bool {
        lock(&self.engine_in).as_ref().is_some_and(|to_engine| to_engine.send(rpc::framed(line)).is_ok())
    }

    /// Gives the engine `grace` to exit, then ends it if it hasn't, and in every case what it
    /// started. It stays in `child` until all of that is done, so whoever ends it meanwhile (an idle
    /// stop, a shutdown) reaches it, and `child` empty means its whole tree has ended. Returns its
    /// exit code.
    pub(super) fn finish_engine(&self, grace: Duration) -> Option<i32> {
        let deadline = Instant::now() + grace;
        let code = loop {
            let exited = lock(&self.child).as_mut().map(|child| child.exited());
            match exited {
                Some(Some(code)) => break code,
                Some(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => break None,
            }
        };
        let mut guard = lock(&self.child);
        let Some(mut child) = guard.take() else { return code };
        child.end_tree();
        drop(guard);
        code.or_else(|| child.finish(Duration::ZERO))
    }

    /// Ends an engine that hasn't answered the hub's `initialize` within `deadline` (it hangs, or
    /// waits for a desktop app that doesn't answer): it is a failed start, so the usual pause and
    /// retry apply, and the idle stop and the server's exit aren't kept waiting by a start that
    /// never ends.
    pub(super) fn watch_start(&self, generation: u64, deadline: Duration) {
        let until = Instant::now() + deadline;
        loop {
            {
                let engine = lock(&self.engine);
                if engine.generation != generation || engine.state != EngineState::Starting || self.ended() {
                    return;
                }
            }
            if Instant::now() >= until {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let why = format!("The engine did not get ready within {}: it was ended", timefmt::span(deadline));
        let engine = lock(&self.engine);
        if engine.generation == generation && engine.state == EngineState::Starting {
            *lock(&self.exit_note) = Some(why);
            self.kill_engine();
        }
    }

    /// Notices the engine ending even while a program it started holds its output open (on
    /// Windows a program inherits the handles of the one that started it), so that a crash isn't
    /// taken for silence: what it left running is ended, which closes its output.
    pub(super) fn watch_exit(&self, pid: u32) {
        loop {
            thread::sleep(Duration::from_millis(100));
            let mut child = lock(&self.child);
            match child.as_mut() {
                Some(child) if child.id() == pid => {
                    if child.exited().is_some() {
                        child.end_tree();
                        return;
                    }
                }
                // Finished with already, or another engine by now.
                _ => return,
            }
        }
    }

    /// Ends the engine at once, with every program it started: it isn't one a session uses.
    pub(super) fn kill_engine(&self) {
        if let Some(child) = lock(&self.child).as_mut() {
            child.end_tree();
        }
    }

    /// Records that the engine failed, and answers everyone who was waiting on it.
    fn fail(&self, why: &str) {
        {
            let mut engine = lock(&self.engine);
            // Not over what whoever ends the workspace, or asks for the next start, says of it.
            if engine.state == EngineState::Starting && engine.ending.is_none() {
                engine.state = EngineState::Failed;
            }
            engine.last_error = why.to_string();
            engine.init = None;
        }
        self.engine_changed.notify_all();
        self.log(why);
        self.drop_pending(why);
    }

    /// Answers every request still waiting on the engine with an error, and withdraws what the
    /// engine asked the sessions.
    pub(super) fn drop_pending(&self, why: &str) {
        let dropped: Vec<Pending> = lock(&self.pending).drain().map(|(_, pending)| pending).collect();
        for pending in dropped {
            // It hears that the engine is gone now.
            if pending.work {
                self.let_go(&pending.client);
            }
            pending.client.send_value(&rpc::error(&pending.orig_id, rpc::FAILED, why));
        }
        // What the engine had asked the sessions is moot: nobody is left to take the answer.
        let moot: Vec<(u64, Asked)> = lock(&self.asked).drain().collect();
        for (n, asked) in moot {
            asked.client.send_value(&protocol::cancelled(&json!(n), &format!("The engine that asked stopped: {why}")));
        }
    }

    /// Stops the engine now, if it is running, as an idle stop does: the next request starts it
    /// again. `gone` is what the sessions that worked in it are told. Returns whether it was
    /// running.
    pub(super) fn stop_now(&self, why: &str, gone: String) -> bool {
        let _one_at_a_time = lock(&self.switch_gate);
        let mut engine = lock(&self.engine);
        if engine.state != EngineState::Ready {
            return false;
        }
        let running = self.begin_stop(&mut engine, Ending::Rest, gone);
        drop(engine);
        self.log(why);
        self.finish_stop(running, EXIT_GRACE);
        true
    }

    /// Asks the engine to exit, the way an MCP client does (by closing its input). From here on a
    /// request waits for the next one, or wakes it, so nothing is sent to one that is exiting.
    /// `gone` is what the sessions that worked in it are told. Returns its process id, if it runs,
    /// for [`Workspace::finish_stop`].
    fn begin_stop(&self, engine: &mut Engine, ending: Ending, gone: String) -> Option<u32> {
        engine.state = match ending {
            Ending::Restart => EngineState::Starting,
            Ending::Rest => EngineState::Idle,
        };
        engine.init = None;
        engine.ending = Some(ending);
        engine.gone = gone;
        // One left over from earlier must not start it again; a restart is one.
        *lock(&self.wake) = ending == Ending::Restart;
        self.wake_changed.notify_all();
        self.engine_changed.notify_all();
        self.close_input()
    }

    /// Closes the running engine's input. Its process id.
    fn close_input(&self) -> Option<u32> {
        *lock(&self.engine_in) = None;
        lock(&self.child).as_ref().map(|child| child.id())
    }

    /// Waits until an engine asked to exit has, for as long as `grace`, then ends it with every
    /// program it started.
    pub(super) fn finish_stop(&self, running: Option<u32>, grace: Duration) {
        let Some(running) = running else { return };
        // The engine loop takes the child once it has exited, and may have started the next one.
        let still_runs = |within: Duration| {
            let deadline = Instant::now() + within;
            loop {
                if lock(&self.child).as_ref().is_none_or(|child| child.id() != running) {
                    return false;
                }
                if Instant::now() >= deadline {
                    return true;
                }
                thread::sleep(Duration::from_millis(20));
            }
        };
        if still_runs(grace) {
            self.log(&format!("The engine did not exit within {}: ending it", timefmt::span(grace)));
            if let Some(child) = lock(&self.child).as_mut().filter(|child| child.id() == running) {
                child.end_tree();
            }
            still_runs(Duration::from_secs(2));
        }
    }

    /// Stops the engine for good. (`common.stopping` or `retired` is set already.) Returns its
    /// process id, if it runs, for [`Workspace::finish_stop`].
    pub(super) fn begin_end(&self) -> Option<u32> {
        let running = {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Stopped;
            engine.init = None;
            if engine.last_error.is_empty() {
                engine.last_error = "its server is stopping".to_string();
            }
            // Ends its rest, or cuts short a pause after a failed start.
            *lock(&self.wake) = true;
            self.close_input()
        };
        self.wake_changed.notify_all();
        self.engine_changed.notify_all();
        running
    }

    /// Whether to end this private workspace now (see [`retire_decision`]).
    pub(super) fn retire_now(&self, limit: Duration) -> Idle {
        let (sessions, in_flight) = (self.sessions(), self.in_flight());
        let engine = lock(&self.engine);
        retire_decision(limit, engine.state == EngineState::Starting, sessions, in_flight, engine.last_activity.elapsed())
    }

    /// Ends a private workspace's engine for good. The engine loop then stops.
    pub(super) fn retire(self: &Arc<Self>, why: &str) {
        self.retired.store(true, Ordering::SeqCst);
        lock(&self.engine).last_error = why.to_string();
        self.log(why);
        self.finish_stop(self.begin_end(), EXIT_GRACE);
        self.drop_pending(why);
        lock(&self.common.retiring).retain(|retiring| !Arc::ptr_eq(retiring, self));
    }

    pub(super) fn not_ready(&self, last_error: &str) -> String {
        let why = if last_error.is_empty() { "it is still starting" } else { last_error };
        format!("The {} engine is not ready: {why}", self.common.spec.app)
    }

    /// Stops the engine and waits until it is started again. `gone` is what the sessions that
    /// worked in it are told.
    pub(super) fn restart_engine(&self, gone: String) -> Result<(), String> {
        let (before, running) = {
            let mut engine = lock(&self.engine);
            if engine.state == EngineState::Stopped {
                return Err(engine.last_error.clone());
            }
            (engine.generation, self.begin_stop(&mut engine, Ending::Restart, gone))
        };
        self.finish_stop(running, EXIT_GRACE);

        let deadline = Instant::now() + Duration::from_secs(90);
        let mut engine = lock(&self.engine);
        loop {
            match engine.state {
                EngineState::Ready if engine.generation > before => return Ok(()),
                EngineState::Failed if engine.generation > before => return Err(engine.last_error.clone()),
                // At rest again since: a live server's, because the desktop app is closed, or one
                // that got ready and was stopped. The next start is the new one.
                EngineState::Idle if engine.generation > before => return Ok(()),
                EngineState::Stopped => return Err(engine.last_error.clone()),
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err("the engine did not restart within 90 seconds".to_string());
            }
            engine = self.engine_changed.wait_timeout(engine, Duration::from_millis(100)).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
}

/// Reads what an engine says until its end, which closes the channel returned. Each line goes to
/// `keep` as it comes, and to `log`, which may take its time: why an engine ended is the last thing
/// it says, and whoever waits for it doesn't wait for the disk.
fn hear(said: impl Read + Send + 'static, keep: impl Fn(&str) + Send + 'static, log: impl Fn(&str) + Send + 'static) -> mpsc::Receiver<()> {
    let (reading, all_read) = mpsc::channel();
    // An engine that says more than the log can take waits for it, once it is this far ahead.
    let (to_log, lines) = mpsc::sync_channel::<String>(1024);
    thread::spawn(move || lines.iter().for_each(|line| log(&line)));
    thread::spawn(move || {
        let _reading: mpsc::Sender<()> = reading;
        let mut said = BufReader::new(said);
        while let Some(line) = read_line(&mut said) {
            if !line.trim().is_empty() {
                keep(&line);
                let _ = to_log.send(line);
            }
        }
    });
    all_read
}

#[cfg(test)]
mod tests {
    use super::testing::{spec, Stage};
    use super::*;

    /// Its last lines were still behind those being written when the hub said why it had ended.
    #[test]
    fn what_an_engine_says_last_is_kept_before_a_slow_log_has_it() {
        let said: String = (1..=400).map(|n| format!("thing {n}\n\n")).collect();
        let (kept, logged) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let (keep, log) = (kept.clone(), logged.clone());
        let slow = move |line: &str| {
            thread::sleep(Duration::from_millis(20));
            lock(&log).push(line.to_string());
        };
        let all_read = hear(std::io::Cursor::new(said), move |line| lock(&keep).push(line.to_string()), slow);
        assert_eq!(all_read.recv_timeout(Duration::from_secs(4)), Err(mpsc::RecvTimeoutError::Disconnected), "it has read to the end");
        let kept = lock(&kept).clone();
        assert_eq!((kept.len(), kept.last().map(String::as_str)), (400, Some("thing 400")));
        assert!(lock(&logged).len() < 400, "the log takes 8 seconds");
    }

    fn run(was_ready: bool, reopening: bool) -> Run {
        Run { why: "The engine exited (code 3)".to_string(), was_ready, reopening: reopening.then(|| "Spain".to_string()) }
    }

    #[test]
    fn an_engine_stopped_on_purpose_does_what_it_was_stopped_for() {
        for (was_ready, reopening, in_flight, app_closed) in
            [(true, false, 0, false), (true, false, 2, false), (false, true, 1, false), (false, false, 1, false), (true, false, 0, true)]
        {
            let run = run(was_ready, reopening);
            assert_eq!(after_exit(false, Some(Ending::Restart), app_closed, &run, in_flight), Next::Restart);
            assert_eq!(after_exit(false, Some(Ending::Rest), app_closed, &run, in_flight), Next::Rest);
            // Unless its server is stopping, or its workspace has ended: that is the end, whatever
            // else was asked.
            for ending in [None, Some(Ending::Restart), Some(Ending::Rest)] {
                assert_eq!(after_exit(true, ending, app_closed, &run, in_flight), Next::End);
            }
        }
    }

    #[test]
    fn an_engine_that_exits_by_itself_with_nothing_asked_of_it_waits_for_the_next_request() {
        assert_eq!(after_exit(false, None, false, &run(true, false), 0), Next::Rest);
        assert_eq!(after_exit(false, None, false, &run(true, true), 0), Next::Rest);
        // One that fails during a request, or before it is ready, is started again by the server.
        assert_eq!(after_exit(false, None, false, &run(true, true), 1), Next::Backoff);
        assert_eq!(after_exit(false, None, false, &run(false, false), 0), Next::Backoff);
        assert_eq!(after_exit(false, None, false, &run(false, false), 3), Next::Backoff);
    }

    #[test]
    fn a_library_that_does_not_open_again_is_left_only_when_a_request_started_the_engine() {
        for in_flight in [0, 2] {
            assert_eq!(after_exit(false, None, false, &run(false, true), in_flight), Next::WithoutLibrary);
            assert_eq!(after_exit(false, None, false, &run(false, false), in_flight), Next::Backoff);
        }
    }

    /// Whoever waits for an engine as its server stops is told that, not that it is still starting.
    #[test]
    fn an_engine_whose_server_stops_is_said_to_be_ending() {
        let stage = Stage::new(spec(false, false));
        stage.workspace.begin_end();
        let why = stage.workspace.wait_ready(Duration::from_secs(5)).err().map(|why| why.to_string());
        assert_eq!(why.as_deref(), Some("The figcraft engine is not ready: its server is stopping"));
    }

    /// The engine is told to open another library just as it turns out that it can't open the one it
    /// had: the other one stays asked for.
    #[test]
    fn the_library_a_session_asks_for_is_not_the_one_left() {
        let stage = Stage::new(spec(true, false));
        let library = |stage: &Stage| lock(&stage.workspace.engine).library.clone();
        stage.engine(|engine| engine.library = Some("Vienna".to_string()));
        stage.workspace.go_without_library("Spain", "already open");
        assert_eq!(library(&stage).as_deref(), Some("Vienna"));
        stage.workspace.go_without_library("Vienna", "already open");
        assert_eq!(library(&stage), None);
        assert!(lock(&stage.workspace.engine).gone.contains("without the library Vienna, which it could not open again (already open)"));
    }

    #[test]
    fn a_live_servers_engine_rests_once_its_app_is_closed() {
        for (was_ready, in_flight) in [(true, 0), (true, 1), (false, 0), (false, 1)] {
            assert_eq!(after_exit(false, None, true, &run(was_ready, false), in_flight), Next::Rest);
        }
    }
}
