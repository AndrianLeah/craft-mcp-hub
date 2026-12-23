//! Private workspaces: a session that asks to work apart gets an engine of its own, which other
//! sessions can join by name, and which ends some time after its last session left.

use super::*;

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

    /// `workspace_open`: a new private workspace, or the open one named.
    pub(super) fn call_workspace_open(&self, client: &Arc<Client>, arguments: &Value) -> Result<String, String> {
        self.has_workspaces()?;
        match arguments.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()) {
            Some(SHARED) => self.move_to(client, &self.shared),
            Some(name) => self.join_workspace(client, name),
            None => self.open_workspace(client),
        }
    }

    /// `workspace_leave`.
    pub(super) fn call_workspace_leave(&self, client: &Arc<Client>) -> Result<String, String> {
        self.has_workspaces()?;
        self.move_to(client, &self.shared)
    }

    /// Starts a private workspace and moves the session to it once its engine is ready.
    fn open_workspace(&self, client: &Arc<Client>) -> Result<String, String> {
        match self.start_workspace(None, client) {
            Ok(workspace) => self.move_to(client, &workspace),
            Err(why) => {
                let current = lock(&client.workspace).clone();
                Err(format!("The private engine did not start: {why}. This session is still on `{current}`."))
            }
        }
    }

    /// The private workspace `name`, started if it isn't open (with a new name when `None`), once
    /// its engine is ready. On failure, why its engine did not start; a workspace started for it
    /// is gone then.
    pub(super) fn start_workspace(&self, name: Option<&str>, by: &Client) -> Result<Arc<Workspace>, String> {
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
            workspace.log(&format!("Private workspace opened for session {} ({})", by.id, lock(&by.name)));
            let engine = workspace.clone();
            thread::spawn(move || engine.engine_loop());
            let limits = IdleLimits { alone: None, quiet: self.common.spec.quiet_stop };
            if limits.any() {
                let watcher = workspace.clone();
                thread::spawn(move || watcher.idle_loop(limits));
            }
        }
        if workspace.wait_ready(START_TIMEOUT).is_ok() {
            return Ok(workspace);
        }
        let why = lock(&workspace.engine).last_error.clone();
        let why = if why.is_empty() { format!("it was not ready within {}", timefmt::span(START_TIMEOUT)) } else { why };
        if started {
            let mut private = lock(&self.private);
            if private.get(&workspace.name).is_some_and(|open| Arc::ptr_eq(open, &workspace)) {
                private.remove(&workspace.name);
            }
            drop(private);
            let retired = workspace.clone();
            thread::spawn(move || retired.retire("The private engine did not start: ending its workspace"));
        }
        Err(why)
    }

    /// The next name no workspace has had since the server started: after a restart, sessions put
    /// back in theirs may hold some.
    pub(super) fn fresh_name(&self, private: &BTreeMap<String, Arc<Workspace>>) -> String {
        let ended = lock(&self.ended);
        loop {
            let number = self.next_workspace.fetch_add(1, Ordering::Relaxed) + 1;
            let name = format!("w{number}");
            if !private.contains_key(&name) && !ended.iter().any(|(gone, _)| *gone == name) {
                // Kept, so that after a restart a new workspace can't take the name of one a
                // session's bridge is about to put it back in.
                let _ = files::write_atomic(&workspace_counter(&self.common.spec.app), number.to_string().as_bytes());
                return name;
            }
        }
    }

    /// After the server restarted, the bridge puts its session back in the private workspace it
    /// was in, so it can't fall onto the shared engine unnoticed. The workspace starts again
    /// empty, and the session's next tool call says so. Answers with the workspace the session is
    /// in now.
    pub(super) fn rejoin(&self, client: &Arc<Client>, params: Option<&Value>) -> Value {
        let name = params.and_then(|params| params.get("name")).and_then(Value::as_str).unwrap_or(SHARED);
        let ours = name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if name == SHARED || !ours || self.common.spec.live.is_some() {
            return json!({ "workspace": lock(&client.workspace).clone() });
        }
        let app = &self.common.spec.app;
        match self.start_workspace(Some(name), client) {
            Ok(workspace) => {
                let _ = self.move_to(client, &workspace);
                client.lost(
                    name,
                    format!(
                        "The {app} server restarted, and workspace `{name}` came back empty: the documents open in it are gone. Send the call again to go on."
                    ),
                );
            }
            Err(why) => client.lost(
                SHARED,
                format!("The {app} server restarted, and workspace `{name}` could not start again: {why}. This session is on the shared engine now."),
            ),
        }
        json!({ "workspace": lock(&client.workspace).clone() })
    }

    /// Moves the session to an open private workspace, which shares its engine with the sessions
    /// already there.
    fn join_workspace(&self, client: &Arc<Client>, name: &str) -> Result<String, String> {
        let found = lock(&self.private).get(name).cloned();
        if let Some(workspace) = found {
            // One still starting is joined once its engine is ready, never before: if it fails,
            // its workspace goes, and the session must not be in it.
            if let Err(why) = workspace.wait_ready(START_TIMEOUT) {
                let current = lock(&client.workspace).clone();
                return Err(format!("Workspace `{name}` has no engine running: {why}. This session is still on `{current}`."));
            }
            return self.move_to(client, &workspace);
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
                return self.join_workspace(client, &to.name);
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
        client.send_value(&json!({ "jsonrpc": "2.0", "method": HubMethod::Workspace.as_str(), "params": { "name": to.name } }));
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
            match to.sessions() {
                1 => format!(
                    "This session is in workspace `{name}` now: a private engine, apart from the other sessions. Other sessions can join it with workspace_open {{\"name\": \"{name}\"}}; workspace_leave goes back to the shared engine.{left}",
                    name = to.name
                ),
                n => format!(
                    "This session is in workspace `{}` now, with {} other session{}.{left}",
                    to.name,
                    n - 1,
                    if n == 2 { "" } else { "s" }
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
        {
            // Decided again with the workspaces held: a session may have joined meanwhile.
            let mut private = lock(&self.private);
            if workspace.retire_now(limit) != Idle::Stop {
                return;
            }
            private.remove(&workspace.name);
        }
        self.retired(workspace, format!("No session for {}: the private workspace ends, with its unsaved documents", timefmt::span(limit)));
    }

    /// Ends a private workspace nobody is in, now: its last session let it go.
    pub(super) fn end_workspace_now(&self, workspace: &Arc<Workspace>) -> bool {
        {
            let mut private = lock(&self.private);
            if workspace.sessions() > 0 || !private.contains_key(&workspace.name) {
                return false;
            }
            private.remove(&workspace.name);
        }
        self.retired(workspace, "Its last session let it go: the private workspace ends".to_string());
        true
    }

    /// A private workspace taken out of the list: remembered as ended, and its engine stopped.
    pub(super) fn retired(&self, workspace: &Arc<Workspace>, why: String) {
        let mut ended = lock(&self.ended);
        ended.push_back((workspace.name.clone(), timefmt::now_secs()));
        while ended.len() > ENDED_KEPT {
            ended.pop_front();
        }
        drop(ended);
        let retired = workspace.clone();
        thread::spawn(move || retired.retire(&why));
    }
}
