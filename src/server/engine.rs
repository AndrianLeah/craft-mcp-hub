//! A workspace's engine from start to stop: starting it and watching it come up, waiting for it,
//! stopping it when nobody uses it, restarting it, and what happens when it fails or exits.

use super::*;

impl Workspace {
    pub(super) fn engine_command(&self) -> Vec<String> {
        let mut command = self.common.spec.engine.clone();
        if let Some(library) = &lock(&self.engine).library {
            command.push("--library".to_string());
            command.push(library.clone());
        }
        command
    }

    /// Keeps an engine running: restarts it when it exits, backing off while it keeps failing. One
    /// stopped for being idle, or that exits with no request waiting, waits, without counting as a
    /// failure, until something wakes it.
    pub(super) fn engine_loop(self: Arc<Self>) {
        let mut failures: u32 = 0;
        // A live server's engine needs the desktop app, which may well be closed: it waits for a
        // request instead of starting with the server.
        if let Some(live) = &self.common.spec.live {
            self.rest_until_woken("", &format!("The engine starts when a request needs it, opening {} if it isn't open.", live.name));
        }
        while !self.ended() {
            // Any start satisfies a library change asked for before it.
            self.switching.store(false, Ordering::SeqCst);
            let began = Instant::now();
            let ended = self.run_engine();
            let was_ready = matches!(lock(&self.engine).state, EngineState::Ready);
            if self.ended() {
                break;
            }
            if self.switching.load(Ordering::Relaxed) {
                self.fail("Restarting the engine", EngineState::Starting);
                failures = 0;
                continue;
            }
            if self.idling.swap(false, Ordering::SeqCst) {
                failures = 0;
                self.rest_until_woken(
                    "The engine was stopped for being idle as this request reached it: send it again",
                    "Engine stopped. It starts again on the next request.",
                );
                continue;
            }
            // A live server's engine ends when the desktop app is closed. That is the person's
            // call, not a failure: the app isn't opened again until a request needs it.
            if let Some(live) = self.common.spec.live.as_ref().filter(|live| app_closed(live)) {
                failures = 0;
                lock(&self.engine).last_error = ended.clone();
                self.log(&ended);
                self.rest_until_woken(
                    &format!("{} was closed as this request reached it: send it again to open it", live.name),
                    &format!("{} is not open: the engine waits for a request that needs it.", live.name),
                );
                continue;
            }
            // Not for a live server's, whose sessions' documents are in the open app.
            if was_ready && self.common.spec.live.is_none() {
                lock(&self.engine).gone = self.gone("exited on its own");
            }
            // An engine that was working and exits with no request waiting (the app's updater
            // closing it, a crash between requests) starts again on the next request, not now:
            // started again at once, it would hold the app's files while the update replaces them.
            // One that fails as it starts, or during a request, is restarted as before.
            if was_ready && self.in_flight() == 0 {
                failures = 0;
                lock(&self.engine).last_error = ended.clone();
                self.log(&ended);
                self.rest_until_woken(
                    "The engine exited as this request reached it: send it again",
                    "Nothing was waiting for the engine: it starts again on the next request.",
                );
                continue;
            }
            self.fail(&ended, EngineState::Failed);
            failures = if began.elapsed() > Duration::from_secs(60) { 0 } else { failures + 1 };
            // A library change cuts the wait short.
            let pause = Duration::from_secs((1u64 << failures.min(5)).min(30));
            let woken = lock(&self.wake);
            let (mut woken, _) = self.wake_changed.wait_timeout_while(woken, pause, |woken| !*woken).unwrap_or_else(|p| p.into_inner());
            *woken = false;
        }
    }

