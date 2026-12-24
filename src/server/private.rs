//! Private workspaces: a session that asks to work apart gets an engine of its own, which other
//! sessions can join by name, and which ends some time after its last session left.

use super::*;

/// How long whoever asks for a private engine waits for it: as long as it may take to get ready,
/// and to be ended for not doing so. Given up on earlier it would be ended all the same, and start
/// from nothing the next time.
fn private_start() -> Duration {
    start_deadline() + EXIT_GRACE
}

impl Server {
    /// Why a live server has no workspaces, for a session that asks for one all the same.
    fn has_workspaces(&self) -> Result<(), String> {
        match &self.common.spec.live {
            Some(live) => Err(format!(
                "{} (live) drives the one window on screen, so it has no private engines: use the windowless `{}` server for separate work.",
                live.name, live.base
            )),
            None => Ok(()),
        }
    }

    /// `workspace_list`.
    pub(super) fn call_workspace_list(&self, client: &Client) -> Result<String, String> {
        self.has_workspaces()?;
        let current = lock(&client.workspace).clone();
        let about = |workspace: &Arc<Workspace>| {
            let sessions = workspace.sessions();
            let engine = lock(&workspace.engine);
            json!({
                "name": workspace.name, "state": engine.state, "pid": engine.pid, "startedAt": engine.started_at,
                "sessions": sessions, "library": engine.library,
            })
        };
        let workspaces: Vec<Value> = self.workspaces().iter().map(about).collect();
        Ok(json!({ "current": current, "workspaces": workspaces }).to_string())
    }

