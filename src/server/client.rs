//! A session as the server knows it: its connection, what its AI client can do, and where it works.

use super::*;

/// How many lines may wait for a session that doesn't read them before it is disconnected.
const SESSION_QUEUE: usize = 1024;

/// How long a write to a session may wait for it to take what it is sent.
const SESSION_WRITE_LIMIT: Duration = Duration::from_secs(30);

/// How long a connection has for all of its hello, however it sends it.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// How often a session's read wakes to see whether it was let go: on Windows, ending the connection
/// from another thread doesn't wake it.
const SESSION_WAKE: Duration = Duration::from_secs(1);

/// What a connection sends.
pub(super) struct Incoming {
    stream: Connection,
    /// Until it has shown the token: when it must have.
    until: Option<Instant>,
}

impl Incoming {
    pub(super) fn hello(stream: Connection) -> Incoming {
        Incoming { stream, until: Some(Instant::now() + HELLO_TIMEOUT) }
    }

    /// It has shown the token: from now on it may be silent for as long as it likes.
    pub(super) fn allowed(&mut self) {
        self.until = None;
        let _ = self.stream.set_read_timeout(Some(SESSION_WAKE));
    }
}

impl Read for Incoming {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

/// A session's next line; `None` when it closed, or was let go for not reading what it was sent.
/// A wake with nothing to read keeps what came of the line so far.
pub(super) fn session_line(reader: &mut BufReader<Incoming>, client: &Client) -> Option<String> {
    use std::io::BufRead;
    let mut buf = Vec::new();
    loop {
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) if buf.is_empty() => return None,
            Ok(_) => break,
            Err(e) if gave_up_waiting(&e) => {
                if client.stalled.load(Ordering::SeqCst) {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some(rpc::line_text(buf))
}

/// Something a session asks its workspace's engine for, or tells it.
pub(super) struct Request {
    /// None: a notification.
    pub(super) id: Option<Value>,
    pub(super) method: String,
    pub(super) message: Map<String, Value>,
}

/// A line on its way to a session.
pub(super) struct Line {
    pub(super) text: Vec<u8>,
    /// A server that has stopped would never write it.
    _keeps_the_server: InUse,
}

pub(super) struct Client {
    pub(super) id: u64,
    /// Lines for this session, written by its own thread so a slow session can't stall the others;
    /// `None` once there will be no more.
    out: SyncSender<Option<Line>>,
    /// The server's (see `Server::uses`).
    uses: Arc<AtomicUsize>,
    /// Ends its connection, for one that stops reading.
    hang_up: Box<dyn Fn() + Send + Sync>,
    /// It stopped reading what it is sent, and was disconnected for it.
    pub(super) stalled: Arc<AtomicBool>,
    pub(super) name: Mutex<String>,
    pub(super) initialized: AtomicBool,
    /// What the session's AI client said it can do, in its `initialize`.
    pub(super) capabilities: Mutex<Map<String, Value>>,
    /// Cleared, under the lock of each workspace's `asked`, when the session goes away.
    pub(super) connected: AtomicBool,
    /// The name of the workspace whose engine the session uses: [`SHARED`] until it opens a
    /// private one. Changed only with `Server::private` held.
    pub(super) workspace: Mutex<String>,
    /// How it stands in the workspaces it worked in, by their names. One it never worked in, or
    /// let go of, isn't there.
    standings: Mutex<HashMap<String, Standing>>,
    /// When it last asked the engine of the workspace it is in to do something (a tool call,
    /// reading a resource, a prompt); never yet, or let go with app_release, is `None`. Connecting
    /// and listing don't count: an AI client may connect to every app it knows and never use most
    /// of them.
    pub(super) last_work: Mutex<Option<Instant>>,
    /// It has been told that another session is working in the workspace it is in: only once.
    pub(super) told_busy: AtomicBool,
    /// The ids of its requests that no engine has yet, nor have been answered: those that wait for
    /// their turn, for the engine, the app or the person. Held while one goes on to an engine, so
    /// that giving up on it finds it here or there.
    on_hold: Mutex<Vec<Value>>,
    /// Its calls that wait for the person to let agents use the app's window, in order. While there
    /// are any, the person is being asked.
    pub(super) awaiting_consent: Mutex<Vec<Request>>,
}

/// How a session stands in a workspace it worked in. Once the engine it worked in is gone, with
/// what was open in it, its next tool call there is told so, once, instead of being run on an
/// engine that has nothing of its own.
enum Standing {
    /// Its last work went to this start of the engine (see `Engine::generation`).
    Worked(u64),
    /// The engine it worked in was another server's: what to tell it.
    Lost(String),
}

impl Client {
    /// The session of a connection, with a thread that writes to it.
    pub(super) fn on(id: u64, conn: &Connection, uses: &Arc<AtomicUsize>) -> Client {
        let (writing, conn) = (conn.clone(), conn.clone());
        let _ = writing.set_write_timeout(Some(SESSION_WRITE_LIMIT));
        let (out, lines) = mpsc::sync_channel(SESSION_QUEUE);
        let stalled = Arc::new(AtomicBool::new(false));
        let writer_stalled = stalled.clone();
        thread::spawn(move || write_lines(lines, writing, &writer_stalled));
        let hang_up = move || {
            let _ = conn.shutdown(Shutdown::Both);
        };
        Client { stalled, ..Client::new(id, out, uses, Box::new(hang_up)) }
    }

    pub(super) fn new(id: u64, out: SyncSender<Option<Line>>, uses: &Arc<AtomicUsize>, hang_up: Box<dyn Fn() + Send + Sync>) -> Client {
        Client {
            id,
            out,
            uses: uses.clone(),
            hang_up,
            stalled: Arc::new(AtomicBool::new(false)),
            name: Mutex::new(String::new()),
            initialized: AtomicBool::new(false),
            capabilities: Mutex::new(Map::new()),
            connected: AtomicBool::new(true),
            workspace: Mutex::new(SHARED.to_string()),
            standings: Mutex::new(HashMap::new()),
            last_work: Mutex::new(None),
            told_busy: AtomicBool::new(false),
            on_hold: Mutex::new(Vec::new()),
            awaiting_consent: Mutex::new(Vec::new()),
        }
    }

    /// Whether its AI client can put a question to the person (MCP elicitation).
    pub(super) fn can_ask_person(&self) -> bool {
        route::declares(&lock(&self.capabilities), "elicitation")
    }

    /// Notes a request that has arrived: it is on hold until it is answered, goes on to an engine or
    /// is given up on.
    pub(super) fn hold(&self, id: &Value) {
        lock(&self.on_hold).push(id.clone());
    }

    /// Whether a request is still on hold: neither answered nor given up on.
    pub(super) fn holds(&self, id: &Value) -> bool {
        lock(&self.on_hold).contains(id)
    }

    /// Takes a request off hold, `on` to wherever it goes. Returns whether it was on hold: one that
    /// has been given up on goes nowhere.
    pub(super) fn pass_on(&self, id: &Value, on: impl FnOnce()) -> bool {
        let mut on_hold = lock(&self.on_hold);
        let Some(at) = on_hold.iter().position(|held| held == id) else { return false };
        on_hold.remove(at);
        on();
        true
    }

    /// Answers a request on hold, unless it has been given up on. Returns whether it did.
    pub(super) fn answer(&self, id: &Value, answer: &Value) -> bool {
        self.pass_on(id, || self.send_value(answer))
    }

    /// Answers its `initialize`, unless it has been given up on: it is a session from then on.
    /// Returns whether it did.
    pub(super) fn welcome(&self, id: &Value, answer: &Value) -> bool {
        self.pass_on(id, || {
            self.send_value(answer);
            self.initialized.store(true, Ordering::Relaxed);
        })
    }

    /// Waits until it counts as a session, if it has been told that it is one: its bridge may ask for
    /// more as soon as it hears so, an instant before [`Client::welcome`] is done.
    pub(super) fn once_welcome(&self) {
        drop(lock(&self.on_hold));
    }

    /// The session has gone: nothing it asked for and no engine has yet is wanted any more.
    pub(super) fn drop_held(&self) {
        lock(&self.on_hold).clear();
    }

    /// Whether a call of the session's still waits for the person.
    pub(super) fn awaits_consent(&self) -> bool {
        lock(&self.awaiting_consent).iter().any(|call| call.id.as_ref().is_some_and(|id| self.holds(id)))
    }

    /// Ends the connection.
    pub(super) fn disconnect(&self) {
        (self.hang_up)();
    }

    /// Nothing more is sent to it: once it has been written what it was, it finds the end of its
    /// connection.
    pub(super) fn say_no_more(&self) {
        let _ = self.out.try_send(None);
    }

    /// Notes that the session works in a workspace, or has a library open there, on this start of its
    /// engine. One that has yet to be told of an engine it lost there still is: only a tool call can
    /// say so. Returns whether it had nothing there before.
    pub(super) fn works_in(&self, workspace: &str, generation: u64) -> bool {
        let mut standings = lock(&self.standings);
        let new = !standings.contains_key(workspace);
        standings.entry(workspace.to_string()).or_insert(Standing::Worked(generation));
        new
    }

    /// As [`Client::works_in`], for a session whose connection was cut: it counts as at work there still,
    /// so another isn't given that engine to stop.
    pub(super) fn back_at_work(&self, workspace: &str, generation: u64) {
        self.works_in(workspace, generation);
        *lock(&self.last_work) = Some(Instant::now());
    }

    /// The start of a workspace's engine that the session has something on, until it has heard that
    /// it is gone or said that it is done. 0, which is no start, when it went before this connection.
    pub(super) fn start_in(&self, workspace: &str) -> Option<u64> {
        match lock(&self.standings).get(workspace)? {
            Standing::Worked(generation) => Some(*generation),
            Standing::Lost(_) => Some(0),
        }
    }

    /// What the session had in a workspace went with the server before this one: `told` says so.
    pub(super) fn lost(&self, workspace: &str, told: String) {
        lock(&self.standings).insert(workspace.to_string(), Standing::Lost(told));
    }

    /// The session has nothing (more) to be told about what it did in a workspace: it has heard
    /// what became of it, or it is done. Returns whether it had anything there.
    pub(super) fn let_go(&self, workspace: &str) -> bool {
        lock(&self.standings).remove(workspace).is_some()
    }

    /// What a tool call of the session is told instead of being run on this start of a workspace's
    /// engine, as the one it worked in is gone: `gone` when it was an earlier start's. Only once.
    pub(super) fn take_loss(&self, workspace: &str, generation: u64, gone: &str) -> Option<String> {
        let mut standings = lock(&self.standings);
        let told = match standings.get(workspace)? {
            Standing::Worked(then) if *then == generation => return None,
            Standing::Worked(_) => gone.to_string(),
            Standing::Lost(told) => told.clone(),
        };
        standings.remove(workspace);
        Some(told)
    }

    pub(super) fn send(&self, line: &str) {
        let text = rpc::framed(line);
        // A session that has stopped reading would hold everything sent its way in memory: it is
        // disconnected instead (its bridge reconnects if its client is still there).
        if let Err(TrySendError::Full(_)) = self.out.try_send(Some(Line { text, _keeps_the_server: InUse::of(&self.uses) })) {
            if !self.stalled.swap(true, Ordering::SeqCst) {
                self.disconnect();
            }
        }
    }

    pub(super) fn send_value(&self, value: &Value) {
        self.send(&value.to_string());
    }
}

/// Writes a session's lines until there are no more. One that can't be written ends the connection
/// with the writing: left open, its requests would go on being taken, and never answered. The
/// session's bridge connects again.
fn write_lines(lines: Receiver<Option<Line>>, mut conn: Connection, stalled: &AtomicBool) {
    for line in lines {
        let Some(line) = line else {
            let _ = conn.shutdown(Shutdown::Write);
            return;
        };
        let Err(e) = conn.write_all(&line.text) else { continue };
        if gave_up_waiting(&e) {
            stalled.store(true, Ordering::SeqCst);
        }
        let _ = conn.shutdown(Shutdown::Both);
        return;
    }
}

/// Whether a read or a write ended because its time was up, with the connection as it was.
pub(super) fn gave_up_waiting(error: &std::io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its bridge asks to be put back where it was as soon as it hears that it is connected. Not
    /// counted yet, it left its engine with nobody, for another session to stop.
    #[test]
    fn a_session_counts_by_the_time_it_asks_for_more() {
        for _ in 0..3000 {
            let (out, told) = mpsc::sync_channel(1);
            let client = Client::new(1, out, &Arc::default(), Box::new(|| {}));
            client.hold(&json!(1));
            thread::scope(|scope| {
                scope.spawn(|| assert!(client.welcome(&json!(1), &json!({}))));
                // Asked for without a pause: any would give the other thread its time.
                while told.try_recv().is_err() {
                    std::hint::spin_loop();
                }
                client.once_welcome();
                assert!(client.initialized.load(Ordering::Relaxed), "told that it is connected, it doesn't count");
            });
        }
    }

    /// A client that stalls longer than a write may wait, with answers bigger than the connection
    /// holds on their way.
    #[test]
    fn a_session_that_does_not_take_its_answers_in_time_is_disconnected() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stalled = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut ours = Connection::from(listener.accept().unwrap().0);
        let writing = ours.clone();
        writing.set_write_timeout(Some(Duration::from_millis(200))).unwrap();
        ours.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let (out, lines) = mpsc::channel();
        let uses = Arc::new(AtomicUsize::new(0));
        for _ in 0..8 {
            out.send(Some(Line { text: vec![b'x'; 4 << 20], _keeps_the_server: InUse::of(&uses) })).unwrap();
        }
        let stopped_reading = AtomicBool::new(false);
        write_lines(lines, writing, &stopped_reading);
        assert!(stopped_reading.load(Ordering::SeqCst), "the log says why");

        // What reads the connection finds it ended, and whoever stalled does too once it reads again.
        let began = Instant::now();
        let ended = |read: std::io::Result<usize>| match read {
            Ok(read) => read == 0,
            Err(e) => !gave_up_waiting(&e),
        };
        while !ended(ours.read(&mut [0; 16])) {
            assert!(began.elapsed() < Duration::from_secs(20), "the connection is still open");
        }
        stalled.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut rest = vec![0; 1 << 20];
        while !ended((&stalled).read(&mut rest)) {}
        // Nothing is left on its way that would keep an unused server.
        assert_eq!(uses.load(Ordering::SeqCst), 0);
    }
}