    /// Stops the engine once nobody has used it for long enough (see [`IdleLimits`]).
    pub(super) fn idle_loop(self: Arc<Self>, limits: IdleLimits) {
        let tick = idle_tick(limits.shortest());
        while !self.ended() {
            let pause = match self.idle_now(limits).0 {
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

    /// Whether to stop the engine now, with the limit that applies and the sessions connected.
    pub(super) fn idle_now(&self, limits: IdleLimits) -> (Idle, Option<Duration>, Vec<Arc<Client>>) {
        let members = self.members();
        let in_flight = self.in_flight();
        // A private workspace nobody is in ends instead (`Server::retire_loop`).
        if self.is_private() && members.is_empty() {
            return (Idle::InUse, None, members);
        }
        let limit = if members.is_empty() { limits.alone } else { limits.quiet };
        let switching = self.switching.load(Ordering::Relaxed);
        let engine = lock(&self.engine);
        (idle_decision(limit, engine.state, in_flight, switching, engine.last_activity.elapsed()), limit, members)
    }

    /// Asks the engine to exit, the way an MCP client does (by closing its input), and ends it if
    /// it doesn't, with what it started. The engine loop then waits for a request to start it
    /// again.
    pub(super) fn stop_idle_engine(&self, limits: IdleLimits) {
        // Not while a library change or an update restarts it.
        let _one_at_a_time = lock(&self.switch_gate);
        // Decided again: a session may have arrived meanwhile.
        let (decision, limit, members) = self.idle_now(limits);
        let (Idle::Stop, Some(limit)) = (decision, limit) else { return };
        let span = timefmt::span(limit);
        let gone = self.gone(&format!("was stopped after {span} with no request, to free its memory and let the app be updated"));
        let Some(generation) = self.begin_stop(gone) else { return };
        if members.is_empty() {
            self.log(&format!("No session for {span}: stopping the engine to free its memory. The next request starts it again."));
        } else if let Some(live) = &self.common.spec.live {
            // Its documents are in the open app, which stays: the sessions have nothing to be told.
            self.log(&format!(
                "No request for {span} from the {} session(s) connected: detaching from {}, which stays open. The next request attaches again.",
                members.len(),
                live.name
            ));
        } else {
            self.log(&format!(
                "No request for {span} from the {} session(s) connected: stopping the engine to free its memory and let the app be updated. The next request starts it again.",
                members.len()
            ));
        }
        self.finish_stop(generation);
    }

    /// After the engine was stopped for being idle (or, for a live server, ended with the desktop
    /// app): waits until a request (or a library change) wakes it. `dropped` is what requests that
    /// reached it as it ended are told, `note` what the log says.
    pub(super) fn rest_until_woken(&self, dropped: &str, note: &str) {
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Idle;
            engine.pid = 0;
            engine.init = None;
        }
        *lock(&self.engine_in) = None;
        self.engine_changed.notify_all();
        // Requests that reached it while it was exiting; there should be none.
        self.drop_pending(dropped);
        self.log(note);

        let woken = lock(&self.wake);
        let mut woken =
            self.wake_changed.wait_while(woken, |woken| !*woken && !self.common.stopping.load(Ordering::Relaxed)).unwrap_or_else(|p| p.into_inner());
        *woken = false;
        drop(woken);
        let first = {
            let mut engine = lock(&self.engine);
            engine.wakeups += 1;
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

    /// Starts the engine and relays what it says until it exits. Returns why it ended.
    pub(super) fn run_engine(self: &Arc<Self>) -> String {
        let command_line = self.engine_command();
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Starting;
            engine.started_at = timefmt::now_secs();
            engine.generation += 1;
            engine.init = None;
            engine.stderr_tail.clear();
            // This start answers every wake asked for before it.
            *lock(&self.wake) = false;
            self.idling.store(false, Ordering::SeqCst);
        }
        if let Some(live) = self.common.spec.live.as_ref().filter(|live| live.window.is_some()) {
            self.without_window.store(!live.app_open(), Ordering::SeqCst);
        }
        *lock(&self.exit_note) = None;
        self.engine_changed.notify_all();

        let Some((program, args)) = command_line.split_first() else { return "No engine command".to_string() };
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.envs(self.common.spec.env.iter().map(|(name, value)| (name, value)));
        if let Some(dir) = Path::new(program).parent().filter(|d| d.is_dir()) {
            command.current_dir(dir);
        }
        let mut child = match proc::Owned::spawn(proc::quiet(&mut command)) {
            Ok(child) => child,
            Err(e) => return format!("{NO_PROGRAM} {program}: {e}"),
        };
        let pid = child.id();
        if !child.contained() {
            self.log("The engine could not be put in a job of its own: programs it starts may outlive it");
        }
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.child.stdin.take(), child.child.stdout.take(), child.child.stderr.take()) else {
            child.finish(Duration::ZERO);
            return "Could not open the engine's pipes".to_string();
        };
        // So that the next server ends it if this one dies without doing so (Unix).
        orphans::note(&self.common.spec.app, pid, program);
        lock(&self.engine).pid = pid;
        self.log(&format!("Engine started (pid {pid}): {}", proc::display_command(&command_line)));
        *lock(&self.child) = Some(child);
        // A library change, or the end of a private workspace, that came while this engine was
        // being started found nothing to end: the engine was started for an older state of things,
        // so it goes at once and the engine loop starts the right one (or stops).
        if self.switching.load(Ordering::SeqCst) || self.ended() {
            self.kill_engine();
        }
        let watched = self.clone();
        thread::spawn(move || watched.watch_exit(pid));
        let generation = lock(&self.engine).generation;
        let watched = self.clone();
        thread::spawn(move || watched.watch_start(generation, start_deadline()));

        let (to_engine, lines) = mpsc::channel::<Vec<u8>>();
        *lock(&self.engine_in) = Some(to_engine);
        thread::spawn(move || {
            for line in lines {
                if stdin.write_all(&line).is_err() {
                    break;
                }
            }
        });

        let shared = self.clone();
        thread::spawn(move || {
            let mut stderr = BufReader::new(stderr);
            while let Some(line) = read_line(&mut stderr) {
                if line.trim().is_empty() {
                    continue;
                }
                shared.log(&format!("[engine] {}", clip(&line, 2000)));
                let mut engine = lock(&shared.engine);
                engine.stderr_tail.push_back(clip(&line, 500));
                while engine.stderr_tail.len() > 20 {
                    engine.stderr_tail.pop_front();
                }
            }
        });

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

        // The engine closed its output: it has exited, or is about to.
        *lock(&self.engine_in) = None;
        let code = self.finish_engine(EXIT_GRACE);
        orphans::forget(&self.common.spec.app, pid);
        if let Some(note) = lock(&self.exit_note).take() {
            return note;
        }
        let tail: Vec<String> = lock(&self.engine).stderr_tail.iter().rev().take(2).rev().cloned().collect();
        let code = code.map_or("unknown".to_string(), |c| c.to_string());
        if tail.is_empty() {
            format!("The engine exited (code {code})")
        } else {
            format!("The engine exited (code {code}): {}", tail.join(" "))
        }
    }

    pub(super) fn send_to_engine(&self, line: &str) -> bool {
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        lock(&self.engine_in).as_ref().is_some_and(|to_engine| to_engine.send(data).is_ok())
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

    /// Ends the engine at once, with every program it started.
    pub(super) fn kill_engine(&self) {
        if let Some(child) = lock(&self.child).as_mut() {
            child.end_tree();
        }
    }

    /// Records that the engine is gone and answers everyone who was waiting on it.
    pub(super) fn fail(&self, why: &str, next: EngineState) {
        {
            let mut engine = lock(&self.engine);
            engine.state = next;
            engine.last_error = why.to_string();
            engine.init = None;
        }
        *lock(&self.engine_in) = None;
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
                pending.client.let_go(&self.name);
            }
            pending.client.send_value(&rpc::error(&pending.orig_id, rpc::FAILED, why));
        }
        // What the engine had asked the sessions is moot: nobody is left to take the answer.
        let moot: Vec<(u64, Asked)> = lock(&self.asked).drain().collect();
        for (n, asked) in moot {
            asked.client.send_value(&json!({
                "jsonrpc": "2.0", "method": "notifications/cancelled",
                "params": { "requestId": n, "reason": format!("The engine that asked stopped: {why}") }
            }));
        }
    }

    /// Stops the engine now, if it is running, as an idle stop does: the next request starts it
    /// again. `gone` is what the sessions that worked in it are told. Returns whether it was
    /// running.
    pub(super) fn stop_now(&self, why: &str, gone: String) -> bool {
        let _one_at_a_time = lock(&self.switch_gate);
        let Some(generation) = self.begin_stop(gone) else { return false };
        self.log(why);
        self.finish_stop(generation);
        true
    }

    /// Marks a ready engine as stopped: from here on a request finds it idle and wakes it, so
    /// nothing is sent to the engine that is exiting. Its generation, or `None` if it isn't ready.
    fn begin_stop(&self, gone: String) -> Option<u64> {
        let generation = {
            let mut engine = lock(&self.engine);
            if engine.state != EngineState::Ready {
                return None;
            }
            engine.state = EngineState::Idle;
            engine.init = None;
            engine.gone = gone;
            // A wake left over from earlier must not start it again.
            *lock(&self.wake) = false;
            self.idling.store(true, Ordering::SeqCst);
            engine.generation
        };
        self.engine_changed.notify_all();
        Some(generation)
    }

    /// Asks the engine to exit, the way an MCP client does (by closing its input), and ends it,
    /// with what it started, if it doesn't.
    fn finish_stop(&self, generation: u64) {
        *lock(&self.engine_in) = None;
        let deadline = Instant::now() + EXIT_GRACE;
        loop {
            // The engine loop takes the child once it has exited, and a request may already have
            // started the next engine.
            let taken = lock(&self.child).is_none();
            if taken || lock(&self.engine).generation != generation {
                return;
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // Held while ending it, so no newer engine can start in between and be ended instead.
        let engine = lock(&self.engine);
        if engine.generation == generation {
            self.log(&format!("The engine did not exit within {}: ending it", timefmt::span(EXIT_GRACE)));
            self.kill_engine();
        }
    }

    /// Whether to end this private workspace now (see [`retire_decision`]).
    pub(super) fn retire_now(&self, limit: Duration) -> Idle {
        let (sessions, in_flight) = (self.sessions(), self.in_flight());
        let engine = lock(&self.engine);
        retire_decision(limit, engine.state == EngineState::Starting, sessions, in_flight, engine.last_activity.elapsed())
    }

    /// Ends a private workspace's engine for good: asks it to exit, the way an MCP client does (by
    /// closing its input), and ends it if it doesn't. The engine loop then stops.
    pub(super) fn retire(&self, why: &str) {
        self.retired.store(true, Ordering::SeqCst);
        {
            let mut engine = lock(&self.engine);
            engine.state = EngineState::Stopped;
            engine.last_error = why.to_string();
            engine.init = None;
        }
        self.engine_changed.notify_all();
        // Cuts short a pause after a failed start.
        *lock(&self.wake) = true;
        self.wake_changed.notify_all();
        self.log(why);
        *lock(&self.engine_in) = None;
        let deadline = Instant::now() + EXIT_GRACE;
        while lock(&self.child).is_some() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if lock(&self.child).is_some() {
            self.log(&format!("The engine did not exit within {}: ending it", timefmt::span(EXIT_GRACE)));
            self.kill_engine();
        }
        self.drop_pending(why);
    }

    pub(super) fn not_ready(&self, last_error: &str) -> String {
        let why = if last_error.is_empty() { "it is still starting" } else { last_error };
        format!("The {} engine is not ready: {why}", self.common.spec.app)
    }

    /// Ends the engine and waits until it is started again. `gone` is what the sessions that worked
    /// in it are told.
    pub(super) fn restart_engine(&self, gone: String) -> Result<(), String> {
        let before = {
            let mut engine = lock(&self.engine);
            engine.gone = gone;
            engine.generation
        };
        self.switching.store(true, Ordering::SeqCst);
        self.kill_engine();
        *lock(&self.wake) = true;
        self.wake_changed.notify_all();

        let deadline = Instant::now() + Duration::from_secs(90);
        let mut engine = lock(&self.engine);
        loop {
            if engine.generation > before {
                match engine.state {
                    EngineState::Ready => return Ok(()),
                    EngineState::Failed => return Err(engine.last_error.clone()),
                    // A live server's engine, at rest because the desktop app is closed: the next
                    // start is the new one.
                    EngineState::Idle if self.common.spec.live.is_some() => return Ok(()),
                    _ => {}
                }
            }
            if Instant::now() >= deadline {
                return Err("the engine did not restart within 90 seconds".to_string());
            }
            engine = self.engine_changed.wait_timeout(engine, Duration::from_millis(100)).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
}