    /// `workspace_open`: a new private workspace, or the open one named. `id` is the request's: a
    /// session that has given up on it, or gone, while the engine started stays where it is, as it
    /// won't hear that it has moved.
    pub(super) fn call_workspace_open(&self, client: &Arc<Client>, id: &Value, arguments: &Value) -> Result<String, String> {
        self.has_workspaces()?;
        let (to, new) = match arguments.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()) {
            Some(SHARED) => (self.shared.clone(), false),
            Some(name) => (self.find_workspace(client, name)?, false),
            None => (self.open_workspace(client)?, true),
        };
        if !client.holds(id) {
            if new {
                self.end_workspace_now(&to);
            }
            return Err("The session had given up on this before the engine was ready".to_string());
        }
        self.move_to(client, &to)
    }

    /// `workspace_leave`.
    pub(super) fn call_workspace_leave(&self, client: &Arc<Client>) -> Result<String, String> {
        self.has_workspaces()?;
        self.move_to(client, &self.shared)
    }

    /// A new private workspace for the session, once its engine is ready.
    fn open_workspace(&self, client: &Client) -> Result<Arc<Workspace>, String> {
        self.start_workspace(None, client).map(|(workspace, _)| workspace).map_err(|why| {
            let current = lock(&client.workspace).clone();
            format!("The private engine did not start: {why}. This session is still on `{current}`.")
        })
    }

    /// The private workspace `name`, started if it isn't open (with a new name when `None`), once
    /// its engine is ready; and whether it was started now. On failure, why its engine did not
    /// start; a workspace started for it is gone then.
    fn start_workspace(&self, name: Option<&str>, by: &Client) -> Result<(Arc<Workspace>, bool), String> {
        let (workspace, started) = {
            // Looked for and added under one lock: two sessions rejoining the same workspace after
            // a restart start it once.
            let mut private = lock(&self.private);
            match name.and_then(|name| private.get(name).cloned()) {
                Some(open) => (open, false),
                None => {
                    let name = name.map_or_else(|| self.fresh_name(&private), str::to_string);
                    let workspace = Arc::new(Workspace::new(self.common.clone(), &name, EngineState::Starting));
                    private.insert(name, workspace.clone());
                    (workspace, true)
                }
            }
        };
        if started {
            self.keep_last_workspace();
            workspace.log(&format!("Private workspace opened for session {} ({})", by.id, lock(&by.name)));
            let engine = workspace.clone();
            thread::spawn(move || engine.engine_loop());
            let limits = IdleLimits { alone: None, quiet: self.common.spec.quiet_stop };
            if limits.any() {
                let watcher = workspace.clone();
                thread::spawn(move || watcher.idle_loop(limits));
            }
        }
        if workspace.wait_ready(private_start()).is_ok() {
            return Ok((workspace, started));
        }
        let why = lock(&workspace.engine).last_error.clone();
        let why = if why.is_empty() { format!("it was not ready within {}", timefmt::span(private_start())) } else { why };
        let mut private = lock(&self.private);
        let open = private.get(&workspace.name).is_some_and(|open| Arc::ptr_eq(open, &workspace));
        // Unless another session has found it ready since.
        if started && open && workspace.sessions() == 0 {
            self.take_out(&mut private, &workspace, "The private engine did not start: ending its workspace".to_string());
        }
        Err(why)
    }

    /// The next name no workspace has had since the server started: after a restart, sessions put
    /// back in theirs may hold some.
    fn fresh_name(&self, private: &BTreeMap<String, Arc<Workspace>>) -> String {
        let ended = lock(&self.ended);
        loop {
            let name = format!("w{}", self.last_workspace.fetch_add(1, Ordering::SeqCst) + 1);
            if !private.contains_key(&name) && !ended.iter().any(|(gone, _)| *gone == name) {
                return name;
            }
        }
    }

    /// Keeps the number of the last new workspace, before any session is in it: after a restart a
    /// new one can't take the name of one a session's bridge is about to put it back in. (Without
    /// the workspaces held, which every message needs: the disk may take its time.)
    fn keep_last_workspace(&self) {
        let _one_at_a_time = lock(&self.counter_gate);
        let number = self.last_workspace.load(Ordering::SeqCst);
        let _ = files::write_atomic(&workspace_counter(&self.common.spec.app), number.to_string().as_bytes());
    }

    /// After its connection was lost, the bridge puts its session back where it was: in its private
    /// workspace, so it can't fall onto the shared engine unnoticed, or on the shared engine it had
    /// worked in. On another server than the one that had its documents, which `instance` names (see
    /// [`Workspace::place`]), the workspace starts again empty, and the session's next tool call says
    /// so. (A bridge from before it named one says so in every case.) On the same one it stands where
    /// it stood, on the engine it worked on. Answers with the workspace the session is in now.
    pub(super) fn rejoin(&self, client: &Arc<Client>, params: Option<&Value>) -> Value {
        // Or another session, letting go of the engine meanwhile, would take it for nobody's.
        client.once_welcome();
        let said = |key: &str| params.and_then(|params| params.get(key)).and_then(Value::as_str);
        let name = said("name").unwrap_or(SHARED);
        let known = name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let instance = said("instance").map(|said| said.split_once('.').unwrap_or((said, "")));
        if let Some(ours) = self.common.instance.as_deref().filter(|_| known) {
            let same_server = instance.is_some_and(|(server, _)| server == ours);
            let start = instance.filter(|_| same_server).and_then(|(_, start)| start.parse().ok());
            if name != SHARED {
                self.rejoin_private(client, name, same_server, start);
            } else if let Some(start) = start {
                client.back_at_work(SHARED, start);
            } else if instance.is_some() && !same_server {
                let app = &self.common.spec.app;
                client.lost(SHARED, format!("The {app} server restarted: the documents that were open in its engine are gone. Send the call again to go on."));
            }
        }
        let workspace = self.workspace_of(client);
        let mut now = json!({ "workspace": workspace.name });
        if let Some(ours) = &self.common.instance {
            now["instance"] = workspace.place(client).get("instance").cloned().unwrap_or_else(|| json!(ours));
        }
        now
    }

    /// `same_server`: the session was in the workspace on this server, with something on this
    /// `start` of its engine.
    fn rejoin_private(&self, client: &Arc<Client>, name: &str, same_server: bool, start: Option<u64>) {
        let app = &self.common.spec.app;
        // (It isn't moved when the workspace ends just then.)
        let put_back = self.start_workspace(Some(name), client).and_then(|(workspace, started)| self.move_to(client, &workspace).map(|_| started));
        match put_back {
            Ok(started) => {
                let happened = match (same_server, started) {
                    (true, false) => {
                        if let Some(start) = start {
                            client.back_at_work(name, start);
                        }
                        return;
                    }
                    (true, true) => format!("Workspace `{name}` had ended, as no session was in it, and"),
                    (false, _) => format!("The {app} server restarted, and workspace `{name}`"),
                };
                client.lost(name, format!("{happened} came back empty: the documents open in it are gone. Send the call again to go on."));
            }
            Err(why) if same_server => {
                client.lost(SHARED, format!("Workspace `{name}` has no engine running: {why}. This session is on the shared engine now."));
            }
            Err(why) => client.lost(
                SHARED,
                format!("The {app} server restarted, and workspace `{name}` could not start again: {why}. This session is on the shared engine now."),
            ),
        }
    }

    /// The open private workspace of this name, for the session to share its engine with those
    /// already there.
    fn find_workspace(&self, client: &Client, name: &str) -> Result<Arc<Workspace>, String> {
        let found = lock(&self.private).get(name).cloned();
        if let Some(workspace) = found {
            // One still starting is joined once its engine is ready, never before: if it fails,
            // its workspace goes, and the session must not be in it.
            if let Err(why) = workspace.wait_ready(private_start()) {
                let current = lock(&client.workspace).clone();
                return Err(format!("Workspace `{name}` has no engine running: {why}. This session is still on `{current}`."));
            }
            return Ok(workspace);
        }
        let ended = lock(&self.ended).iter().rev().find(|(ended, _)| ended == name).map(|(_, at)| *at);
        if let Some(at) = ended {
            return Err(format!(
                "Workspace `{name}` ended {} ago, {} after its last session left; its unsaved documents are gone. workspace_open without a name starts a new one.",
                timefmt::ago(at),
                timefmt::span(self.common.spec.private_idle())
            ));
        }
        let open: Vec<String> = self
            .workspaces()
            .iter()
            .map(|workspace| {
                let sessions = workspace.sessions();
                format!("{} ({sessions} session{})", workspace.name, if sessions == 1 { "" } else { "s" })
            })
            .collect();
        Err(format!("There is no workspace `{name}`. Open now: {}. workspace_open without a name starts a new one.", open.join(", ")))
    }

    /// Moves the session to a workspace whose engine is running, and says what that means.
    pub(super) fn move_to(&self, client: &Arc<Client>, to: &Arc<Workspace>) -> Result<String, String> {
        let from = {
            // Held while it moves, so a workspace isn't ended as a session joins it.
            let private = lock(&self.private);
            if to.is_private() && !private.contains_key(&to.name) {
                drop(private);
                let to = self.find_workspace(client, &to.name)?;
                return self.move_to(client, &to);
            }
            let mut current = lock(&client.workspace);
            if *current == to.name {
                return Ok(if to.is_private() {
                    format!("This session is already in workspace `{}`.", to.name)
                } else {
                    "This session is already on the shared engine.".to_string()
                });
            }
            let from = private.get(current.as_str()).cloned().unwrap_or_else(|| self.shared.clone());
            *current = to.name.clone();
            // It has done nothing here yet, nor been told who does.
            *lock(&client.last_work) = None;
            client.told_busy.store(false, Ordering::SeqCst);
            from
        };
        // The bridge keeps it, to put the session back in it after the server restarts.
        to.tell_place(client);
        // The quiet times start again: the one the session left may now have nobody.
        from.touch();
        to.touch();
        self.common.log.write(&format!("Session {} ({}) moved from workspace {} to {}", client.id, lock(&client.name), from.name, to.name));
        let idle = timefmt::span(self.common.spec.private_idle());
        let left = if from.is_private() {
            match from.sessions() {
                0 => format!(" Workspace `{}` has no session now: it ends in {idle}, with its unsaved documents, unless one joins it.", from.name),
                _ => format!(" Workspace `{}` goes on with its other sessions.", from.name),
            }
        } else {
            String::new()
        };
        Ok(if !to.is_private() {
            format!("This session is on the shared engine now.{left}")
        } else {
            // Not itself: put back here by its bridge, it may not count as a session yet.
            match to.members().iter().filter(|other| other.id != client.id).count() {
                0 => format!(
                    "This session is in workspace `{name}` now: a private engine, apart from the other sessions. Other sessions can join it with workspace_open {{\"name\": \"{name}\"}}; workspace_leave goes back to the shared engine.{left}",
                    name = to.name
                ),
                others => format!(
                    "This session is in workspace `{}` now, with {others} other session{}.{left}",
                    to.name,
                    if others == 1 { "" } else { "s" }
                ),
            }
        })
    }

    /// Ends the private workspaces nobody has used for a while.
    pub(super) fn retire_loop(self: Arc<Self>) {
        let limit = self.common.spec.private_idle();
        let tick = idle_tick(limit);
        while !self.common.stopping.load(Ordering::Relaxed) {
            let private: Vec<Arc<Workspace>> = lock(&self.private).values().cloned().collect();
            for workspace in private {
                if workspace.retire_now(limit) == Idle::Stop {
                    self.retire_workspace(&workspace, limit);
                }
            }
            thread::sleep(tick);
        }
    }

    pub(super) fn retire_workspace(&self, workspace: &Arc<Workspace>, limit: Duration) {
        // Decided again with the workspaces held: a session may have joined meanwhile.
        let mut private = lock(&self.private);
        if workspace.retire_now(limit) != Idle::Stop {
            return;
        }
        let why = format!("No session for {}: the private workspace ends, with its unsaved documents", timefmt::span(limit));
        self.take_out(&mut private, workspace, why);
        self.remember_ended(workspace);
    }

    /// Ends a private workspace nobody is in, now: its last session let it go.
    pub(super) fn end_workspace_now(&self, workspace: &Arc<Workspace>) -> bool {
        let mut private = lock(&self.private);
        if workspace.sessions() > 0 || !private.contains_key(&workspace.name) {
            return false;
        }
        self.take_out(&mut private, workspace, "Its last session let it go: the private workspace ends".to_string());
        self.remember_ended(workspace);
        true
    }

    /// Takes a private workspace out of the open ones, with these held, and stops its engine.
    fn take_out(&self, private: &mut BTreeMap<String, Arc<Workspace>>, workspace: &Arc<Workspace>, why: String) {
        lock(&self.common.retiring).push(workspace.clone());
        private.remove(&workspace.name);
        let retired = workspace.clone();
        thread::spawn(move || retired.retire(&why));
    }

    /// Keeps the name of a workspace that has ended, to say so when it is asked for. With the open ones
    /// held: a workspace is among them, or has ended.
    fn remember_ended(&self, workspace: &Workspace) {
        let mut ended = lock(&self.ended);
        ended.push_back((workspace.name.clone(), timefmt::now_secs()));
        while ended.len() > ENDED_KEPT {
            ended.pop_front();
        }
    }
}
