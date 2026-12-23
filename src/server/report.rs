//! What a server says of itself when it is asked for its status.

use super::*;

impl Workspace {
    /// Its engine as a running program, for the status: the memory it holds, and the programs it
    /// started (the console host Windows gives a program is no program of its).
    fn processes(&self) -> (u64, Vec<ProgramStatus>) {
        // The ids under the lock, what they are after it: asking the system takes a moment.
        let Some((pid, started)) = lock(&self.child).as_ref().map(|engine| (engine.id(), engine.started())) else {
            return (0, Vec::new());
        };
        let memory = proc::running(pid).map_or(0, |engine| engine.memory);
        let programs = started
            .into_iter()
            .filter_map(proc::running)
            .filter(|program| !program.name.eq_ignore_ascii_case("conhost.exe"))
            .map(|program| ProgramStatus { pid: program.pid, name: program.name, memory: program.memory, started_at: program.started_at })
            .collect();
        (memory, programs)
    }

    /// The sessions using its engine, for the status: each one's client, whether it has a request
    /// under way in it, and how long since it last asked for work.
    fn chats(&self) -> Vec<ChatStatus> {
        let busy = self.busy_sessions();
        self.members()
            .iter()
            .map(|c| ChatStatus { client: lock(&c.name).clone(), working: busy.contains(&c.id), idle_for: lock(&c.last_work).map(|at| at.elapsed().as_secs()) })
            .collect()
    }

    /// What the status says about a private one.
    fn status(&self) -> WorkspaceStatus {
        let sessions = self.sessions();
        let chats = self.chats();
        let (memory, programs) = self.processes();
        let engine = lock(&self.engine);
        WorkspaceStatus {
            name: self.name.clone(),
            state: engine.state,
            pid: engine.pid,
            started_at: engine.started_at,
            sessions,
            library: engine.library.clone(),
            chats,
            memory,
            programs,
        }
    }
}

impl Server {
    pub(super) fn status(&self) -> Status {
        let session_names: Vec<String> =
            lock(&self.common.clients).iter().filter(|c| c.initialized.load(Ordering::Relaxed)).map(|c| lock(&c.name).clone()).collect();
        let workspaces = self.workspaces();
        let pending = workspaces.iter().map(|workspace| lock(&workspace.pending).len()).sum();
        // The private ones; the shared engine is the server's own, below.
        let private = workspaces.iter().filter(|workspace| workspace.is_private()).map(|workspace| workspace.status()).collect();
        let (engine_memory, programs) = self.shared.processes();
        let chats = self.shared.chats();
        let activity = lock(&self.activity).last_hour(Instant::now());
        let memory = proc::running(std::process::id()).map_or(0, |server| server.memory);
        let spec = &self.common.spec;
        let live = spec.live.as_ref().map(|live| LiveStatus { control: live.control, app_open: live.app_open(), open: proc::display_command(&live.open) });
        let engine = lock(&self.shared.engine);
        Status {
            app: spec.app.clone(),
            port: spec.port,
            pid: std::process::id(),
            memory,
            version: VERSION.to_string(),
            started_at: self.started_at,
            engine: EngineStatus {
                state: engine.state,
                pid: engine.pid,
                started_at: engine.started_at,
                // Starting again after an idle stop is not a restart, and neither is a live server's
                // first start, which a request wakes too.
                restarts: engine.generation.saturating_sub(engine.wakeups + u64::from(spec.live.is_none())),
                server: engine.init.as_ref().map(rpc::server_label).unwrap_or_default(),
                command: proc::display_command(&spec.engine),
                idle_stop: spec.idle_stop.map_or(0, |limit| limit.as_secs()),
                quiet_stop: spec.quiet_stop.map_or(0, |limit| limit.as_secs()),
                memory: engine_memory,
                programs,
            },
            library: engine.library.clone(),
            sessions: session_names.len(),
            session_names,
            chats,
            requests: self.requests.load(Ordering::Relaxed),
            activity,
            pending,
            last_error: engine.last_error.clone(),
            stderr_tail: engine.stderr_tail.iter().cloned().collect(),
            workspaces: private,
            live,
        }
    }
}
