//! A workspace and its sessions with channels for ends, instead of an engine's process and AI
//! clients' connections: what the server's unit tests work with.

use super::*;
use crate::testing::Folder;

/// How long the tests wait for what must come, and for what must not.
const SOON: Duration = Duration::from_secs(20);
const A_MOMENT: Duration = Duration::from_millis(150);

pub(super) fn spec(library_tools: bool, live: bool) -> ServerSpec {
    let live = live.then(|| LiveSpec {
        base: "figcraft".into(),
        name: "FigCraft".into(),
        control: 7705,
        open: Vec::new(),
        cache: PathBuf::new(),
        open_timeout: Duration::from_secs(60),
        window: None,
    });
    ServerSpec {
        app: "figcraft".into(),
        port: 7805,
        engine: vec!["figcraft-cli".into()],
        roots: Vec::new(),
        library_tools,
        recent: Vec::new(),
        update: None,
        update_timing: Default::default(),
        idle_stop: None,
        quiet_stop: None,
        live,
        env: Vec::new(),
        note: None,
    }
}

/// The shared workspace of a server that isn't there, and what its engine is sent.
pub(super) struct Stage {
    pub(super) workspace: Arc<Workspace>,
    engine: Receiver<Vec<u8>>,
    uses: Arc<AtomicUsize>,
    _logs: Folder,
}

impl Stage {
    /// With an engine ready, on its first start.
    pub(super) fn new(spec: ServerSpec) -> Stage {
        let logs = Folder::new("server");
        let common = Common {
            spec,
            log: Logger::in_folder(&logs, "figcraft"),
            instance: None,
            clients: Mutex::new(Vec::new()),
            next_asked: AtomicU64::new(0),
            starts: AtomicU64::new(1),
            stopping: AtomicBool::new(false),
            cache: Mutex::new(Cache::default()),
            retiring: Mutex::new(Vec::new()),
        };
        let workspace = Workspace::new(Arc::new(common), SHARED, EngineState::Ready);
        lock(&workspace.engine).generation = 1;
        let (to_engine, engine) = mpsc::channel();
        *lock(&workspace.engine_in) = Some(to_engine);
        Stage { workspace: Arc::new(workspace), engine, uses: Arc::new(AtomicUsize::new(0)), _logs: logs }
    }

    /// A connected session.
    pub(super) fn session(&self, id: u64) -> Session {
        let (out, told) = mpsc::sync_channel(100);
        let client = Arc::new(Client::new(id, out, &self.uses, Box::new(|| {})));
        client.initialized.store(true, Ordering::Relaxed);
        lock(&self.workspace.common.clients).push(client.clone());
        Session { client, told }
    }

    /// Changes the engine, as whatever starts and stops it does.
    pub(super) fn engine(&self, change: impl FnOnce(&mut Engine)) {
        change(&mut lock(&self.workspace.engine));
        self.workspace.engine_changed.notify_all();
    }

    /// The next message the engine is sent.
    pub(super) fn engine_gets(&self) -> Value {
        message(self.engine.recv_timeout(SOON).expect("the engine is sent something"))
    }

    pub(super) fn engine_gets_nothing(&self) {
        if let Ok(line) = self.engine.recv_timeout(A_MOMENT) {
            panic!("the engine was sent {}", message(line));
        }
    }
}

pub(super) struct Session {
    pub(super) client: Arc<Client>,
    told: Receiver<Option<Line>>,
}

impl Session {
    /// The next message the session is sent.
    pub(super) fn gets(&self) -> Value {
        message(self.told.recv_timeout(SOON).ok().flatten().expect("the session is sent something").text)
    }

    pub(super) fn gets_nothing(&self) {
        if let Ok(Some(line)) = self.told.recv_timeout(A_MOMENT) {
            panic!("the session was sent {}", message(line.text));
        }
    }
}

fn message(line: Vec<u8>) -> Value {
    serde_json::from_slice(&line).expect("JSON")
}
